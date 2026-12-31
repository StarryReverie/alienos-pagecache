use alloc::{
    collections::{BTreeMap, BTreeSet},
    string::String,
    sync::{Arc, Weak},
    vec::Vec,
};
use core::{
    fmt::{Debug, Formatter},
    ops::Range,
    sync::atomic::{AtomicU64, Ordering},
};

use basic::{
    config::*,
    constants::{
        aux::*,
        io::{MMapFlags, ProtFlags},
        PrLimitResType, RLimit64,
    },
    sync::Mutex,
    AlienError, AlienResult,
};
use interface::{MapRequest, MapTicket, REVOKE_MISSING, REVOKE_OK, REVOKE_PENDING_FENCE};
use memory_addr::{align_up_4k, VirtAddr};
use ptable::{VmIo, VmSpace};
use small_index::IndexAllocator;
use spin::Lazy;

use crate::{
    elf::{ELFInfo, VmmPageAllocator},
    utils::SlotVec,
    vfs_shim::ShimFile,
};

pub static TID_MANAGER: Lazy<Mutex<IndexAllocator<MAX_THREAD_NUM>>> =
    Lazy::new(|| Mutex::new(IndexAllocator::new()));

#[derive(Debug, Ord, PartialOrd, Eq, PartialEq)]
pub struct TidHandle(pub usize);

impl TidHandle {
    /// 获取一个新的线程 tid (来自于 `TID_MANAGER` 分配)
    pub fn new() -> Option<Self> {
        let tid = TID_MANAGER.lock().allocate();
        if tid.is_err() {
            return None;
        }
        Some(Self(tid.unwrap()))
    }

    pub fn raw(&self) -> usize {
        self.0
    }
}

impl Drop for TidHandle {
    fn drop(&mut self) {
        TID_MANAGER.lock().deallocate(self.0).unwrap();
    }
}

#[derive(Clone)]
pub struct FdManager {
    fd_table: SlotVec<Arc<ShimFile>>,
}

impl Debug for FdManager {
    fn fmt(&self, f: &mut Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("FdManager")
            .field("index_map_size", &MAX_FD_NUM)
            .finish()
    }
}

impl FdManager {
    pub fn new() -> Self {
        Self {
            fd_table: SlotVec::with_capacity(MAX_FD_NUM),
        }
    }
    pub fn get(&self, fd: usize) -> Option<Arc<ShimFile>> {
        self.fd_table.get(fd).cloned()
    }

    pub fn insert(&mut self, file: Arc<ShimFile>) -> usize {
        self.fd_table.put(file)
    }

    pub fn remove(&mut self, fd: usize) -> Option<Arc<ShimFile>> {
        self.fd_table.remove(fd)
    }

    pub fn insert_to(&mut self, fd: usize, file: Arc<ShimFile>) -> Option<Arc<ShimFile>> {
        self.fd_table.put_at(fd, file)
    }
}
#[derive(Debug, Clone)]
pub struct HeapInfo {
    /// 堆使用到的位置
    pub current: usize,
    /// 堆空间的起始位置
    pub start: usize,
    /// 堆空间的末尾位置
    pub end: usize,
}

impl HeapInfo {
    /// 新建一个 HeapInfo
    pub fn new(start: usize, end: usize) -> Self {
        HeapInfo {
            current: start,
            start,
            end,
        }
    }
    pub fn contains(&self, addr: usize) -> bool {
        addr >= self.start && addr < self.end
    }
}

#[derive(Debug)]
pub struct UserStack {
    virt_stack_top: VirtAddr,
    stack_size: usize,
    pos: VirtAddr,
    argv: Vec<String>,
    envp: Vec<String>,
    aux_vec: AuxVec,
    exec_path: String,
}

impl UserStack {
    pub fn new(
        virt_stack_top: VirtAddr,
        argv: Vec<String>,
        envp: Vec<String>,
        aux_vec: AuxVec,
        exec_path: String,
    ) -> Self {
        Self {
            virt_stack_top,
            stack_size: USER_STACK_SIZE,
            pos: virt_stack_top,
            argv,
            envp,
            aux_vec,
            exec_path,
        }
    }

    pub fn init(&mut self, vm_space: &mut VmSpace<VmmPageAllocator>) -> AlienResult<VirtAddr> {
        let envp_pointers = self.push_envp(vm_space)?;
        let argv_pointers = self.push_argv(vm_space)?;
        // push padding to the top of stack of the process
        self.align_to(8)?;
        self.push_aux_vec(vm_space)?;
        self.push_u64(0, vm_space)?;
        self.push_vec_u64(&envp_pointers, vm_space)?;
        self.push_u64(0, vm_space)?;
        self.push_vec_u64(&argv_pointers, vm_space)?;
        self.push_u64(self.argv.len() as _, vm_space)
    }
    pub fn top(&self) -> VirtAddr {
        self.pos
    }

