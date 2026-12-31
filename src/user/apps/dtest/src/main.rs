#![no_std]
#![no_main]

extern crate alloc;

use alloc::{string::String, vec::Vec};
use domain_helper::DomainHelperBuilder;
use Mstd::{
    domain::{update_domain, DomainTypeRaw},
    fs::{close, open, read, OpenFlags},
    println,
};

fn reject_fs_replace() -> isize {
    // The TCB cannot replace an FsDomain. This must come back as an error;
    // before the hardening it panicked and took the whole system down.
    if update_domain("ramfs-1", "sshadow_blk", DomainTypeRaw::FsDomain) == 0 {
        println!("SWAP_FAIL unsupported replace accepted");
        return -1;
    }
    println!("SWAP_REJECT_OK");
    0
}

fn replace_block_domain() -> isize {
    let builder = DomainHelperBuilder::new()
        .ty(DomainTypeRaw::ShadowBlockDomain)
        .domain_file_path("/tests/gsshadow_blk\0")
        .domain_file_name("sshadow_blk")
        .domain_name("shadow_blk-1");
    if let Err(e) = builder.clone().register_domain_file() {
        println!("SWAP_FAIL register: {}", e);
        return -1;
    }
    if let Err(e) = builder.update_domain() {
        println!("SWAP_FAIL update: {}", e);
        return -1;
    }

    let fd = open("/tests/hello.txt\0", OpenFlags::O_RDONLY);
    if fd < 0 {
        println!("SWAP_FAIL open /tests/hello.txt");
        return -1;
    }
    let mut buf = [0u8; 64];
    let n = read(fd as usize, &mut buf);
    close(fd as _);
    if n <= 0 {
        println!("SWAP_FAIL read /tests/hello.txt");
        return -1;
    }
    let text = core::str::from_utf8(&buf[..n as usize]).unwrap_or("");
    if !text.starts_with("alien isolation block read ok") {
        println!("SWAP_FAIL unexpected content: {}", text);
        return -1;
    }
    println!("SWAP_OK");
    0
}

#[no_mangle]
fn main(_argc: usize, argv: Vec<String>) -> isize {
    match argv.get(1).map(|value| value.as_str()) {
        Some("reject-fs") => reject_fs_replace(),
        Some("replace-block") => replace_block_domain(),
        _ => {
            println!("SWAP_FAIL usage: dtest <reject-fs|replace-block>");
            -1
        }
    }
}
