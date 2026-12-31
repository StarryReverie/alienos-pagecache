use alloc::{string::ToString, sync::Arc};
use core::{any::Any, sync::atomic::AtomicBool};

use config::FRAME_BITS;
use corelib::{
    domain_info::{DomainDataInfo, DomainFileInfo},
    CacheFrameAllocOutcome, CoreFunction, FrameAllocatorStats,
};
use domain_manager::resource::DOMAIN_RESOURCE;
use interface::*;
use platform::iprint;
use task_meta::{OperationResult, TaskOperation};

use crate::{
    domain_helper::{DOMAIN_CREATE, DOMAIN_INFO},
    domain_proxy::*,
    error::{AlienError, AlienResult},
};

pub static DOMAIN_SYS: &'static dyn CoreFunction = &DomainSyscall;

pub struct DomainSyscall;

impl CoreFunction for DomainSyscall {
    fn sys_alloc_pages(&self, domain_id: u64, n: usize) -> *mut u8 {
        let n = n.next_power_of_two();
        let page = mem::alloc_frames(n);
        // info!(
        //     "[Domain: {}] alloc pages: {}, range:[{:#x}-{:#x}]",
        //     domain_id,
        //     n,
        //     page as usize,
        //     page as usize + n * FRAME_SIZE
        // );
        DOMAIN_RESOURCE
            .lock()
            .insert_page_map(domain_id, (page as usize >> FRAME_BITS, n));
        page
    }

    fn sys_free_pages(&self, domain_id: u64, p: *mut u8, n: usize) {
        let n = n.next_power_of_two();
        debug!("[Domain: {}] free pages: {}, ptr: {:p}", domain_id, n, p);
        DOMAIN_RESOURCE
            .lock()
            .free_page_map(domain_id, p as usize >> FRAME_BITS);
        mem::free_frames(p, n);
    }

    fn sys_try_alloc_frame(&self, domain_id: u64, n: usize) -> Option<corelib::RawFrame> {
        let n = n.next_power_of_two();
        let page = mem::try_alloc_frames(n)?;
        let paddr = page as usize;
        let kaddr = mem::phys_to_kern_virt(paddr);
        DOMAIN_RESOURCE
            .lock()
            .insert_page_map(domain_id, (paddr >> FRAME_BITS, n));
        Some(corelib::RawFrame { paddr, kaddr })
    }

    fn sys_try_alloc_cache_frame(
        &self,
        domain_id: u64,
        n: usize,
    ) -> CacheFrameAllocOutcome {
        let n = n.next_power_of_two();
        match mem::try_alloc_cache_frames(n) {
            mem::FrameAllocOutcome::Frame(page) => {
                let paddr = page as usize;
                let kaddr = mem::phys_to_kern_virt(paddr);
                DOMAIN_RESOURCE
                    .lock()
                    .insert_page_map(domain_id, (paddr >> FRAME_BITS, n));
                CacheFrameAllocOutcome::Frame(corelib::RawFrame { paddr, kaddr })
            }
            mem::FrameAllocOutcome::ReserveDenied => CacheFrameAllocOutcome::ReserveDenied,
            mem::FrameAllocOutcome::Exhausted => CacheFrameAllocOutcome::Exhausted,
        }
    }

    fn sys_free_frame(&self, domain_id: u64, frame: corelib::RawFrame, n: usize) {
        let n = n.next_power_of_two();
        DOMAIN_RESOURCE
            .lock()
            .free_page_map(domain_id, frame.paddr >> FRAME_BITS);
        mem::free_frames(frame.paddr as *mut u8, n);
    }

    fn sys_frame_allocator_stats(&self) -> FrameAllocatorStats {
        let stats = mem::frame_allocator_stats();
        FrameAllocatorStats {
            managed: stats.managed,
            free: stats.free,
            low: stats.low,
            high: stats.high,
            pressure_sequence: stats.pressure_sequence,
            pressure_latched: stats.pressure_latched,
            last_request: stats.last_request,
            last_free_before: stats.last_free_before,
            last_free_after: stats.last_free_after,
        }
    }

    fn sys_set_frame_watermarks(&self, low: usize, high: usize) -> bool {
        mem::set_frame_watermarks_for_test(low, high)
    }

    fn sys_pressure_register_worker(&self) -> corelib::AlienResult<()> {
        crate::memory_pressure::register_worker()
    }

