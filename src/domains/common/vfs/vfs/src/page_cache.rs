//! Cache bookkeeping. The caller serializes transitions and performs I/O and
//! notifications after releasing its cache lock.

use alloc::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct PageKey {
    pub domain: u64,
    pub mount: u64,
    pub inode: u64,
    pub index: u64,
}

pub struct PageCache<T> {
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

pub enum Lookup<T> {
    Ready(PinnedPage<T>),
    Loading,
    Fill(u64),
    Full,
}

#[must_use = "return the pin to the cache after copying"]
pub struct PinnedPage<T> {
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
        if self.entries.len() + self.detached.len() == self.capacity {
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

    fn invalidate_all(&mut self) {
        self.invalidate(
            PageKey {
                domain: 0,
                mount: 0,
                inode: 0,
                index: 0,
            },
            PageKey {
                domain: u64::MAX,
                mount: u64::MAX,
                inode: u64::MAX,
                index: u64::MAX,
            },
        );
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

const PAGE_SIZE: usize = 4096;
const CAPACITY: usize = 256;

use alloc::vec::Vec;

use basic::{constants::LinuxErrno, sync::Mutex, AlienResult};
use shared_heap::DVec;
use spin::Lazy;
use vfscore::{inode::VfsInode, utils::VfsNodeType};

use crate::shim::FsShimInode;

struct FilePage {
    bytes: Vec<u8>,
}

struct ReadCache {
    pages: PageCache<FilePage>,
    mutations: usize,
    namespace_changed: bool,
}

static CACHE: Lazy<Mutex<ReadCache>> = Lazy::new(|| {
    Mutex::new(ReadCache {
        pages: PageCache::new(CAPACITY),
        mutations: 0,
        namespace_changed: false,
    })
});

fn fat_inode(inode: &Arc<dyn VfsInode>) -> Option<Arc<FsShimInode>> {
    let shim = inode.clone().downcast_arc::<FsShimInode>().ok()?;
    (shim.fs_domain_ident().as_slice() == b"fatfs-1").then_some(shim)
}

pub fn may_be_fat_parent(path: &vfscore::path::VfsPath) -> bool {
    path.parent()
        .exists()
        .and_then(|parent| parent.inode())
        .map_or(true, |inode| fat_inode(&inode).is_some())
}

fn identity(shim: &FsShimInode, inode: &dyn VfsInode) -> Option<(PageKey, u64)> {
    let fs = shim.fs_domain();
    let domain = fs.domain_id();
    let stat = inode.get_attr().ok()?;
    if domain != fs.domain_id() || stat.st_dev == 0 || stat.st_ino == 0 {
        return None;
    }
    Some((
        PageKey {
            domain,
            mount: stat.st_dev,
            inode: stat.st_ino,
            index: 0,
        },
        stat.st_size,
    ))
}

fn trace_hit(_key: PageKey) {
    #[cfg(feature = "page-cache-trace")]
    basic::println!("VFS_PAGE_CACHE_HIT {}", _key.index);
}

fn trace_fill(_key: PageKey) {
    #[cfg(feature = "page-cache-trace")]
    basic::println!("VFS_PAGE_CACHE_FILL {}", _key.index);
}

pub struct Mutation;

impl Drop for Mutation {
    fn drop(&mut self) {
        CACHE.lock().mutations -= 1;
    }
}

pub fn namespace_mutation() -> Mutation {
    let mut state = CACHE.lock();
    // The FAT adapter can create a second inode for an existing object after
    // rename. Suspend cache admission until alias identity is guaranteed.
    state.namespace_changed = true;
    state.mutations += 1;
    state.pages.invalidate_all();
    Mutation
}

pub fn mutate(inode: &Arc<dyn VfsInode>, offset: u64, end: u64) -> Option<Mutation> {
    let shim = fat_inode(inode)?;
    let mut state = CACHE.lock();
    state.mutations += 1;
    drop(state);

    let file = identity(&shim, inode.as_ref());
    let mut state = CACHE.lock();
    if let Some((key, size)) = file {
        let first = PageKey {
            index: offset.min(size) / PAGE_SIZE as u64,
            ..key
        };
        let last = PageKey {
            index: end / PAGE_SIZE as u64,
            ..key
        };
        state.pages.invalidate(first, last);
    } else {
        state.pages.invalidate_all();
    }
    Some(Mutation)
}

pub fn read(
    inode: &Arc<dyn VfsInode>,
    offset: u64,
    mut output: DVec<u8>,
) -> AlienResult<(DVec<u8>, usize)> {
    let Some(shim) = fat_inode(inode) else {
        return Ok(inode.read_at(offset, output)?);
    };
    if inode.inode_type() != VfsNodeType::File {
        return Ok(inode.read_at(offset, output)?);
    }
    let Some((mut key, _)) = identity(&shim, inode.as_ref()) else {
        return Ok(inode.read_at(offset, output)?);
    };

    offset
        .checked_add(output.len() as u64)
        .ok_or(LinuxErrno::EINVAL)?;
    let mut copied = 0;
    let mut just_filled = None;
    while copied < output.len() {
        let position = offset + copied as u64;
        key.index = position / PAGE_SIZE as u64;
        let within = (position % PAGE_SIZE as u64) as usize;
        let lookup = {
            let mut state = CACHE.lock();
            if state.namespace_changed || state.mutations != 0 {
                None
            } else {
                Some(state.pages.lookup(key))
            }
        };
        match lookup {
            Some(Lookup::Ready(page)) => {
                let bytes = &page.data().bytes;
                let count = (output.len() - copied).min(bytes.len().saturating_sub(within));
                if count != 0 {
                    output.as_mut_slice()[copied..copied + count]
                        .copy_from_slice(&bytes[within..within + count]);
                }
                let eof = count == 0 || (bytes.len() < PAGE_SIZE && within + count == bytes.len());
                CACHE.lock().pages.release(page);
                if just_filled.take() != Some(key) {
                    trace_hit(key);
                }
                copied += count;
                if eof {
                    break;
                }
            }
            Some(Lookup::Fill(fill)) => {
                let result: AlienResult<_> = (|| {
                    let (buf, valid) =
                        inode.read_at(position - within as u64, DVec::new(0, PAGE_SIZE))?;
                    if valid > buf.len() || valid > PAGE_SIZE {
                        return Err(LinuxErrno::EIO);
                    }
                    let mut bytes = Vec::new();
                    bytes
                        .try_reserve_exact(valid)
                        .map_err(|_| LinuxErrno::ENOMEM)?;
                    bytes.extend_from_slice(&buf.as_slice()[..valid]);
                    Ok(FilePage { bytes })
                })();
                let current = shim.fs_domain().domain_id() == key.domain;
                let mut state = CACHE.lock();
                match result {
                    Ok(page) => {
                        let published = state.pages.complete(key, fill, current.then_some(page));
                        drop(state);
                        if published {
                            just_filled = Some(key);
                            trace_fill(key);
                        }
                    }
                    Err(error) => {
                        state.pages.complete(key, fill, None);
                        if copied == 0 {
                            return Err(error);
                        }
                        break;
                    }
                }
                if !current {
                    if copied == 0 {
                        return Ok(inode.read_at(offset, output)?);
                    }
                    break;
                }
            }
            Some(Lookup::Loading | Lookup::Full) => {
                if let Err(error) = basic::yield_now() {
                    if copied == 0 {
                        return Err(error);
                    }
                    break;
                }
            }
            None => {
                if copied == 0 {
                    return Ok(inode.read_at(offset, output)?);
                }
                break;
            }
        }
    }
    Ok((output, copied))
}
