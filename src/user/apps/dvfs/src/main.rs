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

#[no_mangle]
fn main(argc: usize, argv: Vec<String>) -> isize {
    if argc > 1 && argv[1].as_str() == "map-reject" {
        return replace_mapped_vfs();
    }
    let builder = register_vfs();
    builder.update_domain().unwrap();
    println!("Test register and update vfs domain success");
    0
}
