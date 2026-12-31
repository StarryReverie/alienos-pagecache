//! Bounded frame-backed page bookkeeping with generation references,
//! single-flight loading, retired pages, and ordered invalidation.

use alloc::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
    vec::Vec,
};

use basic::{config::FRAME_SIZE, constants::LinuxErrno, sync::Mutex, vm::frame::FrameTracker};
use interface::{MapRequest, MapTicket};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct FileIdentity {
    pub domain: u64,
    pub mount: u64,
    pub inode: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct PageKey {
    pub file: FileIdentity,
    pub index: u64,
}

impl PageKey {
    pub fn new(file: FileIdentity, index: u64) -> Self {
        Self { file, index }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PageInfo {
    pub pa: usize,
    pub kva: usize,
    pub key: PageKey,
    pub page_idx: u64,
    pub generation: u64,
}

pub(crate) struct CachedPage {
    info: PageInfo,
    frame: FrameTracker,
    valid_len: usize,
}

impl CachedPage {
    fn new(key: PageKey, generation: u64, frame: FrameTracker, valid_len: usize) -> Self {
        let info = PageInfo {
            pa: frame.start_phy_addr().as_usize(),
            kva: frame.start_virt_addr().as_usize(),
            key,
            page_idx: key.index,
            generation,
        };
        Self {
            info,
            frame,
            valid_len,
        }
    }

    fn copy_to(&self, within: usize, output: &mut [u8]) -> (usize, bool) {
        if within >= self.valid_len {
            return (0, true);
        }
        let count = output.len().min(self.valid_len.saturating_sub(within));
        if count != 0 {
            let bytes = self.frame.as_slice_with::<u8>(0);
            output[..count].copy_from_slice(&bytes[within..within + count]);
        }
        let eof = count == 0 || (self.valid_len < FRAME_SIZE && within + count == self.valid_len);
        (count, eof)
    }
}

pub(crate) struct PageToken {
    pub(crate) page: Arc<CachedPage>,
}

impl PageToken {
    pub(crate) fn copy_to(&self, within: usize, output: &mut [u8]) -> (usize, bool) {
        self.page.copy_to(within, output)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct CacheStats {
    pub ready: usize,
    pub loading: usize,
    pub retired: usize,
    pub pinned: usize,
    pub resident_pages: usize,
    pub resident_bytes: usize,
    pub failed: u64,
    pub hits: u64,
    pub misses: u64,
    pub evictions: u64,
    pub invalidations: u64,
}

pub(crate) enum WaitOutcome {
    Ready(PageToken),
    Retry,
}

pub(crate) struct WaitTicket {
    tid: usize,
    outcome: Mutex<Option<WaitOutcome>>,
}

impl WaitTicket {
    pub(crate) fn new(tid: usize) -> Arc<Self> {
        Arc::new(Self {
            tid,
            outcome: Mutex::new(None),
        })
    }

    fn complete_ready(&self, page: &Arc<CachedPage>) {
        *self.outcome.lock() = Some(WaitOutcome::Ready(PageToken { page: page.clone() }));
    }

    fn complete_retry(&self) {
        *self.outcome.lock() = Some(WaitOutcome::Retry);
    }

    pub(crate) fn take(&self) -> Option<WaitOutcome> {
        self.outcome.lock().take()
    }
}

struct LiveEntry {
    generation: u64,
    page: Option<Arc<CachedPage>>,
    pins: usize,
    seq: Option<u64>,
}

struct RetiredEntry {
    page: Arc<CachedPage>,
    pins: usize,
}

struct LoadingSlot {
    key: PageKey,
    waiters: Vec<Arc<WaitTicket>>,
    invalidated: bool,
}

pub(crate) enum Lookup {
    Ready(PageToken),
    Loading(u64),
    Absent,
}

pub(crate) struct Admission {
    pub generation: u64,
    pub frame: Option<FrameTracker>,
    pub discard: Option<Arc<CachedPage>>,
}

pub(crate) enum Admit {
    Reserved(Admission),
    Full,
    GenerationExhausted,
}

pub(crate) enum CompleteSuccess {
    Published(PageToken),
    Invalidated(FrameTracker),
    Stale(FrameTracker),
}

pub(crate) struct Completion {
    pub result: CompleteSuccess,
    pub wake: Vec<usize>,
    pub tickets: Vec<Arc<WaitTicket>>,
}

pub(crate) struct FailureCompletion {
    pub wake: Vec<usize>,
    pub tickets: Vec<Arc<WaitTicket>>,
}

pub(crate) struct PageCache {
    capacity: usize,
    next_generation: u64,
    next_seq: u64,
    entries: BTreeMap<PageKey, LiveEntry>,
    loading: BTreeMap<u64, LoadingSlot>,
    retired: BTreeMap<u64, RetiredEntry>,
    victims: BTreeSet<(u64, PageKey)>,
    mapped_victims: BTreeSet<(u64, PageKey)>,
    pub(crate) tickets: BTreeMap<u64, BTreeSet<MapTicket>>,
    pub(crate) quarantined: BTreeSet<u64>,
    revoking: BTreeSet<u64>,
    ready: usize,
    pinned: usize,
    failed: u64,
    hits: u64,
    misses: u64,
    evictions: u64,
    invalidations: u64,
}

impl PageCache {
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity,
            next_generation: 0,
            next_seq: 0,
            entries: BTreeMap::new(),
            loading: BTreeMap::new(),
            retired: BTreeMap::new(),
            victims: BTreeSet::new(),
            mapped_victims: BTreeSet::new(),
            tickets: BTreeMap::new(),
            quarantined: BTreeSet::new(),
            revoking: BTreeSet::new(),
            ready: 0,
            pinned: 0,
            failed: 0,
            hits: 0,
            misses: 0,
            evictions: 0,
            invalidations: 0,
        }
    }

    pub fn record_miss(&mut self) {
        self.misses = self.misses.saturating_add(1);
    }

    pub fn record_hit(&mut self) {
        self.hits = self.hits.saturating_add(1);
    }

    pub fn stats(&self) -> CacheStats {
        let resident_pages = self.ready + self.loading.len() + self.retired.len();
        CacheStats {
            ready: self.ready,
            loading: self.loading.len(),
            retired: self.retired.len(),
            pinned: self.pinned,
            resident_pages,
            resident_bytes: resident_pages * FRAME_SIZE,
            failed: self.failed,
            hits: self.hits,
            misses: self.misses,
            evictions: self.evictions,
            invalidations: self.invalidations,
        }
    }

    pub fn lookup(&mut self, key: PageKey) -> Lookup {
        let Some(entry) = self.entries.get_mut(&key) else {
            return Lookup::Absent;
        };
        if entry.page.is_none() {
            return Lookup::Loading(entry.generation);
        }
        if entry.pins == 0 {
            self.pinned += 1;
            if let Some(seq) = entry.seq.take() {
                self.victims.remove(&(seq, key));
                self.mapped_victims.remove(&(seq, key));
            }
        }
        entry.pins += 1;
        self.hits = self.hits.saturating_add(1);
        let page = entry.page.as_ref().expect("ready entry has page").clone();
        Lookup::Ready(PageToken { page })
    }

    fn next_generation(&mut self) -> Option<u64> {
        let generation = self.next_generation;
        self.next_generation = generation.checked_add(1)?;
        Some(generation)
    }

    fn next_seq(&mut self) -> u64 {
        let seq = self.next_seq;
        self.next_seq = self.next_seq.wrapping_add(1);
        seq
    }

    pub fn admit(&mut self, key: PageKey) -> Admit {
        let Some(generation) = self.next_generation() else {
            return Admit::GenerationExhausted;
        };
        let mut frame = None;
        let mut discard = None;
        let resident = self.ready + self.loading.len() + self.retired.len();
        if resident >= self.capacity {
            let Some((seq, victim_key)) = self.victims.pop_first() else {
                return Admit::Full;
            };
            let removed = self.entries.remove(&victim_key);
            match removed {
                Some(entry)
                    if entry.page.is_some() && entry.pins == 0 && entry.seq == Some(seq) =>
                {
                    self.ready -= 1;
                    self.evictions = self.evictions.saturating_add(1);
                    let page = entry.page.expect("ready entry has page");
                    match Arc::try_unwrap(page) {
                        Ok(page) => frame = Some(page.frame),
                        Err(page) => discard = Some(page),
                    }
                }
                Some(entry) => {
                    // Restore an entry if a victim invariant was violated.
                    self.entries.insert(victim_key, entry);
                    return Admit::Full;
                }
                None => return Admit::Full,
            }
        }
        self.entries.insert(
            key,
            LiveEntry {
                generation,
                page: None,
                pins: 0,
                seq: None,
            },
        );
        self.loading.insert(
            generation,
            LoadingSlot {
                key,
                waiters: Vec::new(),
                invalidated: false,
            },
        );
        Admit::Reserved(Admission {
            generation,
            frame,
            discard,
        })
    }

    pub fn add_waiter(&mut self, generation: u64, ticket: Arc<WaitTicket>) -> bool {
        if let Some(slot) = self.loading.get_mut(&generation) {
            slot.waiters.push(ticket);
            true
        } else {
            false
        }
    }

    pub fn release(&mut self, page: &Arc<CachedPage>) -> Option<Arc<CachedPage>> {
        let key = page.info.key;
        let generation = page.info.generation;
        let seq = self.next_seq();
        if let Some(entry) = self.entries.get_mut(&key) {
            let matches = entry
                .page
                .as_ref()
                .map_or(false, |live| Arc::ptr_eq(live, page))
                && entry.generation == generation;
            if matches {
                if entry.pins != 0 {
                    entry.pins -= 1;
                    if entry.pins == 0 {
                        self.pinned -= 1;
                        entry.seq = Some(seq);
                        let has_tickets = self
                            .tickets
                            .get(&generation)
                            .map_or(false, |set| !set.is_empty());
                        if has_tickets {
                            self.mapped_victims.insert((seq, key));
                        } else {
                            self.victims.insert((seq, key));
                        }
                    }
                }
                return None;
            }
        }
        if let Some(entry) = self.retired.get_mut(&generation) {
            if entry.page.info.key == key && Arc::ptr_eq(&entry.page, page) {
                if entry.pins != 0 {
                    entry.pins -= 1;
                    if entry.pins == 0 {
                        self.pinned -= 1;
                        let has_tickets = self
                            .tickets
                            .get(&generation)
                            .map_or(false, |set| !set.is_empty());
                        if !has_tickets {
                            let removed = self.retired.remove(&generation);
                            return removed.map(|entry| entry.page);
                        }
                    }
                }
            }
        }
        None
    }

    pub fn complete_success(
        &mut self,
        key: PageKey,
        generation: u64,
        frame: FrameTracker,
        valid_len: usize,
        publish_allowed: bool,
    ) -> Completion {
        let Some(slot) = self.loading.remove(&generation) else {
            return Completion {
                result: CompleteSuccess::Stale(frame),
                wake: Vec::new(),
                tickets: Vec::new(),
            };
        };
        let live_matches = self.entries.get(&key).map_or(false, |entry| {
            entry.generation == generation && entry.page.is_none()
        });
        if !publish_allowed || slot.invalidated || !live_matches || slot.key != key {
            for ticket in &slot.waiters {
                ticket.complete_retry();
            }
            let wake = slot.waiters.iter().map(|ticket| ticket.tid).collect();
            return Completion {
                result: CompleteSuccess::Invalidated(frame),
                wake,
                tickets: slot.waiters,
            };
        }
        let page = Arc::new(CachedPage::new(key, generation, frame, valid_len));
        let waiter_count = slot.waiters.len();
        let pins = waiter_count.saturating_add(1);
        self.entries.insert(
            key,
            LiveEntry {
                generation,
                page: Some(page.clone()),
                pins,
                seq: None,
            },
        );
        self.ready += 1;
        self.pinned += 1;
        let loader = PageToken { page: page.clone() };
        let mut wake = Vec::with_capacity(waiter_count);
        for ticket in &slot.waiters {
            ticket.complete_ready(&page);
            wake.push(ticket.tid);
        }
        Completion {
            result: CompleteSuccess::Published(loader),
            wake,
            tickets: slot.waiters,
        }
    }

    pub fn complete_failure(&mut self, key: PageKey, generation: u64) -> FailureCompletion {
        self.failed = self.failed.saturating_add(1);
        let Some(slot) = self.loading.remove(&generation) else {
            return FailureCompletion {
                wake: Vec::new(),
                tickets: Vec::new(),
            };
        };
        if slot.key == key {
            if let Some(entry) = self.entries.get(&key) {
                if entry.generation == generation && entry.page.is_none() {
                    self.entries.remove(&key);
                }
            }
        }
        for ticket in &slot.waiters {
            ticket.complete_retry();
        }
        let wake = slot.waiters.iter().map(|ticket| ticket.tid).collect();
        FailureCompletion {
            wake,
            tickets: slot.waiters,
        }
    }

    pub fn invalidate_range(&mut self, first: PageKey, last: PageKey) -> Vec<Arc<CachedPage>> {
        let keys: Vec<PageKey> = self
            .entries
            .range(first..=last)
            .map(|(key, _)| *key)
            .collect();
        let mut dropped = Vec::new();
        for key in keys {
            let Some(entry) = self.entries.remove(&key) else {
                continue;
            };
            self.invalidations = self.invalidations.saturating_add(1);
            if let Some(seq) = entry.seq {
                self.victims.remove(&(seq, key));
                self.mapped_victims.remove(&(seq, key));
            }
            if entry.page.is_none() {
                if let Some(slot) = self.loading.get_mut(&entry.generation) {
                    slot.invalidated = true;
                }
                continue;
            }
            self.ready -= 1;
            let page = entry.page.expect("ready entry has page");
            let has_tickets = self
                .tickets
                .get(&entry.generation)
                .map_or(false, |set| !set.is_empty());
            if entry.pins == 0 && !has_tickets {
                dropped.push(page);
            } else {
                self.retired.insert(
                    entry.generation,
                    RetiredEntry {
                        page,
                        pins: entry.pins,
                    },
                );
            }
        }
        dropped
    }

    pub fn has_loading_key(&self, key: PageKey) -> bool {
        self.entries
            .get(&key)
            .map_or(false, |entry| entry.page.is_none())
    }

    pub fn has_ready_key(&self, key: PageKey) -> bool {
        self.entries
            .get(&key)
            .map_or(false, |entry| entry.page.is_some())
    }

    pub fn lookup_for_map(
        &mut self,
        key: PageKey,
        req: MapRequest,
        vfs_instance: u64,
    ) -> Option<interface::MappedFrame> {
        let entry = self.entries.get_mut(&key)?;
        let page = entry.page.as_ref()?.clone();
        let generation = entry.generation;
        if self.quarantined.contains(&generation) {
            return None;
        }
        let ticket = MapTicket {
            space_id: req.space_id,
            vaddr: req.vaddr,
            attempt: req.attempt,
            vfs_instance,
            generation,
        };
        let inserted = self
            .tickets
            .entry(generation)
            .or_default()
            .insert(ticket);
        if !inserted {
            return None;
        }
        if entry.pins == 0 {
            if let Some(seq) = entry.seq {
                self.victims.remove(&(seq, key));
                self.mapped_victims.insert((seq, key));
            }
        }
        self.hits = self.hits.saturating_add(1);
        Some(interface::MappedFrame {
            ticket,
            pa: page.info.pa as u64,
            valid_len: page.valid_len as u64,
        })
    }

    pub fn add_ticket_for_page(
        &mut self,
        key: PageKey,
        page: &Arc<CachedPage>,
        req: MapRequest,
        vfs_instance: u64,
    ) -> Option<interface::MappedFrame> {
        let entry = self.entries.get(&key)?;
        if entry.page.is_none()
            || entry.generation != page.info.generation
            || !Arc::ptr_eq(entry.page.as_ref()?, page)
        {
            return None;
        }
        let generation = entry.generation;
        if self.quarantined.contains(&generation) {
            return None;
        }
        let ticket = MapTicket {
            space_id: req.space_id,
            vaddr: req.vaddr,
            attempt: req.attempt,
            vfs_instance,
            generation,
        };
        let inserted = self
            .tickets
            .entry(generation)
            .or_default()
            .insert(ticket);
        if !inserted {
            return None;
        }
        if entry.pins == 0 {
            if let Some(seq) = entry.seq {
                self.victims.remove(&(seq, key));
                self.mapped_victims.insert((seq, key));
            }
        }
        Some(interface::MappedFrame {
            ticket,
            pa: page.info.pa as u64,
            valid_len: page.valid_len as u64,
        })
    }

    pub fn release_mapping(
        &mut self,
        ticket: MapTicket,
        vfs_instance: u64,
    ) -> Option<Arc<CachedPage>> {
        if ticket.vfs_instance != vfs_instance {
            return None;
        }
        let generation = ticket.generation;
        let Some(set) = self.tickets.get_mut(&generation) else {
            return None;
        };
        if !set.remove(&ticket) {
            return None;
        }
        let empty = set.is_empty();
        if empty {
            self.tickets.remove(&generation);
        }
        if let Some(entry_key) = self
            .entries
            .iter()
            .find(|(_, entry)| entry.generation == generation && entry.page.is_some())
            .map(|(key, _)| *key)
        {
            if empty {
                if let Some(entry) = self.entries.get_mut(&entry_key) {
                    if entry.pins == 0 {
                        if let Some(seq) = entry.seq {
                            self.mapped_victims.remove(&(seq, entry_key));
                            self.victims.insert((seq, entry_key));
                        }
                    }
                }
            }
            return None;
        }
        if let Some(retired) = self.retired.get(&generation) {
            if empty && retired.pins == 0 {
                return self.retired.remove(&generation).map(|entry| entry.page);
            }
        }
        None
    }

    pub fn begin_revoke_mapped_victim(&mut self) -> Option<(u64, Vec<MapTicket>)> {
        let (seq, key) = self.mapped_victims.pop_first()?;
        let Some(entry) = self.entries.remove(&key) else {
            return None;
        };
        if entry.page.is_none() || entry.pins != 0 || entry.seq != Some(seq) {
            self.entries.insert(key, entry);
            return None;
        }
        let generation = entry.generation;
        let page = entry.page.expect("ready entry has page");
        let tickets: Vec<MapTicket> = self
            .tickets
            .get(&generation)
            .map(|set| set.iter().copied().collect())
            .unwrap_or_default();
        if tickets.is_empty() {
            self.entries.insert(
                key,
                LiveEntry {
                    generation,
                    page: Some(page),
                    pins: 0,
                    seq: Some(seq),
                },
            );
            self.mapped_victims.insert((seq, key));
            return None;
        }
        self.ready -= 1;
        self.evictions = self.evictions.saturating_add(1);
        self.retired.insert(
            generation,
            RetiredEntry {
                page,
                pins: 0,
            },
        );
        self.revoking.insert(generation);
        Some((generation, tickets))
    }

    pub fn finish_revoke_generation(&mut self, generation: u64) -> Option<Arc<CachedPage>> {
        self.tickets.remove(&generation);
        self.quarantined.remove(&generation);
        self.revoking.remove(&generation);
        if let Some(retired) = self.retired.get(&generation) {
            if retired.pins == 0 {
                return self.retired.remove(&generation).map(|entry| entry.page);
            }
        }
        None
    }

    pub fn quarantine_generation(&mut self, generation: u64) {
        self.quarantined.insert(generation);
    }

    pub fn generations_in_range(&self, first: PageKey, last: PageKey) -> Vec<u64> {
        self.entries
            .range(first..=last)
            .filter_map(|(_, entry)| entry.page.as_ref().map(|_| entry.generation))
            .collect()
    }

    pub fn tickets_for_generations(&self, generations: &[u64]) -> Vec<MapTicket> {
        let mut tickets = Vec::new();
        for generation in generations {
            if let Some(set) = self.tickets.get(generation) {
                tickets.extend(set.iter().copied());
            }
        }
        tickets
    }

    pub fn all_generations(&self) -> Vec<u64> {
        self.entries
            .values()
            .filter_map(|entry| entry.page.as_ref().map(|_| entry.generation))
            .collect()
    }

    pub fn all_tickets(&self) -> Vec<MapTicket> {
        self.tickets
            .values()
            .flat_map(|set| set.iter().copied())
            .collect()
    }

    pub fn is_quarantined_empty(&self) -> bool {
        self.quarantined.is_empty()
    }

    pub fn can_replace(&self) -> bool {
        self.loading.is_empty()
            && self.retired.is_empty()
            && self.tickets.is_empty()
            && self.quarantined.is_empty()
            && self.revoking.is_empty()
            && self.pinned == 0
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
            && self.loading.is_empty()
            && self.retired.is_empty()
            && self.tickets.is_empty()
            && self.quarantined.is_empty()
            && self.revoking.is_empty()
    }

    pub fn invalidate_file(
        &mut self,
        file: FileIdentity,
        first_index: u64,
        last_index: u64,
    ) -> Vec<Arc<CachedPage>> {
        let first = PageKey::new(file, first_index);
        let last = PageKey::new(file, last_index);
        self.invalidate_range(first, last)
    }

    pub fn invalidate_all(&mut self) -> Vec<Arc<CachedPage>> {
        let first = PageKey::new(
            FileIdentity {
                domain: 0,
                mount: 0,
                inode: 0,
            },
            0,
        );
        let last = PageKey::new(
            FileIdentity {
                domain: u64::MAX,
                mount: u64::MAX,
                inode: u64::MAX,
            },
            u64::MAX,
        );
        self.invalidate_range(first, last)
    }

    #[cfg(feature = "page-cache-trace")]
    pub fn set_capacity_for_test(&mut self, capacity: usize) -> Vec<Arc<CachedPage>> {
        self.capacity = capacity;
        self.invalidate_all()
    }
}