    fn sys_pressure_wake_sequence(&self) -> u64 {
        mem::pressure_wake_sequence()
    }

    fn sys_pressure_latched(&self) -> bool {
        mem::pressure_latched()
    }

    fn sys_pressure_wait_external(&self) -> corelib::AlienResult<bool> {
        crate::memory_pressure::wait_external()
    }

    fn sys_pressure_clear_external_waiter(&self) -> corelib::AlienResult<()> {
        crate::memory_pressure::clear_external_waiter()
    }

    fn sys_pressure_wake_external_waiters(&self) {
        crate::memory_pressure::wake_external_waiters();
    }

    fn sys_pressure_no_progress(&self) {
        mem::clear_pressure_latch();
        crate::memory_pressure::wake_external_waiters();
    }

    fn sys_notify_reclaim_eligible(&self) {
        mem::notify_reclaim_eligible();
    }

    fn sys_write_console(&self, s: &str) {
        iprint!("{}", s);
    }

    fn sys_backtrace(&self, domain_id: u64) {
        let mut info = DOMAIN_INFO.lock();
        info.domain_list
            .get_mut(&domain_id)
            .map(|d| d.panic_count += 1);
        unwind();
    }
    fn sys_trampoline_addr(&self) -> usize {
        strampoline as usize
    }

    fn sys_kernel_satp(&self) -> usize {
        mem::kernel_satp()
    }

    fn sys_trap_from_user(&self) -> usize {
        crate::trap::user_trap_vector as usize
    }

    fn sys_trap_to_user(&self) -> usize {
        crate::trap::trap_return as usize
    }

    fn blk_crash_trick(&self) -> bool {
        BLK_CRASH.load(core::sync::atomic::Ordering::Relaxed)
    }

    fn sys_get_domain(&self, name: &str) -> Option<DomainType> {
        super::query_domain(name)
    }

    fn sys_create_domain(
        &self,
        domain_file_name: &str,
        identifier: &mut [u8],
    ) -> AlienResult<DomainType> {
        DOMAIN_CREATE
            .get()
            .unwrap()
            .create_domain(domain_file_name, identifier)
    }

    fn sys_register_domain(&self, ident: &str, ty: DomainTypeRaw, data: &[u8]) -> AlienResult<()> {
        crate::domain_loader::creator::register_domain_elf(ident, data.to_vec(), ty);
        Ok(())
    }