    fn push_aux_vec(&mut self, vm_space: &mut VmSpace<VmmPageAllocator>) -> AlienResult<()> {
        let random_ptr = self.push_bytes(&[0u8; 16], vm_space)?;
        // padding
        self.push_bytes(&[0u8; 8], vm_space)?;
        // push platform and exec path
        let platform = self.push_str("riscv", vm_space)?;
        let ex_path = self.push_str(&self.exec_path.clone(), vm_space)?;
        self.aux_vec.set(AT_PLATFORM, platform.as_usize() as _)?;
        self.aux_vec.set(AT_EXECFN, ex_path.as_usize() as _)?;
        self.aux_vec.set(AT_RANDOM, random_ptr.as_usize() as _)?;

        self.push_u64(0, vm_space)?;
        for (key, val) in self.aux_vec.table().clone() {
            self.push_u64(val, vm_space)?;
            self.push_u64(key as _, vm_space)?;
        }
        Ok(())
    }

    fn push_argv(&mut self, vm_space: &mut VmSpace<VmmPageAllocator>) -> AlienResult<Vec<u64>> {
        let mut data_ptrs = Vec::with_capacity(self.argv.len());
        for data in self.argv.to_vec().iter().rev() {
            let addr = self.push_str(data, vm_space)?;
            data_ptrs.push(addr.as_usize() as _);
        }
        Ok(data_ptrs)
    }

    fn push_envp(&mut self, vm_space: &mut VmSpace<VmmPageAllocator>) -> AlienResult<Vec<u64>> {
        let mut data_ptrs = Vec::with_capacity(self.envp.len());
        for data in self.envp.to_vec().iter().rev() {
            let addr = self.push_str(data, vm_space)?;
            data_ptrs.push(addr.as_usize() as _);
        }
        Ok(data_ptrs)
    }

    fn push_vec_u64(
        &mut self,
        data: &[u64],
        vm_space: &mut VmSpace<VmmPageAllocator>,
    ) -> AlienResult<()> {
        for data in data.iter() {
            self.push_u64(*data, vm_space)?;
        }
        Ok(())
    }

    pub fn push_u64(
        &mut self,
        data: u64,
        vm_space: &mut VmSpace<VmmPageAllocator>,
    ) -> AlienResult<VirtAddr> {
        if self.pos < self.virt_stack_top - self.stack_size {
            return Err(AlienError::ENOSPC);
        }
        self.pos -= 8;
        vm_space.write_val(self.pos, &data).unwrap();
        Ok(self.pos)
    }

    pub fn push_str(
        &mut self,
        data: &str,
        vm_space: &mut VmSpace<VmmPageAllocator>,
    ) -> AlienResult<VirtAddr> {
        self.push_bytes(data.as_bytes(), vm_space)
    }

    fn push_bytes(
        &mut self,
        data: &[u8],
        vm_space: &mut VmSpace<VmmPageAllocator>,
    ) -> AlienResult<VirtAddr> {
        let len = data.len();
        self.pos -= len;
        self.pos = self.pos.align_down(8usize);
        if self.pos < self.virt_stack_top - self.stack_size {
            return Err(AlienError::ENOSPC);
        }
        vm_space.write_bytes(self.pos, data).unwrap();
        Ok(self.pos)
    }

    fn align_to(&mut self, align: usize) -> AlienResult<VirtAddr> {
        let new_pos = self.pos.align_down(align);
        if new_pos < self.virt_stack_top - self.stack_size {
            return Err(AlienError::ENOSPC);
        }
        self.pos = new_pos;
        Ok(self.pos)
    }
}

#[derive(Clone, Default, Debug)]
pub struct AuxVec {
    table: BTreeMap<usize, u64>,
}

