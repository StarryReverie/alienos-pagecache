use alloc::{boxed::Box, sync::Arc, vec, vec::Vec};
use core::ops::Range;

use basic::{
    config::FRAME_SIZE,
    constants::{
        io::{MMapFlags, MMapType, ProtFlags, MMAP_TYPE_MASK},
        LinuxErrno,
    },
    vm::frame::FrameTracker,
    AlienError, AlienResult,
};
use interface::{MapAcquireOutcome, MapRequest, MapTicket};
use memory_addr::{align_down_4k, align_up_4k, PhysAddr, VirtAddr};
use page_table::MappingFlags;
use ptable::{PhysPage, VmArea, VmAreaType, VmIo};
use shared_heap::DVec;

use crate::{
    elf::FrameTrackerWrapper,
    processor::current_task,
    resource::{AddressSpace, MMapRegion, PageSlot},
};

#[derive(Debug)]
struct BorrowedPage {
    pa: PhysAddr,
}

impl PhysPage for BorrowedPage {
    fn phys_addr(&self) -> PhysAddr {
        self.pa
    }

    fn as_bytes(&self) -> &[u8] {
        panic!("borrowed cache page has no task-visible backing bytes")
    }

    fn as_mut_bytes(&mut self) -> &mut [u8] {
        panic!("borrowed cache page is read-only")
    }

    fn read_value_atomic(&self, _offset: usize) -> usize {
        panic!("borrowed cache page has no task-visible backing bytes")
    }

    fn write_value_atomic(&mut self, _offset: usize, _value: usize) {
        panic!("borrowed cache page is read-only")
    }
}

fn task_space(task: &Arc<crate::task::Task>) -> &Arc<AddressSpace> {
    &task.address_space
}

pub fn do_mmap_device(phy_addr_range: Range<usize>) -> AlienResult<isize> {
    let prot = ProtFlags::PROT_READ | ProtFlags::PROT_WRITE;
    let task = current_task().unwrap();
    let len = phy_addr_range.len();
    let (start, v_range) = {
        let mut mmap = task_space(&task).mmap.lock();
        let v_range = mmap.alloc(len);
        let region = MMapRegion::new(
            v_range.start,
            len,
            v_range.end - v_range.start,
            prot,
            MMapFlags::MAP_ANONYMOUS,
            None,
            0,
        );
        mmap.add_region(region);
        (v_range.start, v_range)
    };
    let map_flags = from_prot(prot);
    let mut phy_frames = vec![];
    let mut map_start = phy_addr_range.start;
    for _ in 0..len / FRAME_SIZE {
        let frame = FrameTracker::from_phy_range(map_start..map_start + FRAME_SIZE);
        map_start += FRAME_SIZE;
        phy_frames.push(Box::new(FrameTrackerWrapper(frame)) as Box<dyn PhysPage>);
    }
    let area = VmArea::new(v_range, map_flags, phy_frames);
    task.address_space
        .vm
        .lock()
        .map(VmAreaType::VmArea(area)).map_err(|_| AlienError::ENOMEM)?;
    Ok(start as isize)
}