    fn sys_update_domain(
        &self,
        old_domain_name: &str,
        new_domain_name: &str,
        ty: DomainTypeRaw,
    ) -> AlienResult<()> {
        let old_domain = super::query_domain(old_domain_name);
        let old_domain_id = old_domain.as_ref().map(|d| d.domain_id());
        let (domain_info, new_domain_id) = match old_domain {
            Some(DomainType::GpuDomain(gpu)) => {
                let old_domain_id = gpu.domain_id();
                let (id, new_domain, loader) = crate::domain_loader::creator::create_domain(
                    ty,
                    new_domain_name,
                    None,
                    Some(old_domain_id),
                )
                .ok_or(AlienError::EINVAL)?;
                let gpu_proxy = gpu.downcast_arc::<GpuDomainProxy>().unwrap();
                let domain_info = DomainFileInfo::from(loader.domain_file_info());
                gpu_proxy.replace(new_domain, loader)?;
                println!(
                    "Try to replace domain: {} with domain: {} ok",
                    old_domain_name, new_domain_name
                );
                Ok((domain_info, id))
            }
            Some(DomainType::ShadowBlockDomain(shadow_blk)) => {
                let old_domain_id = shadow_blk.domain_id();
                let (id, new_domain, loader) = crate::domain_loader::creator::create_domain(
                    ty,
                    new_domain_name,
                    None,
                    Some(old_domain_id),
                )
                .ok_or(AlienError::EINVAL)?;
                let shadow_blk_proxy = shadow_blk.downcast_arc::<ShadowBlockDomainProxy>().unwrap();
                let domain_info = DomainFileInfo::from(loader.domain_file_info());
                shadow_blk_proxy.replace(new_domain, loader)?;
                println!(
                    "Try to replace domain: {} with domain: {} ok",
                    old_domain_name, new_domain_name
                );
                Ok((domain_info, id))
            }
            Some(DomainType::SchedulerDomain(scheduler)) => {
                let old_domain_id = scheduler.domain_id();
                let (id, new_domain, loader) = crate::domain_loader::creator::create_domain(
                    ty,
                    new_domain_name,
                    None,
                    Some(old_domain_id),
                )
                .ok_or(AlienError::EINVAL)?;
                let scheduler_proxy = scheduler.downcast_arc::<SchedulerDomainProxy>().unwrap();
                let domain_info = DomainFileInfo::from(loader.domain_file_info());
                scheduler_proxy.replace(new_domain, loader)?;
                println!(
                    "Try to replace {:?} [{}] with [{}] ok",
                    ty, old_domain_name, new_domain_name
                );
                Ok((domain_info, id))
            }
            Some(DomainType::LogDomain(logger)) => {
                let old_domain_id = logger.domain_id();
                let (id, new_domain, loader) = crate::domain_loader::creator::create_domain(
                    ty,
                    new_domain_name,
                    None,
                    Some(old_domain_id),
                )
                .ok_or(AlienError::EINVAL)?;
                let logger_proxy = logger.downcast_arc::<LogDomainProxy>().unwrap();
                let domain_info = DomainFileInfo::from(loader.domain_file_info());
                logger_proxy.replace(new_domain, loader)?;
                println!(
                    "Try to replace logger domain {} with {} ok",
                    old_domain_name, new_domain_name
                );
                Ok((domain_info, id))
            }

            Some(DomainType::InputDomain(input)) => {
                let old_domain_id = input.domain_id();
                let (id, new_domain, loader) = crate::domain_loader::creator::create_domain(
                    ty,
                    new_domain_name,
                    None,
                    Some(old_domain_id),
                )
                .ok_or(AlienError::EINVAL)?;
                let input_proxy = input.downcast_arc::<InputDomainProxy>().unwrap();
                let domain_info = DomainFileInfo::from(loader.domain_file_info());
                input_proxy.replace(new_domain, loader)?;
                println!(
                    "Try to replace input domain {} with {} ok",
                    old_domain_name, new_domain_name
                );
                Ok((domain_info, id))
            }

            Some(DomainType::NetDeviceDomain(nic)) => {
                let old_domain_id = nic.domain_id();
                let (id, new_domain, loader) = crate::domain_loader::creator::create_domain(
                    ty,
                    new_domain_name,
                    None,
                    Some(old_domain_id),
                )
                .ok_or(AlienError::EINVAL)?;
                let nic_proxy = nic.downcast_arc::<NetDeviceDomainProxy>().unwrap();
                let domain_info = DomainFileInfo::from(loader.domain_file_info());
                nic_proxy.replace(new_domain, loader)?;
                println!(
                    "Try to replace net device domain {} with {} ok",
                    old_domain_name, new_domain_name
                );
                Ok((domain_info, id))
            }

            Some(DomainType::VfsDomain(vfs)) => {
                static VFS_REPLACE: spin::Lazy<crate::sync::SleepMutex<()>> =
                    spin::Lazy::new(|| crate::sync::SleepMutex::new(()));
                let _guard = VFS_REPLACE.lock();
                vfs.vfs_prepare_replace()?;
                let old_domain_id = vfs.domain_id();
                let (id, new_domain, loader) = match crate::domain_loader::creator::create_domain(
                    ty,
                    new_domain_name,
                    None,
                    Some(old_domain_id),
                ) {
                    Some(created) => created,
                    None => {
                        let _ = vfs.vfs_cancel_replace();
                        return Err(AlienError::EINVAL);
                    }
                };
                let vfs_proxy = vfs.downcast_arc::<VfsDomainProxy>().unwrap();
                let domain_info = DomainFileInfo::from(loader.domain_file_info());
                if let Err(error) = vfs_proxy.replace(new_domain, loader) {
                    let _ = vfs_proxy.vfs_cancel_replace();
                    return Err(error);
                }
                println!(
                    "Try to replace vfs domain {} with {} ok",
                    old_domain_name, new_domain_name
                );
                Ok((domain_info, id))
            }
            None => {
                println!(
                    "<sys_update_domain> old domain {:?} not found",
                    old_domain_name
                );
                Err(AlienError::EINVAL)
            }
            other => {
                // A domain may ask to replace a type the TCB cannot swap.
                // Reject it instead of panicking the trusted core.
                println!(
                    "<sys_update_domain> replace {:?} not supported",
                    other.map(|d| d.to_raw())
                );
                Err(AlienError::EINVAL)
            }
        }?;
        let domain_data = DomainDataInfo {
            name: old_domain_name.to_string(),
            ty,
            panic_count: 0,
            file_info: domain_info,
        };

        let mut info = DOMAIN_INFO.lock();
        info.domain_list.remove(&old_domain_id.unwrap());
        info.domain_list.insert(new_domain_id, domain_data);
        Ok(())
    }
    fn sys_reload_domain(&self, domain_name: &str) -> AlienResult<()> {
        let domain = super::query_domain(domain_name).ok_or(AlienError::EINVAL)?;
        match domain {
            DomainType::BlkDeviceDomain(blk) => {
                let old_domain_id = blk.domain_id();
                let blk_proxy = blk.downcast_arc::<BlkDomainProxy>().unwrap();
                let domain_loader = blk_proxy.domain_loader();
                let (_id, new_domain, loader) =
                    crate::domain_loader::creator::create_domain_with_loader(
                        domain_loader,
                        Some(old_domain_id),
                    )
                    .ok_or(AlienError::EINVAL)?;
                blk_proxy.reload(new_domain, loader)?;
                println!("Try to reload blk device domain ok");
                Ok(())
            }
            // todo!(release old domain's resource)
            ty => {
                println!("<sys_reload_domain> reload {:?} not supported", ty);
                Err(AlienError::EINVAL)
            }
        }
    }
    fn vaddr_to_paddr_in_kernel(&self, vaddr: usize) -> AlienResult<usize> {
        mem::query_kernel_space(vaddr).ok_or(AlienError::EINVAL)
    }
    fn sys_fence_all_harts(&self) -> AlienResult<()> {
        arch::sfence_vma_all();
        let mask = platform::online_mask() & !(1usize << arch::hart_id());
        if mask == 0 {
            return Ok(());
        }
        let ret = platform::remote_sfence_vma(mask, 0, 0, 0);
        if ret.error != 0 {
            Err(AlienError::EIO)
        } else {
            Ok(())
        }
    }

