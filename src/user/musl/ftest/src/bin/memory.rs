use std::{
    env,
    fs::{File, OpenOptions},
    io::{self, Read, Write},
    os::unix::fs::OpenOptionsExt,
};

const PAGE_SIZE: usize = 4096;
const ENOMEM: i32 = 12;

extern "C" {
    fn mmap(
        addr: *mut u8,
        length: usize,
        prot: i32,
        flags: i32,
        fd: i32,
        offset: i64,
    ) -> *mut u8;
    fn munmap(addr: *mut u8, length: usize) -> i32;
}

fn open_hook(path: &str) -> io::Result<File> {
    OpenOptions::new()
        .create(true)
        .mode(0o600)
        .write(true)
        .open(path)
}

fn memstats() -> io::Result<File> {
    open_hook("/tests/cache-hook-memstats-p0-0.bin")
}

fn accounting() -> io::Result<()> {
    println!("MEMORY_ACCOUNTING_BEGIN");
    let _before = memstats()?;
    let len = 16 * PAGE_SIZE;
    let addr = unsafe { mmap(core::ptr::null_mut(), len, 3, 0x22, -1, 0) };
    if addr as usize == usize::MAX {
        return Err(io::Error::last_os_error());
    }
    let _mapped = memstats()?;
    if unsafe { munmap(addr, len) } != 0 {
        return Err(io::Error::last_os_error());
    }
    let _freed = memstats()?;
    println!("MEMORY_ACCOUNTING_OK");
    Ok(())
}

fn query_stats() -> io::Result<()> {
    println!("MEMORY_STATS_BEGIN");
    let _stats = memstats()?;
    println!("MEMORY_STATS_OK");
    Ok(())
}

fn set_watermark(low: usize, high: usize) -> io::Result<()> {
    let path = format!("/tests/cache-hook-watermark-p{low}-{high}.bin");
    println!("MEMORY_WATERMARK_BEGIN");
    let _hook = open_hook(&path)?;
    let _stats = memstats()?;
    println!("MEMORY_WATERMARK_OK");
    Ok(())
}

fn reserve_denied(low: usize, high: usize) -> io::Result<()> {
    let path = "/tests/memory-reserve-file-0.bin";
    let mut file = OpenOptions::new()
        .create(true)
        .mode(0o600)
        .write(true)
        .open(path)?;
    let page = vec![b'a'; PAGE_SIZE];
    file.write_all(&page)?;
    drop(file);
    let mut buf = vec![0u8; PAGE_SIZE];

    let hook_path = format!("/tests/cache-hook-watermark-p{low}-{high}.bin");
    println!("MEMORY_RESERVE_BEGIN");
    let _watermark = open_hook(&hook_path)?;
    println!("MEMORY_RESERVE_CHECK_BEGIN");
    let _before = memstats()?;

    let mut reader = File::open(path)?;
    match reader.read(&mut buf) {
        Ok(_) => {
            println!("MEMORY_RESERVE_UNEXPECTED_SUCCESS");
            return Ok(());
        }
        Err(error) if error.raw_os_error() == Some(ENOMEM) => {}
        Err(error) => return Err(error),
    }
    let _after = memstats()?;
    println!("MEMORY_RESERVE_DENIED_OK");
    Ok(())
}

fn main() -> io::Result<()> {
    match env::args().nth(1).as_deref() {
        Some("accounting") => accounting(),
        Some("stats") => query_stats(),
        Some("watermark") => {
            let low = env::args().nth(2).unwrap().parse().unwrap();
            let high = env::args().nth(3).unwrap().parse().unwrap();
            set_watermark(low, high)
        }
        Some("reserve-denied") => {
            let low = env::args().nth(2).unwrap().parse().unwrap();
            let high = env::args().nth(3).unwrap().parse().unwrap();
            reserve_denied(low, high)
        }
        _ => Err(io::Error::new(io::ErrorKind::InvalidInput, "usage: memory")),
    }
}
