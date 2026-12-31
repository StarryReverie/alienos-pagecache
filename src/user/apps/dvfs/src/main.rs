#![no_std]
#![no_main]

extern crate alloc;

use alloc::{string::String, vec::Vec};
use domain_helper::DomainHelperBuilder;
use Mstd::{
    domain::DomainTypeRaw,
    fs::{close, open, OpenFlags},
    ipc::{mmap, munmap, MapFlags, ProtFlags},
    println,
};

fn register_vfs() -> DomainHelperBuilder {
    let builder = DomainHelperBuilder::new()
        .ty(DomainTypeRaw::VfsDomain)
        .domain_file_path("/tests/gvfs2\0")
        .domain_file_name("vfs2")
        .domain_name("vfs");
    builder.clone().register_domain_file().unwrap();
    builder
}

fn replace_mapped_vfs() -> isize {
    let builder = register_vfs();
    let fd = open("/tests/hello.txt\0", OpenFlags::O_RDONLY);
    if fd < 0 {
        println!("SWAP_FAIL open /tests/hello.txt");
        return -1;
    }
    let addr = mmap(
        0,
        4096,
        ProtFlags::PROT_READ,
        MapFlags::MAP_PRIVATE,
        fd as usize,
        0,
    );
    if addr < 0 {
        println!("SWAP_FAIL mmap");
        close(fd as _);
        return -1;
    }
    let first = unsafe { core::ptr::read_volatile(addr as *const u8) };
    if builder.update_domain().is_ok() {
        println!("SWAP_FAIL mapped replacement accepted");
        let _ = munmap(addr as usize, 4096);
        close(fd as _);
        return -1;
    }
    let second = unsafe { core::ptr::read_volatile(addr as *const u8) };
    if first != second {
        println!("SWAP_FAIL old mapping changed after reject");
        let _ = munmap(addr as usize, 4096);
        close(fd as _);
        return -1;
    }
    if munmap(addr as usize, 4096) != 0 {
        println!("SWAP_FAIL munmap");
        close(fd as _);
        return -1;
    }
    close(fd as _);
    println!("SWAP_MAPPED_REJECT_OK");
    0
}

fn open_hook(path: &str) -> isize {
    let fd = open(path, OpenFlags::O_RDWR | OpenFlags::O_CREAT);
    if fd >= 0 {
        close(fd as _);
    }
    fd
}

fn replace_during_reclaim() -> isize {
    const PAGE_SIZE: usize = 4096;
    const PAGES: usize = 96;
    let builder = register_vfs();
    if open_hook("/tests/cache-hook-reclaimpause-p0-0.bin\0") < 0 {
        println!("SWAP_FAIL arm reclaim pause");
        return -1;
    }
    if open_hook("/tests/cache-hook-watermarkrel-p64-32.bin\0") < 0 {
        println!("SWAP_FAIL set relative watermark");
        return -1;
    }
    let len = PAGES * PAGE_SIZE;
    let addr = mmap(
        0,
        len,
        ProtFlags::PROT_READ | ProtFlags::PROT_WRITE,
        MapFlags::MAP_PRIVATE | MapFlags::MAP_ANONYMOUS,
        0,
        0,
    );
    if addr < 0 {
        println!("SWAP_FAIL trigger pressure mmap");
        return -1;
    }
    for page in 0..PAGES {
        unsafe {
            core::ptr::write_volatile((addr as usize + page * PAGE_SIZE) as *mut u8, page as u8);
        }
    }
    if open_hook("/tests/cache-hook-reclaimwait-p0-0.bin\0") < 0 {
        println!("SWAP_FAIL wait for paused reclaim");
        let _ = munmap(addr as usize, len);
        return -1;
    }
    if builder.clone().update_domain().is_ok() {
        println!("SWAP_FAIL replacement accepted during reclaim");
        let _ = open_hook("/tests/cache-hook-reclaimrelease-p0-0.bin\0");
        let _ = munmap(addr as usize, len);
        return -1;
    }
    if open_hook("/tests/cache-hook-reclaimrelease-p0-0.bin\0") < 0 {
        println!("SWAP_FAIL release reclaim pause");
        let _ = munmap(addr as usize, len);
        return -1;
    }
    if open_hook("/tests/cache-hook-reclaimdone-p0-0.bin\0") < 0 {
        println!("SWAP_FAIL wait for reclaim completion");
        let _ = munmap(addr as usize, len);
        return -1;
    }
    if munmap(addr as usize, len) != 0 {
        println!("SWAP_FAIL munmap pressure pages");
        return -1;
    }
    if let Err(error) = builder.update_domain() {
        println!("SWAP_FAIL quiescent replacement: {}", error);
        return -1;
    }
    println!("SWAP_RECLAIM_OK");
    0
}

#[no_mangle]
fn main(argc: usize, argv: Vec<String>) -> isize {
    if argc > 1 && argv[1].as_str() == "map-reject" {
        return replace_mapped_vfs();
    }
    if argc > 1 && argv[1].as_str() == "replace-reclaim" {
        return replace_during_reclaim();
    }
    let builder = register_vfs();
    builder.update_domain().unwrap();
    println!("Test register and update vfs domain success");
    0
}
