use alloc::{sync::Arc, vec::Vec};

use basic::{
    constants::{io::OpenFlags, AT_FDCWD},
    AlienError, AlienResult,
};
use interface::{
    InodeID, MapAcquireOutcome, MapRequest, MapTicket, ReclaimBatchResult, VfsDomain,
    VFS_ROOT_ID, VFS_STDIN_ID, VFS_STDOUT_ID,
};
use shared_heap::{DBox, DVec};
use spin::{Lazy, Once};
use vfscore::utils::VfsFileStat;

use crate::processor::current_task;

static VFS_DOMAIN: Once<Arc<dyn VfsDomain>> = Once::new();

pub fn init_vfs_domain(vfs_domain: Arc<dyn VfsDomain>) {
    VFS_DOMAIN.call_once(|| vfs_domain);
}

pub static STDIN: Lazy<Arc<ShimFile>> = Lazy::new(|| Arc::new(ShimFile::new(VFS_STDIN_ID)));

pub static STDOUT: Lazy<Arc<ShimFile>> = Lazy::new(|| Arc::new(ShimFile::new(VFS_STDOUT_ID)));

/// equal to Arc<dyn VfsDentry>
#[derive(Debug)]
pub struct ShimFile {
    id: InodeID,
}

impl ShimFile {
    pub const fn new(id: InodeID) -> Self {
        Self { id }
    }
    pub fn inode_id(&self) -> InodeID {
        self.id
    }

    fn get_attr(&self) -> AlienResult<DBox<VfsFileStat>> {
        let attr = DBox::<VfsFileStat>::new_uninit();
        let res = VFS_DOMAIN.get().unwrap().vfs_getattr(self.id, attr);
        res
    }

    pub(crate) fn read_at(
        &self,
        offset: u64,
        buf: DVec<u8>,
    ) -> AlienResult<(DVec<u8>, usize)> {
        let res = VFS_DOMAIN.get().unwrap().vfs_read_at(self.id, offset, buf);
        res
    }

    pub(crate) fn map_acquire(
        &self,
        offset: u64,
        req: MapRequest,
    ) -> AlienResult<MapAcquireOutcome> {
        VFS_DOMAIN
            .get()
            .unwrap()
            .vfs_map_acquire(self.id, offset, req)
    }

    pub(crate) fn get_size(&self) -> AlienResult<u64> {
        Ok(self.get_attr()?.st_size)
    }

    pub(crate) fn inode_type(&self) -> AlienResult<vfscore::utils::VfsNodeType> {
        VFS_DOMAIN.get().unwrap().vfs_inode_type(self.id)
    }
}

pub(crate) fn map_release(ticket: MapTicket) -> AlienResult<()> {
    if let Some(vfs) = VFS_DOMAIN.get() {
        vfs.vfs_map_release(ticket)
    } else {
        Ok(())
    }
}

pub(crate) fn reclaim_batch(max_frames: usize) -> AlienResult<ReclaimBatchResult> {
    let vfs = VFS_DOMAIN.get().ok_or(AlienError::EIO)?;
    vfs.vfs_reclaim_batch(max_frames)
}

impl Drop for ShimFile {
    fn drop(&mut self) {
        let _ = VFS_DOMAIN.get().unwrap().vfs_close(self.id);
    }
}

pub fn read_all(file_name: &str, buf: &mut Vec<u8>) -> bool {
    let task = current_task();
    let path = if task.is_none() {
        (VFS_ROOT_ID, VFS_ROOT_ID)
    } else {
        user_path_at(AT_FDCWD, file_name).unwrap()
    };
    let name = DVec::from_slice(file_name.as_bytes());
    let res = VFS_DOMAIN.get().unwrap().vfs_open(
        path.1,
        &name,
        name.len(),
        0,
        OpenFlags::O_RDONLY.bits(),
    );
    if res.is_err() {
        info!("open file {} failed, err:{:?}", file_name, res.err());
        return false;
    }
    let shim_file = ShimFile::new(res.unwrap());
    let size = shim_file.get_attr().unwrap().st_size;
    let mut offset = 0;
    let mut tmp = DVec::new_uninit(1024);
    let mut res;
    while offset < size {
        (tmp, res) = shim_file.read_at(offset, tmp).unwrap();
        offset += res as u64;
        buf.extend_from_slice(&tmp.as_slice()[..res]);
    }
    assert_eq!(offset, size);
    true
}

fn user_path_at(fd: isize, path: &str) -> AlienResult<(InodeID, InodeID)> {
    info!("user_path_at fd: {},path:{}", fd, path);
    let task = current_task().unwrap();
    let res = if !path.starts_with('/') {
        if fd == AT_FDCWD {
            let fs_context = &task.inner().fs_info;
            (VFS_ROOT_ID, fs_context.cwd.id)
        } else {
            let fd = fd as usize;
            let file = task.get_file(fd).ok_or(AlienError::EBADF)?;
            (VFS_ROOT_ID, file.inode_id())
        }
    } else {
        (VFS_ROOT_ID, VFS_ROOT_ID)
    };
    Ok(res)
}