impl AuxVec {
    pub const fn new() -> AuxVec {
        AuxVec {
            table: BTreeMap::new(),
        }
    }
    pub fn from_elf_info(elfinfo: &ELFInfo) -> AlienResult<Self> {
        let mut auxvec = AuxVec::new();
        auxvec.set(AT_PHNUM, elfinfo.ph_num as _)?;
        auxvec.set(AT_PAGESZ, FRAME_SIZE as _)?;
        auxvec.set(AT_BASE, elfinfo.bias as _)?;
        auxvec.set(AT_ENTRY, elfinfo.entry.as_usize() as _)?;
        auxvec.set(AT_PHENT, elfinfo.ph_entry_size as _)?;
        auxvec.set(AT_PHDR, elfinfo.ph_drift as _)?;
        auxvec.set(AT_GID, 0)?;
        auxvec.set(AT_EGID, 0)?;
        auxvec.set(AT_UID, 0)?;
        auxvec.set(AT_EUID, 0)?;
        auxvec.set(AT_SECURE, 0)?;
        Ok(auxvec)
    }
}

impl AuxVec {
    pub fn set(&mut self, key: usize, val: u64) -> AlienResult<()> {
        if key == 0 || key == AT_IGNORE {
            return Err(AlienError::EINVAL);
        }
        self.table
            .entry(key)
            .and_modify(|val_mut| *val_mut = val)
            .or_insert(val);
        Ok(())
    }

    pub fn get(&self, key: usize) -> Option<u64> {
        self.table.get(&key).copied()
    }

    pub fn del(&mut self, key: usize) -> Option<u64> {
        self.table.remove(&key)
    }

    pub fn table(&self) -> &BTreeMap<usize, u64> {
        &self.table
    }
}

#[derive(Debug, Clone)]
pub enum PageSlot {
    Pending {
        req: MapRequest,
        region_start: usize,
        region_version: u64,
        file_offset: u64,
    },
    Resident {
        ticket: MapTicket,
        region_version: u64,
    },
    Clearing {
        ticket: MapTicket,
        region_version: u64,
    },
    Private {
        region_version: u64,
    },
}

#[derive(Debug, Clone)]
/// The Process should manage the mmap info
pub struct MMapInfo {
    map_start: usize,
    regions: Vec<MMapRegion>,
    slots: BTreeMap<usize, PageSlot>,
    next_attempt: u64,
    next_version: u64,
}

#[derive(Debug, Clone)]
pub struct MMapRegion {
    pub start: usize,
    pub len: usize,
    pub map_len: usize,
    pub prot: ProtFlags,
    pub flags: MMapFlags,
    pub fd: Option<Arc<ShimFile>>,
    pub offset: usize,
    pub version: u64,
}

static NEXT_SPACE_ID: AtomicU64 = AtomicU64::new(1);
static SPACES: Lazy<Mutex<BTreeMap<u64, Weak<AddressSpace>>>> =
    Lazy::new(|| Mutex::new(BTreeMap::new()));

#[derive(Debug)]
pub struct AddressSpace {
    pub id: u64,
    pub vm: Mutex<VmSpace<VmmPageAllocator>>,
    pub mmap: Mutex<MMapInfo>,
}

impl AddressSpace {
    fn register(id: u64, space: &Arc<AddressSpace>) {
        SPACES.lock().insert(id, Arc::downgrade(space));
    }

    pub fn new(vm: VmSpace<VmmPageAllocator>, mmap: MMapInfo) -> Arc<Self> {
        let id = NEXT_SPACE_ID.fetch_add(1, Ordering::SeqCst);
        let space = Arc::new(Self {
            id,
            vm: Mutex::new(vm),
            mmap: Mutex::new(mmap),
        });
        Self::register(id, &space);
        space
    }

    pub fn lookup(id: u64) -> Option<Arc<AddressSpace>> {
        SPACES.lock().get(&id).and_then(|weak| weak.upgrade())
    }

    pub fn fork_from(parent: &Arc<AddressSpace>) -> Arc<AddressSpace> {
        let skip = parent.mmap.lock().borrowed_pages();
        let vm = crate::elf::clone_vm_space(&parent.vm.lock(), &skip);
        let mmap = parent.mmap.lock().clone_for_fork();
        Self::new(vm, mmap)
    }

    pub fn reset(&self, new_vm: VmSpace<VmmPageAllocator>) -> AlienResult<()> {
        self.teardown_mappings()?;
        *self.mmap.lock() = MMapInfo::new();
        *self.vm.lock() = new_vm;
        Ok(())
    }

