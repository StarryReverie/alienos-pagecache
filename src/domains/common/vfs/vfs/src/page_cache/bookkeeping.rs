//! Bounded page bookkeeping with reservation, pin, and range invalidation state.

use alloc::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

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

pub(crate) struct PageCache<T> {
    capacity: usize,
    next_fill: u64,
    entries: BTreeMap<PageKey, Entry<T>>,
    victims: BTreeSet<(u64, PageKey)>,
    detached: BTreeMap<u64, usize>,
}

struct Entry<T> {
    fill: u64,
    data: Option<Arc<T>>,
    pins: usize,
}

pub(crate) enum Lookup<T> {
    Ready(PinnedPage<T>),
    Loading,
    Fill(u64),
    Full,
}

#[must_use = "return the pin to the cache after copying"]
pub(crate) struct PinnedPage<T> {
    key: PageKey,
    fill: u64,
    data: Arc<T>,
}

impl<T> PinnedPage<T> {
    pub fn data(&self) -> &T {
        &self.data
    }
}

impl<T> PageCache<T> {
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity,
            next_fill: 0,
            entries: BTreeMap::new(),
            victims: BTreeSet::new(),
            detached: BTreeMap::new(),
        }
    }

    pub fn lookup(&mut self, key: PageKey) -> Lookup<T> {
        if let Some(entry) = self.entries.get_mut(&key) {
            let Some(data) = &entry.data else {
                return Lookup::Loading;
            };
            if entry.pins == 0 {
                self.victims.remove(&(entry.fill, key));
            }
            entry.pins += 1;
            return Lookup::Ready(PinnedPage {
                key,
                fill: entry.fill,
                data: data.clone(),
            });
        }
        if self.entries.len() + self.detached.len() >= self.capacity {
            let Some((_, victim)) = self.victims.pop_first() else {
                return Lookup::Full;
            };
            self.entries.remove(&victim);
        }
        let fill = self.next_fill;
        self.next_fill = fill
            .checked_add(1)
            .expect("page fill identifiers exhausted");
        self.entries.insert(
            key,
            Entry {
                fill,
                data: None,
                pins: 0,
            },
        );
        Lookup::Fill(fill)
    }

    pub fn complete(&mut self, key: PageKey, fill: u64, data: Option<T>) -> bool {
        if self.detached.remove(&fill).is_some() {
            return false;
        }
        let Some(entry) = self.entries.get_mut(&key) else {
            return false;
        };
        if entry.fill != fill || entry.data.is_some() {
            return false;
        }
        if let Some(data) = data {
            entry.data = Some(Arc::new(data));
            self.victims.insert((fill, key));
            true
        } else {
            self.entries.remove(&key);
            false
        }
    }

    pub fn release(&mut self, page: PinnedPage<T>) {
        let PinnedPage { key, fill, data } = page;
        drop(data);
        if let Some(entry) = self
            .entries
            .get_mut(&key)
            .filter(|entry| entry.fill == fill)
        {
            entry.pins -= 1;
            if entry.pins == 0 {
                self.victims.insert((fill, key));
            }
        } else if let Some(pins) = self.detached.get_mut(&fill) {
            *pins -= 1;
            if *pins == 0 {
                self.detached.remove(&fill);
            }
        }
    }

    pub fn invalidate_all(&mut self) {
        let entries = core::mem::take(&mut self.entries);
        self.victims.clear();
        for (_, entry) in entries {
            if entry.data.is_none() || entry.pins != 0 {
                self.detached.insert(entry.fill, entry.pins);
            }
        }
    }

    pub fn invalidate(&mut self, first: PageKey, last: PageKey) {
        let mut cursor = first;
        while let Some((&key, _)) = self.entries.range(cursor..=last).next() {
            let entry = self.entries.remove(&key).expect("entry found by range");
            self.victims.remove(&(entry.fill, key));
            if entry.data.is_none() || entry.pins != 0 {
                self.detached.insert(entry.fill, entry.pins);
            }
            // The removed key is absent, so the inclusive search progresses.
            cursor = key;
        }
    }
}