    fn task_op(&self, op: TaskOperation) -> corelib::AlienResult<OperationResult> {
        match op {
            TaskOperation::Create(task_meta) => {
                crate::task::add_one_task(task_meta, false).map(OperationResult::KstackTop)
            }
            TaskOperation::Wait => {
                crate::task::wait_now();
                Ok(OperationResult::Null)
            }
            TaskOperation::Wakeup(tid) => {
                crate::task::wake_up_wait_task(tid);
                Ok(OperationResult::Null)
            }
            TaskOperation::Yield => {
                crate::task::yield_now();
                Ok(OperationResult::Null)
            }
            TaskOperation::Exit => {
                crate::task::exit_now();
                Ok(OperationResult::Null)
            }
            TaskOperation::Remove(tid) => {
                crate::task::remove_task(tid);
                Ok(OperationResult::Null)
            }
            TaskOperation::Current => Ok(OperationResult::Current(crate::task::current_tid())),
            TaskOperation::ExitOver(tid) => {
                Ok(OperationResult::ExitOver(crate::task::is_task_exit(tid)))
            }
            TaskOperation::SetPriority(nice) => {
                crate::task::set_task_priority(nice);
                Ok(OperationResult::Null)
            }
            TaskOperation::GetPriority => {
                let nice = crate::task::get_task_priority();
                Ok(OperationResult::Priority(nice))
            }
            TaskOperation::SetAffinity(mask) => {
                crate::task::set_task_affinity(mask)?;
                Ok(OperationResult::Null)
            }
            TaskOperation::GetAffinity => {
                Ok(OperationResult::Affinity(crate::task::get_task_affinity()?))
            }
            TaskOperation::GetCpu => Ok(OperationResult::Cpu(crate::task::get_task_cpu())),
            TaskOperation::ClearVectorState => {
                crate::task::clear_vector_state()?;
                Ok(OperationResult::Null)
            }
        }
    }
    fn checkout_shared_data(&self) -> AlienResult<()> {
        crate::domain_helper::checkout_shared_data();
        Ok(())
    }

    fn domain_info(&self) -> AlienResult<Arc<dyn Any + Send + Sync>> {
        let info = DOMAIN_INFO.clone();
        Ok(info)
    }
}

extern "C" {
    fn strampoline();
}
static BLK_CRASH: AtomicBool = AtomicBool::new(true);

fn unwind() {
    BLK_CRASH.store(false, core::sync::atomic::Ordering::Relaxed);
}