    pub fn teardown_mappings(&self) -> AlienResult<()> {
        let (slots, regions) = {
            let mut mmap = self.mmap.lock();
            (
                core::mem::take(&mut mmap.slots),
                core::mem::take(&mut mmap.regions),
            )
        };
        let mut tickets = Vec::new();
        let mut unmap_pages = Vec::new();
        for (va, slot) in slots {
            match slot {
                PageSlot::Resident { ticket, .. } | PageSlot::Clearing { ticket, .. } => {
                    tickets.push(ticket);
                    unmap_pages.push(va);
                }
                PageSlot::Pending { .. } | PageSlot::Private { .. } => {}
            }
        }
        if !unmap_pages.is_empty() {
            let mut vm = self.vm.lock();
            for page in unmap_pages {
                let _ = vm.unmap(page);
            }
        }
        if !tickets.is_empty() {
            let _ = basic::fence_all_harts();
        }
        for ticket in tickets {
            let _ = crate::vfs_shim::map_release(ticket);
        }
        drop(regions);
        Ok(())
    }

    pub fn stage_revoke_ticket(&self, ticket: MapTicket) -> (u8, bool) {
        let va = ticket.vaddr as usize;
        let mut unmap = false;
        let mut restore_slot: Option<PageSlot> = None;
        {
            let mut mmap = self.mmap.lock();
            let Some(slot) = mmap.slots.get(&va).cloned() else {
                return (REVOKE_MISSING, false);
            };
            match slot {
                PageSlot::Pending { req, .. }
                    if req.space_id == ticket.space_id
                        && req.vaddr == ticket.vaddr
                        && req.attempt == ticket.attempt =>
                {
                    mmap.slots.remove(&va);
                    return (REVOKE_OK, false);
                }
                PageSlot::Resident {
                    ticket: t,
                    region_version,
                } if t == ticket => {
                    restore_slot = Some(PageSlot::Resident {
                        ticket,
                        region_version,
                    });
                    mmap.slots.insert(
                        va,
                        PageSlot::Clearing {
                            ticket,
                            region_version,
                        },
                    );
                    unmap = true;
                }
                PageSlot::Clearing { ticket: t, .. } if t == ticket => {}
                _ => return (REVOKE_MISSING, false),
            }
        }
        if unmap {
            let unmap_result = {
                let mut vm = self.vm.lock();
                vm.unmap(va)
            };
            if unmap_result.is_err() {
                if let Some(slot) = restore_slot {
                    let mut mmap = self.mmap.lock();
                    if matches!(
                        mmap.slots.get(&va),
                        Some(PageSlot::Clearing { ticket: t, .. }) if *t == ticket
                    ) {
                        mmap.slots.insert(va, slot);
                    }
                }
                return (REVOKE_PENDING_FENCE, false);
            }
        }
        (REVOKE_OK, true)
    }

    pub fn revoke_failure_status(&self, ticket: MapTicket) -> u8 {
        let va = ticket.vaddr as usize;
        let mmap = self.mmap.lock();
        if matches!(mmap.slots.get(&va), Some(PageSlot::Clearing { ticket: t, .. }) if *t == ticket)
        {
            REVOKE_PENDING_FENCE
        } else {
            REVOKE_OK
        }
    }

    pub fn finish_revoke_ticket(&self, ticket: MapTicket) {
        let va = ticket.vaddr as usize;
        let mut mmap = self.mmap.lock();
        if matches!(mmap.slots.get(&va), Some(PageSlot::Clearing { ticket: t, .. }) if *t == ticket)
        {
            mmap.slots.remove(&va);
        }
    }
}

impl Drop for AddressSpace {
    fn drop(&mut self) {
        SPACES.lock().remove(&self.id);
        let _ = self.teardown_mappings();
    }
}

impl MMapInfo {
    pub fn new() -> Self {
        Self {
            map_start: PROCESS_HEAP_MAX,
            regions: Vec::new(),
            slots: BTreeMap::new(),
            next_attempt: 1,
            next_version: 1,
        }
    }

    pub fn clone_for_fork(&self) -> Self {
        Self {
            map_start: self.map_start,
            regions: self.regions.clone(),
            slots: BTreeMap::new(),
            next_attempt: self.next_attempt,
            next_version: self.next_version,
        }
    }

    pub fn allocated_range(&self) -> Range<usize> {
        self.map_start..self.map_start
    }

    pub fn alloc(&mut self, len: usize) -> Range<usize> {
        let addr = self.map_start;
        self.map_start = self.map_start.checked_add(len).unwrap_or(usize::MAX);
        self.map_start = (self.map_start + FRAME_SIZE - 1) & !(FRAME_SIZE - 1);
        addr..self.map_start
    }

    pub fn add_region(&mut self, mut region: MMapRegion) {
        region.version = self.next_version;
        self.next_version = self.next_version.saturating_add(1);
        self.regions.push(region);
    }