pub fn do_mmap(
    start: usize,
    len: usize,
    prot: u32,
    flags: u32,
    fd: usize,
    offset: usize,
) -> AlienResult<isize> {
    if len == 0 || offset % FRAME_SIZE != 0 {
        return Err(AlienError::EINVAL);
    }
    let prot = ProtFlags::from_bits_truncate(prot as _);
    let ty = MMapType::try_from((flags & MMAP_TYPE_MASK) as u8).map_err(|_| AlienError::EINVAL)?;
    let flags = MMapFlags::from_bits_truncate(flags);
    if start == 0 && flags.contains(MMapFlags::MAP_FIXED) {
        return Err(AlienError::EINVAL);
    }
    let task = current_task().unwrap();
    let len = align_up_4k(len);
    if len == 0 || start.checked_add(len).is_none() {
        return Err(AlienError::EINVAL);
    }
    if task.heap.lock().contains(start) && task.heap.lock().contains(start + len) {
        return Ok(start as _);
    }
    let file = if flags.contains(MMapFlags::MAP_ANONYMOUS) {
        None
    } else {
        let file = task.get_file(fd).ok_or(AlienError::EBADF)?;
        if file.inode_type()? != vfscore::utils::VfsNodeType::File {
            return Err(AlienError::EINVAL);
        }
        if ty != MMapType::Private
            || prot.contains(ProtFlags::PROT_WRITE)
            || prot.contains(ProtFlags::PROT_EXEC)
        {
            return Err(AlienError::EINVAL);
        }
        if offset.checked_add(len).is_none() {
            return Err(AlienError::EINVAL);
        }
        Some(file)
    };
    let is_file = file.is_some();
    let is_fixed = flags.contains(MMapFlags::MAP_FIXED);
    let mut start = align_down_4k(start);
    if is_fixed && start == 0 {
        return Err(AlienError::EINVAL);
    }
    let range = {
        let mut mmap = task_space(&task).mmap.lock();
        if is_fixed {
            let target = start..start + len;
            if !mmap.overlapping_regions(target.clone()).is_empty() {
                return Err(AlienError::EINVAL);
            }
            if task.heap.lock().contains(start) {
                return Err(AlienError::EINVAL);
            }
            target
        } else if prot.contains(ProtFlags::PROT_EXEC) {
            if start == 0 {
                start = 0x1000;
            }
            if start > task.heap.lock().start {
                return Err(AlienError::EINVAL);
            }
            start..start + len
        } else {
            mmap.alloc(len)
        }
    };
    let region_version = {
        let mut mmap = task_space(&task).mmap.lock();
        let region = MMapRegion::new(
            range.start,
            len,
            range.end - range.start,
            prot,
            flags,
            file,
            offset,
        );
        mmap.add_region(region);
        mmap.get_region(range.start).map(|region| region.version)
    };
    if is_file {
        return Ok(range.start as isize);
    }
    let map_flags = from_prot(prot);
    let mut phy_frames = vec![];
    let mut allocation_failed = false;
    for _ in 0..len / FRAME_SIZE {
        let Some(mut frame) = FrameTracker::try_new_wait(1) else {
            allocation_failed = true;
            break;
        };
        frame.clear();
        phy_frames.push(Box::new(FrameTrackerWrapper(frame)) as Box<dyn PhysPage>);
    }
    if allocation_failed {
        let mut mmap = task_space(&task).mmap.lock();
        let same_region = mmap.get_region(range.start).map_or(false, |region| {
            region.start == range.start
                && region.version == region_version.unwrap_or(u64::MAX)
                && region.fd.is_none()
        });
        if same_region {
            mmap.remove_region(range.start);
        }
        drop(mmap);
        return Err(AlienError::ENOMEM);
    }
    let area = VmArea::new(range.clone(), map_flags, phy_frames);
    let mut mmap = task_space(&task).mmap.lock();
    let same_region = mmap.get_region(range.start).map_or(false, |region| {
        region.start == range.start
            && region.version == region_version.unwrap_or(u64::MAX)
            && region.fd.is_none()
    });
    if !same_region {
        drop(mmap);
        return Err(AlienError::EAGAIN);
    }
    let mapped = task
        .address_space
        .vm
        .lock()
        .map(VmAreaType::VmArea(area));
    if mapped.is_err() {
        mmap.remove_region(range.start);
        return Err(AlienError::ENOMEM);
    }
    Ok(range.start as isize)
}

fn fence_and_release(tickets: Vec<MapTicket>, need_fence: bool) -> AlienResult<()> {
    if need_fence {
        basic::fence_all_harts()?;
    }
    for ticket in tickets {
        let _ = crate::vfs_shim::map_release(ticket);
    }
    Ok(())
}

fn unmap_pages(task: &Arc<crate::task::Task>, start: usize, end: usize) -> AlienResult<()> {
    let mut tickets = Vec::new();
    let mut pages = Vec::new();
    let mut need_fence = false;
    {
        let mut mmap = task_space(task).mmap.lock();
        let mut slots = Vec::new();
        for (&va, _) in mmap.slots() {
            if va >= start && va < end {
                slots.push(va);
            }
        }
        for va in slots {
            match mmap.remove_slot(va) {
                Some(PageSlot::Resident { ticket, .. }) => {
                    tickets.push(ticket);
                    pages.push(va);
                    need_fence = true;
                }
                Some(PageSlot::Clearing { ticket, .. }) => {
                    tickets.push(ticket);
                    pages.push(va);
                    need_fence = true;
                }
                Some(PageSlot::Pending { .. }) | Some(PageSlot::Private { .. }) => {
                    pages.push(va);
                }
                None => {}
            }
        }
    }
    if !pages.is_empty() {
        let mut vm = task.address_space.vm.lock();
        for page in pages {
            let _ = vm.unmap(page);
        }
    }
    fence_and_release(tickets, need_fence)
}

