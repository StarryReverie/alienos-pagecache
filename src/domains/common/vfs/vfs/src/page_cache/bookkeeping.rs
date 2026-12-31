//! Bounded frame-backed page bookkeeping with generation references,
//! single-flight loading, retired pages, and ordered invalidation.

use alloc::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
    vec::Vec,
};
use core::ops::Bound;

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
    pub active_quota: usize,
    pub active_slots: usize,
    pub active_loading: usize,
    pub mapped_loading: usize,
    pub active_ready: usize,
    pub mapped_ready: usize,
    pub allocated_loading: usize,
    pub quarantined: usize,
    pub active_evictions: u64,
    pub pressure_releases: u64,
    pub active_pressure_releases: u64,
    pub mapped_pressure_releases: u64,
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PageClass {
    Active,
    Mapped,
}

struct LiveEntry {
    generation: u64,
    page: Option<Arc<CachedPage>>,
    pins: usize,
    seq: Option<u64>,
    class: PageClass,
}

struct RetiredEntry {
    page: Arc<CachedPage>,
    pins: usize,
}

struct LoadingSlot {
    key: PageKey,
    waiters: Vec<Arc<WaitTicket>>,
    invalidated: bool,
    class: PageClass,
    reservation_active: bool,
    frame_charged: bool,
}

pub(crate) enum Lookup {
    Ready(PageToken),
    Loading(u64),
    Absent,
}

pub(crate) struct Admission {
    pub generation: u64,
    pub class: PageClass,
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

pub(crate) enum AbortRevokeResult {
    Restored,
    Released(Option<Arc<CachedPage>>),
    TemporarilyPinned,
    Quarantined,
}

pub(crate) struct PageCache {
    capacity: usize,
    next_generation: u64,
    next_seq: u64,
    entries: BTreeMap<PageKey, LiveEntry>,
    generation_keys: BTreeMap<u64, PageKey>,
    loading: BTreeMap<u64, LoadingSlot>,
    retired: BTreeMap<u64, RetiredEntry>,
    victims: BTreeSet<(u64, PageKey)>,
    mapped_victims: BTreeSet<(u64, PageKey)>,
    pub(crate) tickets: BTreeMap<u64, BTreeSet<MapTicket>>,
    pub(crate) quarantined: BTreeSet<u64>,
    revoking: BTreeSet<u64>,
    ready: usize,
    active_ready: usize,
    mapped_ready: usize,
    active_slots: usize,
    active_loading: usize,
    mapped_loading: usize,
    allocated_loading: usize,
    pinned: usize,
    failed: u64,
    hits: u64,
    misses: u64,
    evictions: u64,
    active_evictions: u64,
    pressure_releases: u64,
    active_pressure_releases: u64,
    mapped_pressure_releases: u64,
    invalidations: u64,
}

impl PageCache {
    fn insert_live_entry(&mut self, key: PageKey, entry: LiveEntry) {
        self.generation_keys.insert(entry.generation, key);
        self.entries.insert(key, entry);
    }

    fn remove_live_entry(&mut self, key: &PageKey) -> Option<LiveEntry> {
        let entry = self.entries.remove(key)?;
        if self.generation_keys.get(&entry.generation) == Some(key) {
            self.generation_keys.remove(&entry.generation);
        }
        Some(entry)
    }