    pub fn get_region(&self, addr: usize) -> Option<&MMapRegion> {
        self.regions
            .iter()
            .find(|&region| region.start <= addr && addr < region.start + region.len)
    }

    pub fn get_region_mut(&mut self, addr: usize) -> Option<&mut MMapRegion> {
        self.regions
            .iter_mut()
            .find(|region| region.start <= addr && addr < region.start + region.len)
    }

    pub fn remove_region(&mut self, addr: usize) {
        if let Some(index) = self
            .regions
            .iter()
            .position(|region| region.start <= addr && addr < region.start + region.len)
        {
            self.regions.remove(index);
        }
    }

    pub fn overlapping_regions(&self, range: Range<usize>) -> Vec<MMapRegion> {
        self.regions
            .iter()
            .filter(|region| region.start < range.end && range.start < region.start + region.len)
            .cloned()
            .collect()
    }

    pub fn next_attempt(&mut self) -> AlienResult<u64> {
        let attempt = self.next_attempt;
        self.next_attempt = attempt.checked_add(1).ok_or(AlienError::ENOMEM)?;
        Ok(attempt)
    }

    pub fn slots(&self) -> &BTreeMap<usize, PageSlot> {
        &self.slots
    }

    pub fn slot(&self, va: usize) -> Option<&PageSlot> {
        self.slots.get(&va)
    }

    pub fn get_slot_mut(&mut self, va: usize) -> Option<&mut PageSlot> {
        self.slots.get_mut(&va)
    }

    pub fn insert_slot(&mut self, va: usize, slot: PageSlot) {
        self.slots.insert(va, slot);
    }

    pub fn remove_slot(&mut self, va: usize) -> Option<PageSlot> {
        self.slots.remove(&va)
    }

    pub fn borrowed_pages(&self) -> BTreeSet<usize> {
        self.slots
            .iter()
            .filter_map(|(va, slot)| match slot {
                PageSlot::Resident { .. } => Some(*va),
                _ => None,
            })
            .collect()
    }
}

impl MMapRegion {
    pub fn new(
        start: usize,
        len: usize,
        map_len: usize,
        prot: ProtFlags,
        flags: MMapFlags,
        fd: Option<Arc<ShimFile>>,
        offset: usize,
    ) -> Self {
        Self {
            start,
            len,
            map_len,
            prot,
            flags,
            fd,
            offset,
            version: 0,
        }
    }
    pub fn split(&self, addr: usize) -> (Self, Self) {
        let mut region1 = self.clone();
        let mut region2 = self.clone();
        region1.len = addr.saturating_sub(self.start);
        region1.map_len = align_up_4k(region1.len);
        region2.start = addr;
        region2.len = self.start + self.len - addr;
        region2.map_len = align_up_4k(region2.len);
        region2.offset += region1.len;
        (region1, region2)
    }

    pub fn set_prot(&mut self, prot: ProtFlags) {
        self.prot = prot;
    }

    pub fn set_flags(&mut self, flags: MMapFlags) {
        self.flags = flags;
    }
}

pub const RLIMIT_COUNT: usize = 16;

#[derive(Debug)]
pub struct ResourceLimits {
    rlimits: [RLimit64; RLIMIT_COUNT],
}

impl ResourceLimits {
    pub fn get_rlimit(&self, resource: PrLimitResType) -> &RLimit64 {
        &self.rlimits[resource as usize]
    }

    pub fn get_rlimit_mut(&mut self, resource: PrLimitResType) -> &mut RLimit64 {
        &mut self.rlimits[resource as usize]
    }
}

impl Default for ResourceLimits {
    fn default() -> Self {
        let stack_size = RLimit64::new(USER_STACK_SIZE as u64, u64::MAX);
        // let heap_size = RLimit64::new(USER_HEAP_SIZE_LIMIT as u64);
        let open_files = RLimit64::new(4096, u64::MAX);
        let limit_as = RLimit64::new(u64::MAX, u64::MAX);

        let mut rlimits = Self {
            rlimits: [RLimit64::default(); RLIMIT_COUNT],
        };
        *rlimits.get_rlimit_mut(PrLimitResType::RlimitAs) = limit_as;
        *rlimits.get_rlimit_mut(PrLimitResType::RlimitStack) = stack_size;
        // *rlimits.get_rlimit_mut(PrLimitResType::RLIMIT_DATA) = heap_size;
        *rlimits.get_rlimit_mut(PrLimitResType::RlimitNofile) = open_files;
        rlimits
    }
}