pub fn do_munmap(start: usize, len: usize) -> AlienResult<isize> {
    if len == 0 || start % FRAME_SIZE != 0 {
        return Err(AlienError::EINVAL);
    }
    let end = start.checked_add(len).ok_or(AlienError::EINVAL)?;
    let task = current_task().unwrap();
    let mut exact_anon = false;
    {
        let mut mmap = task_space(&task).mmap.lock();
        let overlapping = mmap.overlapping_regions(start..end);
        if overlapping.is_empty() {
            return Err(AlienError::EINVAL);
        }
        for region in &overlapping {
            if region.fd.is_none() && (region.start != start || region.len != len) {
                return Err(AlienError::EINVAL);
            }
        }
        for region in overlapping {
            mmap.remove_region(region.start);
            let region_end = region.start + region.len;
            if region.start < start {
                let mut left = region.clone();
                left.len = start - region.start;
                left.map_len = align_up_4k(left.len);
                mmap.add_region(left);
            }
            if region_end > end {
                let mut right = region.clone();
                right.start = end;
                right.len = region_end - end;
                right.map_len = align_up_4k(right.len);
                right.offset += end - region.start;
                mmap.add_region(right);
            }
            if region.fd.is_none() {
                exact_anon = true;
            }
        }
    }
    if exact_anon {
        let mut vm = task.address_space.vm.lock();
        let _ = vm.unmap(start);
        drop(vm);
    }
    unmap_pages(&task, start, end)?;
    Ok(0)
}

fn revoke_region_pages(task: &Arc<crate::task::Task>, start: usize, end: usize) -> AlienResult<()> {
    unmap_pages(task, start, end)
}

pub fn do_mprotect(addr: usize, len: usize, prot: u32) -> AlienResult<isize> {
    if len == 0 || addr % FRAME_SIZE != 0 {
        return Err(AlienError::EINVAL);
    }
    let prot = ProtFlags::from_bits_truncate(prot as _);
    let end = addr.checked_add(len).ok_or(AlienError::EINVAL)?;
    let start = align_down_4k(addr);
    let end = align_up_4k(end);
    let task = current_task().unwrap();
    let (file_ranges, normal_regions) = {
        let mut mmap = task_space(&task).mmap.lock();
        let overlapping = mmap.overlapping_regions(start..end);
        if overlapping.is_empty() {
            return Err(AlienError::EINVAL);
        }
        let covered = overlapping.iter().map(|r| r.len).sum::<usize>();
        if covered < end - start {
            return Err(AlienError::EINVAL);
        }
        let mut file_ranges = Vec::new();
        let mut normal = Vec::new();
        for region in overlapping {
            let region_end = region.start + region.len;
            let lo = start.max(region.start);
            let hi = end.min(region_end);
            if region.fd.is_some() {
                if prot.contains(ProtFlags::PROT_WRITE) || prot.contains(ProtFlags::PROT_EXEC) {
                    return Err(AlienError::EINVAL);
                }
                file_ranges.push((lo, hi));
            } else {
                normal.push((lo, hi, region.prot));
            }
            mmap.remove_region(region.start);
            if lo > region.start {
                let mut left = region.clone();
                left.len = lo - region.start;
                left.map_len = align_up_4k(left.len);
                left.version = 0;
                mmap.add_region(left);
            }
            if hi < region_end {
                let mut right = region.clone();
                right.start = hi;
                right.len = region_end - hi;
                right.map_len = align_up_4k(right.len);
                right.offset += hi - region.start;
                right.version = 0;
                mmap.add_region(right);
            }
            let mut middle = region.clone();
            middle.start = lo;
            middle.len = hi - lo;
            middle.map_len = align_up_4k(middle.len);
            middle.offset += lo - region.start;
            middle.prot = prot;
            middle.version = 0;
            mmap.add_region(middle);
        }
        (file_ranges, normal)
    };
    for (lo, hi) in file_ranges {
        revoke_region_pages(&task, lo, hi)?;
    }
    for (lo, hi, old_prot) in normal_regions {
        if old_prot != prot {
            let mut vm = task.address_space.vm.lock();
            vm.protect(lo..hi, from_prot(prot))
                .map_err(|_| AlienError::EINVAL)?;
        }
    }
    Ok(0)
}

