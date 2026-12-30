//! VFS-facing page cache policy. The bookkeeping module owns reservation and
//! pin accounting; this module decides admission, validates file identity,
//! performs backend I/O without holding the cache lock, and publishes fills.

mod bookkeeping;
mod hooks;

use alloc::{sync::Arc, vec::Vec};

use basic::{constants::LinuxErrno, sync::Mutex, AlienResult};
use bookkeeping::{FileIdentity, Lookup, PageCache, PageKey};
use hooks::TraceState;
use shared_heap::DVec;
use spin::Lazy;
use vfscore::{inode::VfsInode, utils::VfsNodeType};

use crate::shim::FsShimInode;

const PAGE_SIZE: usize = 4096;
const CAPACITY: usize = 256;

struct FilePage {
    bytes: Vec<u8>,
}

impl FilePage {
    fn copy_to(&self, within: usize, output: &mut [u8]) -> (usize, bool) {
        let count = output.len().min(self.bytes.len().saturating_sub(within));
        if count != 0 {
            output[..count].copy_from_slice(&self.bytes[within..within + count]);
        }
        let eof =
            count == 0 || (self.bytes.len() < PAGE_SIZE && within + count == self.bytes.len());
        (count, eof)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Admission {
    Enabled,
    SuspendedAfterNamespaceChange,
}

struct ReadCache {
    pages: PageCache<FilePage>,
    mutations: usize,
    admission: Admission,
    hooks: hooks::Hooks,
}

impl ReadCache {
    fn begin_mutation(&mut self) {
        self.mutations += 1;
        self.hooks.bump_epoch();
    }

    fn begin_namespace_mutation(&mut self) {
        self.admission = Admission::SuspendedAfterNamespaceChange;
        self.mutations += 1;
        self.hooks.bump_epoch();
        self.pages.invalidate_all();
    }

    fn invalidate_range(&mut self, file: FileIdentity, size: u64, offset: u64, end: u64) {
        let first = PageKey::new(file, offset.min(size) / PAGE_SIZE as u64);
        let last = PageKey::new(file, end / PAGE_SIZE as u64);
        self.pages.invalidate(first, last);
    }
}

static CACHE: Lazy<Mutex<ReadCache>> = Lazy::new(|| {
    Mutex::new(ReadCache {
        pages: PageCache::new(CAPACITY),
        mutations: 0,
        admission: Admission::Enabled,
        hooks: hooks::Hooks::new(),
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

fn identity(shim: &FsShimInode, inode: &dyn VfsInode) -> Option<(FileIdentity, u64)> {
    let fs = shim.fs_domain();
    let domain = fs.domain_id();
    let stat = inode.get_attr().ok()?;
    if domain != fs.domain_id() || stat.st_dev == 0 || stat.st_ino == 0 {
        return None;
    }
    Some((
        FileIdentity {
            domain,
            mount: stat.st_dev,
            inode: stat.st_ino,
        },
        stat.st_size,
    ))
}

#[cfg(feature = "page-cache-trace")]
pub fn arm_test_hook(dentry: &Arc<dyn vfscore::dentry::VfsDentry>, path: &str) {
    if !hooks::is_test_hook_path(path) {
        return;
    }
    let Ok(inode) = dentry.inode() else {
        return;
    };
    let Some(shim) = fat_inode(&inode) else {
        return;
    };
    let Some((file, _)) = identity(&shim, inode.as_ref()) else {
        return;
    };
    CACHE.lock().hooks.arm(file, path);
}

pub struct Mutation;

impl Drop for Mutation {
    fn drop(&mut self) {
        CACHE.lock().mutations -= 1;
    }
}

pub fn namespace_mutation() -> Mutation {
    CACHE.lock().begin_namespace_mutation();
    Mutation
}

pub fn mutate(inode: &Arc<dyn VfsInode>, offset: u64, end: u64) -> Option<Mutation> {
    let shim = fat_inode(inode)?;
    CACHE.lock().begin_mutation();

    let file = identity(&shim, inode.as_ref());
    let mut state = CACHE.lock();
    if let Some((file, size)) = file {
        state.invalidate_range(file, size, offset, end);
    } else {
        state.pages.invalidate_all();
    }
    Some(Mutation)
}

fn read_backend(
    inode: &Arc<dyn VfsInode>,
    offset: u64,
    output: DVec<u8>,
) -> AlienResult<(DVec<u8>, usize)> {
    Ok(inode.read_at(offset, output)?)
}

fn fill_page(
    inode: &Arc<dyn VfsInode>,
    page_offset: u64,
    key: &PageKey,
    fill_epoch: u64,
) -> AlienResult<FilePage> {
    let (buf, valid) = inode.read_at(page_offset, DVec::new_uninit(PAGE_SIZE))?;
    if valid > buf.len() || valid > PAGE_SIZE {
        return Err(LinuxErrno::EIO);
    }
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(valid)
        .map_err(|_| LinuxErrno::ENOMEM)?;
    bytes.extend_from_slice(&buf.as_slice()[..valid]);
    let page = FilePage { bytes };
    hooks::wait_pause_mutation(key, fill_epoch)?;
    Ok(page)
}

pub fn read(
    inode: &Arc<dyn VfsInode>,
    offset: u64,
    mut output: DVec<u8>,
) -> AlienResult<(DVec<u8>, usize)> {
    let Some(shim) = fat_inode(inode) else {
        return read_backend(inode, offset, output);
    };
    if inode.inode_type() != VfsNodeType::File {
        return read_backend(inode, offset, output);
    }
    let Some((file, _)) = identity(&shim, inode.as_ref()) else {
        return read_backend(inode, offset, output);
    };
    let mut key = PageKey::new(file, 0);
    if CACHE.lock().uncertain_identity(&key) {
        return read_backend(inode, offset, output);
    }

    offset
        .checked_add(output.len() as u64)
        .ok_or(LinuxErrno::EINVAL)?;
    let mut copied = 0;
    let mut trace = TraceState::new();
    while copied < output.len() {
        let position = offset + copied as u64;
        key.index = position / PAGE_SIZE as u64;
        let within = (position % PAGE_SIZE as u64) as usize;
        let lookup = {
            let mut state = CACHE.lock();
            if state.admission != Admission::Enabled || state.mutations != 0 {
                None
            } else {
                let lookup = state.pages.lookup(key);
                if matches!(&lookup, Lookup::Loading) {
                    state.note_loading(&key);
                }
                Some(lookup)
            }
        };
        match lookup {
            Some(Lookup::Ready(page)) => {
                let (count, eof) =
                    page.data()
                        .copy_to(within, &mut output.as_mut_slice()[copied..]);
                CACHE.lock().pages.release(page);
                trace.on_hit(key);
                copied += count;
                if eof {
                    break;
                }
            }
            Some(Lookup::Fill(fill)) => {
                let plan = CACHE.lock().begin_fill(&key);
                let fill_epoch = plan.epoch;
                let injected_error = match hooks::resolve_fill(&key, fill, plan) {
                    Ok(error) => error,
                    Err(error) => {
                        if copied == 0 {
                            return Err(error);
                        }
                        break;
                    }
                };
                let result = if let Some(error) = injected_error {
                    Err(error)
                } else {
                    fill_page(inode, position - within as u64, &key, fill_epoch)
                };
                let current = shim.fs_domain().domain_id() == key.file.domain;
                let mut state = CACHE.lock();
                match result {
                    Ok(page) => {
                        let published = state.pages.complete(key, fill, current.then_some(page));
                        drop(state);
                        if published {
                            trace.on_fill(key);
                        } else {
                            trace.on_reject(key);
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
                        return read_backend(inode, offset, output);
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
                    return read_backend(inode, offset, output);
                }
                break;
            }
        }
    }
    Ok((output, copied))
}