    pub fn new(capacity: usize) -> Self {
        Self {
            capacity,
            next_generation: 0,
            next_seq: 0,
            entries: BTreeMap::new(),
            generation_keys: BTreeMap::new(),
            loading: BTreeMap::new(),
            retired: BTreeMap::new(),
            victims: BTreeSet::new(),
            mapped_victims: BTreeSet::new(),
            tickets: BTreeMap::new(),
            quarantined: BTreeSet::new(),
            revoking: BTreeSet::new(),
            ready: 0,
            active_ready: 0,
            mapped_ready: 0,
            active_slots: 0,
            active_loading: 0,
            mapped_loading: 0,
            allocated_loading: 0,
            pinned: 0,
            failed: 0,
            hits: 0,
            misses: 0,
            evictions: 0,
            active_evictions: 0,
            pressure_releases: 0,
            active_pressure_releases: 0,
            mapped_pressure_releases: 0,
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
        let resident_pages = self.ready + self.allocated_loading + self.retired.len();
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
            active_quota: self.capacity,
            active_slots: self.active_slots,
            active_loading: self.active_loading,
            mapped_loading: self.mapped_loading,
            active_ready: self.active_ready,
            mapped_ready: self.mapped_ready,
            allocated_loading: self.allocated_loading,
            quarantined: self.quarantined.len(),
            active_evictions: self.active_evictions,
            pressure_releases: self.pressure_releases,
            active_pressure_releases: self.active_pressure_releases,
            mapped_pressure_releases: self.mapped_pressure_releases,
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

    pub fn admit_active(&mut self, key: PageKey) -> Admit {
        let Some(generation) = self.next_generation() else {
            return Admit::GenerationExhausted;
        };
        let mut frame = None;
        let mut discard = None;
        if self.active_slots >= self.capacity {
            let Some((seq, victim_key)) = self.victims.pop_first() else {
                return Admit::Full;
            };
            let removed = self.remove_live_entry(&victim_key);
            match removed {
                Some(entry)
                    if entry.page.is_some()
                        && entry.pins == 0
                        && entry.seq == Some(seq)
                        && entry.class == PageClass::Active =>
                {
                    self.ready -= 1;
                    self.active_ready -= 1;
                    self.active_slots -= 1;
                    self.evictions = self.evictions.saturating_add(1);
                    self.active_evictions = self.active_evictions.saturating_add(1);
                    let page = entry.page.expect("ready entry has page");
                    match Arc::try_unwrap(page) {
                        Ok(page) => frame = Some(page.frame),
                        Err(page) => discard = Some(page),
                    }
                }
                Some(entry) => {
                    self.insert_live_entry(victim_key, entry);
                    return Admit::Full;
                }
                None => return Admit::Full,
            }
        }
        self.active_slots += 1;
        self.active_loading += 1;
        let frame_charged = frame.is_some();
        if frame_charged {
            self.allocated_loading += 1;
        }
        self.insert_live_entry(
            key,
            LiveEntry {
                generation,
                page: None,
                pins: 0,
                seq: None,
                class: PageClass::Active,
            },
        );
        self.loading.insert(
            generation,
            LoadingSlot {
                key,
                waiters: Vec::new(),
                invalidated: false,
                class: PageClass::Active,
                reservation_active: true,
                frame_charged,
            },
        );
        Admit::Reserved(Admission {
            generation,
            class: PageClass::Active,
            frame,
            discard,
        })
    }

    pub fn admit_mapped(&mut self, key: PageKey) -> Admit {
        let Some(generation) = self.next_generation() else {
            return Admit::GenerationExhausted;
        };
        self.mapped_loading += 1;
        self.insert_live_entry(
            key,
            LiveEntry {
                generation,
                page: None,
                pins: 0,
                seq: None,
                class: PageClass::Mapped,
            },
        );
        self.loading.insert(
            generation,
            LoadingSlot {
                key,
                waiters: Vec::new(),
                invalidated: false,
                class: PageClass::Mapped,
                reservation_active: true,
                frame_charged: false,
            },
        );
        Admit::Reserved(Admission {
            generation,
            class: PageClass::Mapped,
            frame: None,
            discard: None,
        })
    }

    pub fn attach_loading_frame(&mut self, generation: u64) -> bool {
        let Some(slot) = self.loading.get_mut(&generation) else {
            return false;
        };
        if !slot.frame_charged {
            slot.frame_charged = true;
            self.allocated_loading += 1;
        }
        true
    }

    fn cancel_loading_reservation(&mut self, slot: &mut LoadingSlot) {
        if !slot.reservation_active {
            return;
        }
        slot.reservation_active = false;
        match slot.class {
            PageClass::Active => {
                self.active_loading -= 1;
                self.active_slots -= 1;
            }
            PageClass::Mapped => {
                self.mapped_loading -= 1;
            }
        }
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
        let mut detach_live = false;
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
                        match entry.class {
                            PageClass::Active => {
                                entry.seq = Some(seq);
                                self.victims.insert((seq, key));
                            }
                            PageClass::Mapped => {
                                let has_tickets = self
                                    .tickets
                                    .get(&generation)
                                    .map_or(false, |set| !set.is_empty());
                                if has_tickets {
                                    entry.seq = Some(seq);
                                    self.mapped_victims.insert((seq, key));
                                } else if self.active_slots < self.capacity {
                                    entry.class = PageClass::Active;
                                    self.mapped_ready -= 1;
                                    self.active_ready += 1;
                                    self.active_slots += 1;
                                    entry.seq = Some(seq);
                                    self.victims.insert((seq, key));
                                } else {
                                    entry.seq = None;
                                    detach_live = true;
                                }
                            }
                        }
                    }
                }
                if detach_live {
                    let removed = self
                        .remove_live_entry(&key)
                        .expect("detached entry missing");
                    self.ready -= 1;
                    self.mapped_ready -= 1;
                    return removed.page;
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
                        if !has_tickets && !self.revoking.contains(&generation) {
                            self.quarantined.remove(&generation);
                            self.revoking.remove(&generation);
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
        if slot.frame_charged {
            self.allocated_loading -= 1;
        }
        if slot.reservation_active {
            match slot.class {
                PageClass::Active => {
                    self.active_loading -= 1;
                }
                PageClass::Mapped => {
                    self.mapped_loading -= 1;
                }
            }
        }
        let live_matches = self.entries.get(&key).map_or(false, |entry| {
            entry.generation == generation && entry.page.is_none()
        });
        if !publish_allowed || slot.invalidated || !live_matches || slot.key != key {
            if slot.reservation_active {
                if slot.class == PageClass::Active {
                    self.active_slots -= 1;
                }
            }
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
        self.insert_live_entry(
            key,
            LiveEntry {
                generation,
                page: Some(page.clone()),
                pins,
                seq: None,
                class: slot.class,
            },
        );
        self.ready += 1;
        match slot.class {
            PageClass::Active => self.active_ready += 1,
            PageClass::Mapped => self.mapped_ready += 1,
        }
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
        if slot.frame_charged {
            self.allocated_loading -= 1;
        }
        if slot.reservation_active {
            match slot.class {
                PageClass::Active => {
                    self.active_loading -= 1;
                    self.active_slots -= 1;
                }
                PageClass::Mapped => {
                    self.mapped_loading -= 1;
                }
            }
        }
        let matches_loading = self.entries.get(&key).map_or(false, |entry| {
            entry.generation == generation && entry.page.is_none()
        });
        if slot.key == key && matches_loading {
            self.remove_live_entry(&key);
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
            let Some(entry) = self.remove_live_entry(&key) else {
                continue;
            };
            self.invalidations = self.invalidations.saturating_add(1);
            if let Some(seq) = entry.seq {
                self.victims.remove(&(seq, key));
                self.mapped_victims.remove(&(seq, key));
            }
            if entry.page.is_none() {
                let generation = entry.generation;
                let mut release_active_slot = false;
                if let Some(slot) = self.loading.get_mut(&generation) {
                    slot.invalidated = true;
                    if slot.reservation_active {
                        slot.reservation_active = false;
                        match slot.class {
                            PageClass::Active => {
                                self.active_loading -= 1;
                                release_active_slot = true;
                            }
                            PageClass::Mapped => {
                                self.mapped_loading -= 1;
                            }
                        }
                    }
                }
                if release_active_slot {
                    self.active_slots -= 1;
                }
                continue;
            }
            self.ready -= 1;
            match entry.class {
                PageClass::Active => {
                    self.active_ready -= 1;
                    self.active_slots -= 1;
                }
                PageClass::Mapped => {
                    self.mapped_ready -= 1;
                }
            }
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

    pub fn take_active_victims(&mut self, limit: usize) -> Vec<Arc<CachedPage>> {
        let mut dropped = Vec::with_capacity(limit.min(32));
        while dropped.len() < limit {
            let Some((seq, key)) = self.victims.pop_first() else {
                break;
            };
            let Some(entry) = self.remove_live_entry(&key) else {
                continue;
            };
            if entry.page.is_none()
                || entry.pins != 0
                || entry.seq != Some(seq)
                || entry.class != PageClass::Active
            {
                if entry.seq == Some(seq) {
                    self.victims.insert((seq, key));
                }
                self.insert_live_entry(key, entry);
                continue;
            }
            self.ready -= 1;
            self.active_ready -= 1;
            self.active_slots -= 1;
            if let Some(page) = entry.page {
                dropped.push(page);
            }
        }
        self.pressure_releases = self
            .pressure_releases
            .saturating_add(dropped.len() as u64);
        self.active_pressure_releases = self
            .active_pressure_releases
            .saturating_add(dropped.len() as u64);
        dropped
    }

    pub fn has_temporary_blockers(&self) -> bool {
        self.pinned > 0 || !self.loading.is_empty()
    }

    pub fn has_reclaimable_mapped(&self) -> bool {
        !self.mapped_victims.is_empty()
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

    fn insert_mapping_ticket(&mut self, key: PageKey, ticket: MapTicket) -> bool {
        let generation = ticket.generation;
        let was_empty = self
            .tickets
            .get(&generation)
            .map_or(true, |set| set.is_empty());
        if !self.tickets.entry(generation).or_default().insert(ticket) {
            return false;
        }
        if was_empty {
            let mut transferred = false;
            let mut moved_seq = None;
            if let Some(entry) = self.entries.get_mut(&key) {
                if entry.generation == generation
                    && entry.page.is_some()
                    && entry.class == PageClass::Active
                {
                    entry.class = PageClass::Mapped;
                    transferred = true;
                    if entry.pins == 0 {
                        moved_seq = entry.seq.take();
                    }
                }
            }
            if transferred {
                self.active_ready -= 1;
                self.mapped_ready += 1;
                self.active_slots -= 1;
                if let Some(seq) = moved_seq {
                    self.victims.remove(&(seq, key));
                    self.mapped_victims.insert((seq, key));
                }
            }
        }
        true
    }

    pub fn lookup_for_map(
        &mut self,
        key: PageKey,
        req: MapRequest,
        vfs_instance: u64,
    ) -> Option<interface::MappedFrame> {
        let (page, generation) = {
            let entry = self.entries.get(&key)?;
            (entry.page.as_ref()?.clone(), entry.generation)
        };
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
        if !self.insert_mapping_ticket(key, ticket) {
            return None;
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
        let generation = {
            let entry = self.entries.get(&key)?;
            if entry.page.is_none()
                || entry.generation != page.info.generation
                || !Arc::ptr_eq(entry.page.as_ref()?, page)
            {
                return None;
            }
            entry.generation
        };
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
        if !self.insert_mapping_ticket(key, ticket) {
            return None;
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
        let empty = {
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
            empty
        };
        if !empty {
            return None;
        }
        if self.revoking.contains(&generation) {
            return None;
        }
        self.quarantined.remove(&generation);
        self.revoking.remove(&generation);
        let entry_key = self
            .generation_keys
            .get(&generation)
            .copied()
            .filter(|key| {
                self.entries
                    .get(key)
                    .map_or(false, |entry| entry.generation == generation && entry.page.is_some())
            });
        if let Some(entry_key) = entry_key {
            let fallback_seq = self.next_seq();
            let mut detach = false;
            let mut reactivated = false;
            {
                let entry = self
                    .entries
                    .get_mut(&entry_key)
                    .expect("live entry disappeared");
                if entry.pins == 0 {
                    let old_seq = entry.seq.take();
                    if let Some(seq) = old_seq {
                        self.mapped_victims.remove(&(seq, entry_key));
                    }
                    if entry.class == PageClass::Mapped {
                        if self.active_slots < self.capacity {
                            let seq = old_seq.unwrap_or(fallback_seq);
                            entry.class = PageClass::Active;
                            entry.seq = Some(seq);
                            self.victims.insert((seq, entry_key));
                            reactivated = true;
                        } else {
                            detach = true;
                        }
                    } else if let Some(seq) = old_seq {
                        self.victims.insert((seq, entry_key));
                    }
                }
            }
            if reactivated {
                self.mapped_ready -= 1;
                self.active_ready += 1;
                self.active_slots += 1;
            }
            if detach {
                let removed = self
                    .remove_live_entry(&entry_key)
                    .expect("detached entry disappeared");
                self.ready -= 1;
                self.mapped_ready -= 1;
                return removed.page;
            }
            return None;
        }
        if let Some(retired) = self.retired.get(&generation) {
            if retired.pins == 0 {
                self.quarantined.remove(&generation);
                self.revoking.remove(&generation);
                return self.retired.remove(&generation).map(|entry| entry.page);
            }
        }
        None
    }

    pub fn begin_revoke_mapped_victim(&mut self) -> Option<u64> {
        let (seq, key) = self.mapped_victims.pop_first()?;
        let Some(entry) = self.remove_live_entry(&key) else {
            return None;
        };
        if entry.page.is_none()
            || entry.pins != 0
            || entry.seq != Some(seq)
            || entry.class != PageClass::Mapped
        {
            self.insert_live_entry(key, entry);
            return None;
        }
        let generation = entry.generation;
        let page = entry.page.expect("ready entry has page");
        let has_tickets = self
            .tickets
            .get(&generation)
            .map_or(false, |set| !set.is_empty());
        if !has_tickets {
            self.insert_live_entry(
                key,
                LiveEntry {
                    generation,
                    page: Some(page),
                    pins: 0,
                    seq: Some(seq),
                    class: PageClass::Mapped,
                },
            );
            self.mapped_victims.insert((seq, key));
            return None;
        }
        self.ready -= 1;
        self.mapped_ready -= 1;
        self.evictions = self.evictions.saturating_add(1);
        self.retired.insert(
            generation,
            RetiredEntry {
                page,
                pins: 0,
            },
        );
        self.revoking.insert(generation);
        Some(generation)
    }

    pub fn take_revoke_ticket_batch(
        &mut self,
        generation: u64,
        batch: &mut Vec<MapTicket>,
        limit: usize,
    ) -> bool {
        batch.clear();
        let Some(set) = self.tickets.get(&generation) else {
            return false;
        };
        for ticket in set.iter().take(limit) {
            batch.push(*ticket);
        }
        !batch.is_empty()
    }

    pub fn next_ticket_batch(
        &self,
        generations: &[u64],
        generation_index: &mut usize,
        after: &mut Option<MapTicket>,
        batch: &mut Vec<MapTicket>,
        limit: usize,
    ) -> bool {
        batch.clear();
        while batch.len() < limit && *generation_index < generations.len() {
            let generation = generations[*generation_index];
            if let Some(set) = self.tickets.get(&generation) {
                let mut use_after = *after;
                let iterator = match use_after {
                    Some(last) => set.range((Bound::Excluded(last), Bound::Unbounded)),
                    None => set.range(..),
                };
                for ticket in iterator {
                    batch.push(*ticket);
                    use_after = Some(*ticket);
                    *after = use_after;
                    if batch.len() == limit {
                        return true;
                    }
                }
                *after = use_after;
            }
            *generation_index += 1;
            *after = None;
        }
        *generation_index < generations.len()
    }

    pub fn acknowledge_revoke_tickets(&mut self, generation: u64, acks: &[interface::RevokeAck]) {
        let mut empty = false;
        if let Some(set) = self.tickets.get_mut(&generation) {
            for ack in acks {
                if ack.status == interface::REVOKE_OK || ack.status == interface::REVOKE_MISSING
                {
                    set.remove(&ack.ticket);
                }
            }
            empty = set.is_empty();
        }
        if empty {
            self.tickets.remove(&generation);
        }
    }

    pub fn revoke_tickets_empty(&self, generation: u64) -> bool {
        self.tickets
            .get(&generation)
            .map_or(true, |set| set.is_empty())
    }

    pub fn note_mapped_pressure_release(&mut self, count: usize) {
        self.pressure_releases = self.pressure_releases.saturating_add(count as u64);
        self.mapped_pressure_releases = self
            .mapped_pressure_releases
            .saturating_add(count as u64);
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
        self.revoking.remove(&generation);
        self.quarantined.insert(generation);
    }

    pub fn is_key_quarantined(&self, key: PageKey) -> bool {
        self.entries
            .get(&key)
            .map_or(false, |entry| self.quarantined.contains(&entry.generation))
    }

    pub fn is_revoking_empty(&self) -> bool {
        self.revoking.is_empty()
    }

    pub fn abort_revoke_generation(&mut self, generation: u64) -> AbortRevokeResult {
        if self.quarantined.contains(&generation) {
            self.revoking.remove(&generation);
            return AbortRevokeResult::Quarantined;
        }
        self.revoking.remove(&generation);
        let Some(retired) = self.retired.get(&generation) else {
            return AbortRevokeResult::Released(None);
        };
        if retired.pins != 0 {
            self.quarantined.insert(generation);
            return AbortRevokeResult::Quarantined;
        }
        let has_tickets = self
            .tickets
            .get(&generation)
            .map_or(false, |set| !set.is_empty());
        if !has_tickets {
            self.quarantined.remove(&generation);
            return AbortRevokeResult::Released(
                self.retired.remove(&generation).map(|entry| entry.page),
            );
        }
        let retired = self.retired.remove(&generation).expect("retired disappeared");
        let key = retired.page.info.key;
        let seq = self.next_seq();
        self.insert_live_entry(
            key,
            LiveEntry {
                generation,
                page: Some(retired.page),
                pins: 0,
                seq: Some(seq),
                class: PageClass::Mapped,
            },
        );
        self.mapped_victims.insert((seq, key));
        self.ready += 1;
        self.mapped_ready += 1;
        self.evictions = self.evictions.saturating_sub(1);
        AbortRevokeResult::Restored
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