fn install_borrowed_pte(
    task: &Arc<crate::task::Task>,
    page: usize,
    pa: u64,
    flags: MappingFlags,
) -> AlienResult<()> {
    let area = VmArea::new(
        page..page + FRAME_SIZE,
        flags | MappingFlags::USER,
        vec![Box::new(BorrowedPage {
            pa: PhysAddr::from(pa as usize),
        }) as Box<dyn PhysPage>],
    );
    task.address_space
        .vm
        .lock()
        .map(VmAreaType::VmArea(area)).map_err(|_| AlienError::ENOMEM)
}

pub fn do_load_page_fault(addr: usize, write: bool) -> AlienResult<()> {
    log::debug!("load page fault: addr:{:#x}, write:{}", addr, write);
    let task = current_task().unwrap();
    let page = align_down_4k(addr);
    loop {
        enum Action {
            Wait,
            Retry,
            Anonymous(u32),
            File(Arc<crate::vfs_shim::ShimFile>, u64, u64, u64),
            Error(AlienError),
        }
        let action = {
            let mut mmap = task.address_space.mmap.lock();
            let region = match mmap.get_region(addr).cloned() {
                Some(region) => region,
                None => return Err(AlienError::EFAULT),
            };
            if write && !region.prot.contains(ProtFlags::PROT_WRITE) {
                return Err(AlienError::EACCES);
            }
            if !write && !region.prot.contains(ProtFlags::PROT_READ) {
                return Err(AlienError::EACCES);
            }
            if region.fd.is_none() {
                Action::Anonymous(region.prot.bits())
            } else if let Some(slot) = mmap.slot(page).cloned() {
                match slot {
                    PageSlot::Pending { .. } | PageSlot::Clearing { .. } => Action::Wait,
                    PageSlot::Resident { .. } | PageSlot::Private { .. } => {
                        if task.address_space.vm.lock().query(page).is_ok() {
                            return Ok(());
                        }
                        let _ = mmap.remove_slot(page);
                        Action::Retry
                    }
                }
            } else {
                let file = region.fd.clone().unwrap();
                let file_offset = region.offset as u64 + (page - region.start) as u64;
                let region_end = region.start + region.len;
                let valid_end = region_end.min(page + FRAME_SIZE);
                let request_len = (valid_end - page) as u64;
                let attempt = match mmap.next_attempt() {
                    Ok(attempt) => attempt,
                    Err(error) => return Err(error),
                };
                let req = MapRequest {
                    space_id: task.address_space.id,
                    vaddr: page as u64,
                    attempt,
                };
                mmap.insert_slot(
                    page,
                    PageSlot::Pending {
                        req,
                        region_start: region.start,
                        region_version: region.version,
                        file_offset,
                    },
                );
                Action::File(file, file_offset, region.version as u64, attempt)
            }
        };
        match action {
            Action::Wait => {
                basic::yield_now()?;
            }
            Action::Retry => {}
            Action::Anonymous(prot_bits) => {
                let prot = ProtFlags::from_bits_truncate(prot_bits);
                task.address_space
                    .vm
                    .lock()
                    .protect(page..page + FRAME_SIZE, from_prot(prot))
                    .map_err(|_| AlienError::EINVAL)?;
                return Ok(());
            }
            Action::Error(error) => return Err(error),
            Action::File(file, file_offset, version, attempt) => {
                let req = MapRequest {
                    space_id: task.address_space.id,
                    vaddr: page as u64,
                    attempt,
                };
                let outcome = file.map_acquire(file_offset, req)?;
                match outcome {
                    MapAcquireOutcome::Fallback => {
                        let valid_len = {
                            let mmap = task.address_space.mmap.lock();
                            let region = mmap.get_region(page).ok_or(AlienError::EFAULT)?;
                            let end = (region.start + region.len).min(page + FRAME_SIZE);
                            (end - page) as u64
                        };
                        let buf = DVec::<u8>::new_uninit(valid_len as usize);
                        let (buf, n) = file.read_at(file_offset, buf)?;
                        let n = core::cmp::min(n, valid_len as usize);
                        {
                            let mut mmap = task.address_space.mmap.lock();
                            let Some(PageSlot::Pending { req: pending, .. }) = mmap.slot(page).cloned()
                            else {
                                return Err(AlienError::EAGAIN);
                            };
                            if pending != req {
                                mmap.remove_slot(page);
                                return Err(AlienError::EAGAIN);
                            }
                            let mut exact_region = false;
                            if let Some(region) = mmap.get_region(page) {
                                exact_region = region.fd.is_some();
                            }
                            if !exact_region {
                                mmap.remove_slot(page);
                                return Err(AlienError::EFAULT);
                            }
                            let Some(mut frame) = FrameTracker::try_new(1) else {
                                mmap.remove_slot(page);
                                return Err(AlienError::ENOMEM);
                            };
                            frame.clear();
                            frame.as_mut_slice_with::<u8>(0)[..n]
                                .copy_from_slice(&buf.as_slice()[..n]);
                            let area = VmArea::new(
                                page..page + FRAME_SIZE,
                                from_prot(ProtFlags::PROT_READ) | MappingFlags::USER,
                                vec![Box::new(FrameTrackerWrapper(frame)) as Box<dyn PhysPage>],
                            );
                            task.address_space
                                .vm
                                .lock()
                                .map(VmAreaType::VmArea(area)).map_err(|_| AlienError::ENOMEM)?;
                            mmap.insert_slot(
                                page,
                                PageSlot::Private {
                                    region_version: version,
                                },
                            );
                        }
                        return Ok(());
                    }
                    MapAcquireOutcome::Retry => {
                        {
                            let mut mmap = task.address_space.mmap.lock();
                            if matches!(
                                mmap.slot(page),
                                Some(PageSlot::Pending { req: pending, .. }) if *pending == req
                            ) {
                                mmap.remove_slot(page);
                            }
                        }
                        basic::yield_now()?;
                    }
                    MapAcquireOutcome::Frame(mapped) => {
                        let mut mmap = task.address_space.mmap.lock();
                        let region = match mmap.get_region(page).cloned() {
                            Some(region) => region,
                            None => {
                                drop(mmap);
                                let _ = crate::vfs_shim::map_release(mapped.ticket);
                                return Err(AlienError::EFAULT);
                            }
                        };
                        let slot_match = matches!(
                            mmap.slot(page),
                            Some(PageSlot::Pending { req: pending, region_start, region_version, file_offset: saved_offset })
                                if *pending == req
                                    && *region_start == region.start
                                    && *region_version == version
                                    && *saved_offset == file_offset
                        );
                        if !slot_match || region.version != version || region.fd.is_none() {
                            mmap.remove_slot(page);
                            drop(mmap);
                            let _ = crate::vfs_shim::map_release(mapped.ticket);
                            return Err(AlienError::EAGAIN);
                        }
                        let flags = from_prot(ProtFlags::PROT_READ) | MappingFlags::USER;
                        if let Err(error) =
                            install_borrowed_pte(&task, page, mapped.pa, flags)
                        {
                            mmap.remove_slot(page);
                            drop(mmap);
                            let _ = crate::vfs_shim::map_release(mapped.ticket);
                            return Err(error);
                        }
                        mmap.remove_slot(page);
                        mmap.insert_slot(
                            page,
                            PageSlot::Resident {
                                ticket: mapped.ticket,
                                region_version: version,
                            },
                        );
                        return Ok(());
                    }
                }
            }
        }
    }
}

fn from_prot(prot_flags: ProtFlags) -> MappingFlags {
    let mut perm = MappingFlags::USER;
    if prot_flags.contains(ProtFlags::PROT_READ) {
        perm |= MappingFlags::READ;
    }
    if prot_flags.contains(ProtFlags::PROT_WRITE) {
        perm |= MappingFlags::WRITE;
    }
    if prot_flags.contains(ProtFlags::PROT_EXEC) {
        perm |= MappingFlags::EXECUTE;
    }
    perm
}
