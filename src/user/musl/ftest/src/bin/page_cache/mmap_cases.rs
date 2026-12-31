use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Seek, SeekFrom, Write},
    os::unix::fs::OpenOptionsExt,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc,
    },
    thread,
    time::Instant,
};
use super::support::*;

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

pub(crate) fn run_mmap_basic() -> io::Result<()> {
    use std::os::fd::AsRawFd;
    let path = unused_test_path("mmap-basic")?;
    let bytes: Vec<u8> = (0..PAGE_SIZE + 17)
        .map(|index| ((index * 5) % 251) as u8)
        .collect();
    let writer = create_with(&path, &bytes)?;
    drop(writer);
    let file = File::open(&path)?;
    let len = 2 * PAGE_SIZE;
    let addr = unsafe { mmap(core::ptr::null_mut(), len, 1, 2, file.as_raw_fd(), 0) };
    assert_ne!(addr as usize, usize::MAX);
    println!("PAGE_CACHE_MMAP_BASIC_BEGIN");
    let mapped = unsafe { core::slice::from_raw_parts(addr, len) };
    assert_eq!(&mapped[..bytes.len()], &bytes[..]);
    assert!(mapped[bytes.len()..].iter().all(|byte| *byte == 0));
    assert_eq!(unsafe { munmap(addr, len) }, 0);
    println!("PAGE_CACHE_MMAP_BASIC_OK");
    Ok(())
}


pub(crate) fn run_mmap_lifecycle() -> io::Result<()> {
    use std::os::fd::AsRawFd;
    let path = unused_test_path("mmap-lifecycle")?;
    let bytes: Vec<u8> = (0..PAGE_SIZE).map(|index| ((index * 7) % 241) as u8).collect();
    let writer = create_with(&path, &bytes)?;
    drop(writer);
    let file = File::open(&path)?;
    let addr = unsafe { mmap(core::ptr::null_mut(), PAGE_SIZE, 1, 2, file.as_raw_fd(), 0) };
    assert_ne!(addr as usize, usize::MAX);
    drop(file);
    println!("PAGE_CACHE_MMAP_LIFECYCLE_BEGIN");
    let mapped = unsafe { core::slice::from_raw_parts(addr, PAGE_SIZE) };
    assert_eq!(mapped, &bytes[..]);
    assert_eq!(unsafe { munmap(addr, PAGE_SIZE) }, 0);

    let file = File::open(&path)?;
    let addr = unsafe { mmap(core::ptr::null_mut(), PAGE_SIZE, 1, 2, file.as_raw_fd(), 0) };
    assert_ne!(addr as usize, usize::MAX);
    let mapped = unsafe { core::slice::from_raw_parts(addr, PAGE_SIZE) };
    assert_eq!(mapped, &bytes[..]);
    assert_eq!(unsafe { munmap(addr, PAGE_SIZE) }, 0);
    println!("PAGE_CACHE_MMAP_LIFECYCLE_OK");
    Ok(())
}


fn map_file(file: &File, offset: i64, len: usize) -> *mut u8 {
    use std::os::fd::AsRawFd;
    let addr = unsafe { mmap(core::ptr::null_mut(), len, 1, 2, file.as_raw_fd(), offset) };
    assert_ne!(addr as usize, usize::MAX);
    addr
}

fn unmap(addr: *mut u8, len: usize) {
    assert_eq!(unsafe { munmap(addr, len) }, 0);
}

fn check_mapping(addr: *mut u8, len: usize, expected: &[u8]) {
    let mapped = unsafe { core::slice::from_raw_parts(addr, len) };
    assert_eq!(mapped, expected);
}

extern "C" {
    fn fork() -> i32;
    fn waitpid(pid: i32, status: *mut i32, options: i32) -> i32;
}

pub(crate) fn run_mmap_sharing() -> io::Result<()> {
    let bytes: Vec<u8> = (0..2 * PAGE_SIZE + 17)
        .map(|index| ((index * 11) % 251) as u8)
        .collect();
    let fault_path = unused_test_path("mmap-share-fault")?;
    let read_path = unused_test_path("mmap-share-read")?;
    drop(create_with(&fault_path, &bytes)?);
    drop(create_with(&read_path, &bytes)?);
    let page1 = &bytes[PAGE_SIZE..2 * PAGE_SIZE];

    println!("PAGE_CACHE_MMAP_SHARING_FAULT_BEGIN");
    let mut fd = File::open(&fault_path)?;
    fd.seek(SeekFrom::Start(PAGE_SIZE as u64))?;
    let fault_addr = map_file(&fd, PAGE_SIZE as i64, PAGE_SIZE);
    check_mapping(fault_addr, PAGE_SIZE, page1);
    assert_eq!(fd.stream_position()?, PAGE_SIZE as u64);
    let mut readback = vec![0; PAGE_SIZE];
    assert_eq!(fd.read(&mut readback)?, PAGE_SIZE);
    assert_eq!(readback, page1);
    assert_eq!(fd.stream_position()?, 2 * PAGE_SIZE as u64);
    let pid = unsafe { fork() };
    assert!(pid >= 0);
    if pid == 0 {
        let child = File::open(&fault_path)?;
        let addr = map_file(&child, PAGE_SIZE as i64, PAGE_SIZE);
        check_mapping(addr, PAGE_SIZE, page1);
        unmap(addr, PAGE_SIZE);
        std::process::exit(0);
    }
    let mut status = 0;
    assert_eq!(unsafe { waitpid(pid, &mut status, 0) }, pid);
    assert_eq!(status, 0);
    unmap(fault_addr, PAGE_SIZE);
    println!("PAGE_CACHE_MMAP_SHARING_FAULT_END");

    println!("PAGE_CACHE_MMAP_SHARING_READ_BEGIN");
    let mut readback = vec![0; PAGE_SIZE];
    let mut fd = File::open(&read_path)?;
    fd.seek(SeekFrom::Start(PAGE_SIZE as u64))?;
    assert_eq!(fd.read(&mut readback)?, PAGE_SIZE);
    assert_eq!(readback, page1);
    let read_file = File::open(&read_path)?;
    let read_addr = map_file(&read_file, PAGE_SIZE as i64, PAGE_SIZE);
    check_mapping(read_addr, PAGE_SIZE, page1);
    let pid = unsafe { fork() };
    assert!(pid >= 0);
    if pid == 0 {
        let child = File::open(&read_path)?;
        let addr = map_file(&child, PAGE_SIZE as i64, PAGE_SIZE);
        check_mapping(addr, PAGE_SIZE, page1);
        unmap(addr, PAGE_SIZE);
        std::process::exit(0);
    }
    let mut status = 0;
    assert_eq!(unsafe { waitpid(pid, &mut status, 0) }, pid);
    assert_eq!(status, 0);
    unmap(read_addr, PAGE_SIZE);
    println!("PAGE_CACHE_MMAP_SHARING_READ_END");
    println!("PAGE_CACHE_MMAP_SHARING_OK");
    Ok(())
}

pub(crate) fn run_mmap_partial() -> io::Result<()> {
    use std::os::fd::AsRawFd;
    let path = unused_test_path("mmap-partial")?;
    let bytes: Vec<u8> = (0..2 * PAGE_SIZE)
        .map(|index| ((index * 13) % 239) as u8)
        .collect();
    drop(create_with(&path, &bytes)?);
    let file = File::open(&path)?;
    let addr = map_file(&file, 0, 2 * PAGE_SIZE);
    println!("PAGE_CACHE_MMAP_PARTIAL_BEGIN");
    check_mapping(addr, 2 * PAGE_SIZE, &bytes);
    let second = unsafe { addr.add(PAGE_SIZE) };
    unmap(second, PAGE_SIZE);
    check_mapping(addr, PAGE_SIZE, &bytes[..PAGE_SIZE]);
    let remap = unsafe { mmap(second, PAGE_SIZE, 1, 0x12, file.as_raw_fd(), PAGE_SIZE as i64) };
    assert_eq!(remap, second);
    check_mapping(second, PAGE_SIZE, &bytes[PAGE_SIZE..]);
    unmap(addr, PAGE_SIZE);
    unmap(second, PAGE_SIZE);
    println!("PAGE_CACHE_MMAP_PARTIAL_OK");
    Ok(())
}

fn fork_child_status<F: FnOnce()>(child: F) -> i32 {
    let pid = unsafe { fork() };
    assert!(pid >= 0);
    if pid == 0 {
        child();
        std::process::exit(0);
    }
    let mut status = 0;
    assert_eq!(unsafe { waitpid(pid, &mut status, 0) }, pid);
    status
}

extern "C" {
    fn mprotect(addr: *mut u8, len: usize, prot: i32) -> i32;
}

pub(crate) fn run_mmap_bounds() -> io::Result<()> {
    let path = unused_test_path("mmap-bounds")?;
    let bytes: Vec<u8> = (0..PAGE_SIZE + 17)
        .map(|index| ((index * 17) % 251) as u8)
        .collect();
    drop(create_with(&path, &bytes)?);
    let file = File::open(&path)?;
    let addr = map_file(&file, 0, 3 * PAGE_SIZE);
    println!("PAGE_CACHE_MMAP_BOUNDS_BEGIN");
    let mapped = unsafe { core::slice::from_raw_parts(addr, 2 * PAGE_SIZE) };
    assert_eq!(&mapped[..bytes.len()], &bytes[..]);
    assert!(mapped[bytes.len()..].iter().all(|byte| *byte == 0));

    let eof_page = unsafe { addr.add(2 * PAGE_SIZE) };
    let status = fork_child_status(|| {
        unsafe {
            let _ = core::ptr::read_volatile(eof_page);
        }
    });
    assert_ne!(status, 0);
    let mapped = unsafe { core::slice::from_raw_parts(addr, 2 * PAGE_SIZE) };
    assert_eq!(&mapped[..bytes.len()], &bytes[..]);
    unmap(addr, 3 * PAGE_SIZE);
    println!("PAGE_CACHE_MMAP_BOUNDS_OK");
    Ok(())
}

pub(crate) fn run_mmap_protect() -> io::Result<()> {
    let path = unused_test_path("mmap-protect")?;
    let bytes: Vec<u8> = (0..2 * PAGE_SIZE)
        .map(|index| ((index * 19) % 247) as u8)
        .collect();
    drop(create_with(&path, &bytes)?);
    let file = File::open(&path)?;
    let addr = map_file(&file, 0, 2 * PAGE_SIZE);
    println!("PAGE_CACHE_MMAP_PROTECT_BEGIN");
    check_mapping(addr, 2 * PAGE_SIZE, &bytes);

    let second = unsafe { addr.add(PAGE_SIZE) };
    assert_eq!(unsafe { mprotect(second, PAGE_SIZE, 0) }, 0);
    let status = fork_child_status(|| {
        unsafe {
            let _ = core::ptr::read_volatile(second);
        }
    });
    assert_ne!(status, 0);
    assert_eq!(unsafe { mprotect(second, PAGE_SIZE, 1) }, 0);
    check_mapping(second, PAGE_SIZE, &bytes[PAGE_SIZE..]);

    let status = fork_child_status(|| {
        unsafe {
            core::ptr::write_volatile(addr, b'X');
        }
    });
    assert_ne!(status, 0);
    check_mapping(addr, 2 * PAGE_SIZE, &bytes);
    let mut file_check = vec![0; 2 * PAGE_SIZE];
    let mut reader = File::open(&path)?;
    assert_eq!(reader.read(&mut file_check)?, 2 * PAGE_SIZE);
    assert_eq!(file_check, bytes);

    assert_eq!(unsafe { mprotect(addr, PAGE_SIZE, 3) }, -1);
    let replacement = unsafe {
        use std::os::fd::AsRawFd;
        mmap(addr, PAGE_SIZE, 1, 0x12, file.as_raw_fd(), 0)
    };
    assert_eq!(replacement as usize, usize::MAX);
    check_mapping(addr, 2 * PAGE_SIZE, &bytes);
    unmap(addr, 2 * PAGE_SIZE);
    println!("PAGE_CACHE_MMAP_PROTECT_OK");
    Ok(())
}

pub(crate) fn run_mmap_mutation() -> io::Result<()> {
    let path = unused_test_path("mmap-mutation")?;
    let bytes: Vec<u8> = (0..3 * PAGE_SIZE)
        .map(|index| ((index * 23) % 241) as u8)
        .collect();
    let mut writer = create_with(&path, &bytes)?;
    let file = File::open(&path)?;
    let addr = map_file(&file, 0, 3 * PAGE_SIZE);
    println!("PAGE_CACHE_MMAP_MUTATION_BEGIN");
    check_mapping(addr, 3 * PAGE_SIZE, &bytes);

    writer.seek(SeekFrom::Start(PAGE_SIZE as u64))?;
    writer.write_all(b"fresh")?;
    let mut expected = bytes.clone();
    expected[PAGE_SIZE..PAGE_SIZE + 5].copy_from_slice(b"fresh");
    check_mapping(addr, 3 * PAGE_SIZE, &expected);

    writer.set_len((PAGE_SIZE + 100) as u64)?;
    let mapped = unsafe { core::slice::from_raw_parts(addr, 3 * PAGE_SIZE) };
    assert_eq!(&mapped[..PAGE_SIZE + 100], &expected[..PAGE_SIZE + 100]);
    assert!(mapped[PAGE_SIZE + 100..2 * PAGE_SIZE].iter().all(|byte| *byte == 0));
    let past_eof = unsafe { addr.add(2 * PAGE_SIZE) };
    let status = fork_child_status(|| {
        unsafe {
            let _ = core::ptr::read_volatile(past_eof);
        }
    });
    assert_ne!(status, 0);
    unmap(addr, 3 * PAGE_SIZE);
    println!("PAGE_CACHE_MMAP_MUTATION_END");

    let race_path = hook_test_path("mutate", 1)?;
    let original: Vec<u8> = (0..2 * PAGE_SIZE).map(|index| (index % 227) as u8).collect();
    let mut writer = create_with(&race_path, &original)?;
    let file = File::open(&race_path)?;
    let addr = map_file(&file, 0, 2 * PAGE_SIZE);
    println!("PAGE_CACHE_MMAP_MUTATION_RACE_BEGIN");
    let addr_num = addr as usize;
    let handle = thread::spawn(move || {
        let page = addr_num + PAGE_SIZE;
        let second = unsafe { core::slice::from_raw_parts(page as *const u8, PAGE_SIZE) };
        second.to_vec()
    });
    let start = Instant::now();
    let mut yields = 0;
    while start.elapsed().as_millis() < 20 && yields < 200_000 {
        thread::yield_now();
        yields += 1;
    }
    writer.seek(SeekFrom::Start(PAGE_SIZE as u64))?;
    writer.write_all(b"fresh")?;
    let got = handle.join().unwrap();
    let mut expected = original[PAGE_SIZE..].to_vec();
    expected[..5].copy_from_slice(b"fresh");
    assert_eq!(got, expected);
    unmap(addr, 2 * PAGE_SIZE);
    println!("PAGE_CACHE_MMAP_MUTATION_RACE_END");

    let alias_path = unused_test_path("mmap-mutation-aliases")?;
    let alias_bytes: Vec<u8> = (0..2 * PAGE_SIZE)
        .map(|index| ((index * 41) % 251) as u8)
        .collect();
    let mut alias_writer = create_with(&alias_path, &alias_bytes)?;
    let alias_file = File::open(&alias_path)?;
    let mut aliases = Vec::new();
    for _ in 0..40 {
        aliases.push((map_file(&alias_file, 0, PAGE_SIZE), 0usize));
    }
    for _ in 0..20 {
        aliases.push((
            map_file(&alias_file, PAGE_SIZE as i64, PAGE_SIZE),
            PAGE_SIZE,
        ));
    }
    for &(mapped, offset) in &aliases {
        check_mapping(mapped, PAGE_SIZE, &alias_bytes[offset..offset + PAGE_SIZE]);
    }
    alias_writer.seek(SeekFrom::Start(0))?;
    alias_writer.write_all(b"fresh")?;
    alias_writer.seek(SeekFrom::Start(PAGE_SIZE as u64))?;
    alias_writer.write_all(b"next!")?;
    let mut updated = alias_bytes.clone();
    updated[..5].copy_from_slice(b"fresh");
    updated[PAGE_SIZE..PAGE_SIZE + 5].copy_from_slice(b"next!");
    for &(mapped, offset) in &aliases {
        check_mapping(mapped, PAGE_SIZE, &updated[offset..offset + PAGE_SIZE]);
    }
    for &(mapped, _) in &aliases {
        unmap(mapped, PAGE_SIZE);
    }
    println!("PAGE_CACHE_MMAP_MUTATION_ALIASES_END");
    println!("PAGE_CACHE_MMAP_MUTATION_OK");
    Ok(())
}

pub(crate) fn run_mmap_waiter() -> io::Result<()> {
    let pinned_path = hook_test_path("hit", 0)?;
    let pinned_bytes: Vec<u8> = (0..PAGE_SIZE).map(|index| (index % 229) as u8).collect();
    let mut writer = create_with(&pinned_path, &pinned_bytes)?;
    let mut reader = File::open(&pinned_path)?;
    let mut warm = vec![0; PAGE_SIZE];
    assert_eq!(reader.read(&mut warm)?, PAGE_SIZE);
    reader.seek(SeekFrom::Start(0))?;

    println!("PAGE_CACHE_MMAP_WAITER_BEGIN");
    let reader_handle = thread::spawn(move || {
        let mut buf = vec![0; PAGE_SIZE];
        assert_eq!(reader.read(&mut buf).unwrap(), PAGE_SIZE);
        buf
    });
    let start = Instant::now();
    let mut yields = 0;
    while start.elapsed().as_millis() < 20 && yields < 200_000 {
        thread::yield_now();
        yields += 1;
    }

    let _cap = create_with("/tests/cache-hook-cap1-p0-0.bin", &[b'c'; PAGE_SIZE])?;

    let map_path = unused_test_path("mmap-waiter-data")?;
    let map_bytes: Vec<u8> = (0..PAGE_SIZE).map(|index| (index % 223) as u8).collect();
    drop(create_with(&map_path, &map_bytes)?);
    let map_handle = thread::spawn(move || {
        let file = File::open(&map_path).unwrap();
        let addr = map_file(&file, 0, PAGE_SIZE);
        check_mapping(addr, PAGE_SIZE, &map_bytes);
        unmap(addr, PAGE_SIZE);
    });
    let start = Instant::now();
    let mut yields = 0;
    while start.elapsed().as_millis() < 20 && yields < 200_000 {
        thread::yield_now();
        yields += 1;
    }
    writer.seek(SeekFrom::Start(0))?;
    writer.write_all(b"fresh")?;
    map_handle.join().unwrap();
    let old = reader_handle.join().unwrap();
    assert_eq!(old, pinned_bytes);
    println!("PAGE_CACHE_MMAP_WAITER_OK");
    Ok(())
}

pub(crate) fn run_mmap_smp_alias() -> io::Result<()> {
    extern "C" {
        fn pipe(fds: *mut i32) -> i32;
        fn read(fd: i32, buf: *mut u8, count: usize) -> isize;
        fn write(fd: i32, buf: *const u8, count: usize) -> isize;
        fn close(fd: i32) -> i32;
    }
    let pages = 2 * 256 + 8;
    let len = pages * PAGE_SIZE;
    let path = unused_test_path("mmap-smp-alias")?;
    let bytes: Vec<u8> = (0..len)
        .map(|index| ((index * 31) % 251) as u8)
        .collect();
    drop(create_with(&path, &bytes)?);
    let page = 5;
    let page_offset = page * PAGE_SIZE;
    let expected = bytes[page_offset..page_offset + PAGE_SIZE].to_vec();

    let mut ready = [0i32; 2];
    let mut done = [0i32; 2];
    assert_eq!(unsafe { pipe(ready.as_mut_ptr()) }, 0);
    assert_eq!(unsafe { pipe(done.as_mut_ptr()) }, 0);
    let file = File::open(&path)?;
    let addr = map_file(&file, 0, len);
    println!("PAGE_CACHE_MMAP_SMP_ALIAS_BEGIN");
    let pid = unsafe { fork() };
    assert!(pid >= 0);
    if pid == 0 {
        unsafe {
            close(ready[0]);
            close(done[1]);
        }
        let child_file = File::open(&path)?;
        let child_addr = map_file(&child_file, page_offset as i64, PAGE_SIZE);
        check_mapping(child_addr, PAGE_SIZE, &expected);
        let ready_byte = b'R';
        assert_eq!(
            unsafe { write(ready[1], &ready_byte, 1) },
            1
        );
        let mut done_byte = 0u8;
        assert_eq!(unsafe { read(done[0], &mut done_byte, 1) }, 1);
        check_mapping(child_addr, PAGE_SIZE, &expected);
        unmap(child_addr, PAGE_SIZE);
        std::process::exit(0);
    }
    unsafe {
        close(ready[1]);
        close(done[0]);
    }
    let mut ready_byte = 0u8;
    assert_eq!(unsafe { read(ready[0], &mut ready_byte, 1) }, 1);
    assert_eq!(ready_byte, b'R');
    for page_index in 0..pages {
        let start = page_index * PAGE_SIZE;
        let mapped = unsafe { core::slice::from_raw_parts(addr.add(start), PAGE_SIZE) };
        assert_eq!(mapped, &bytes[start..start + PAGE_SIZE]);
    }
    let mapped = unsafe { core::slice::from_raw_parts(addr.add(page_offset), PAGE_SIZE) };
    assert_eq!(mapped, &expected[..]);
    let done_byte = b'D';
    assert_eq!(unsafe { write(done[1], &done_byte, 1) }, 1);
    let mut status = 0;
    assert_eq!(unsafe { waitpid(pid, &mut status, 0) }, pid);
    assert_eq!(status, 0);
    let page_addr = unsafe { addr.add(page_offset) };
    check_mapping(page_addr, PAGE_SIZE, &expected);
    unsafe {
        close(ready[0]);
        close(done[1]);
    }
    unmap(addr, len);
    println!("PAGE_CACHE_MMAP_SMP_ALIAS_OK");
    Ok(())
}

pub(crate) fn run_mmap_failure() -> io::Result<()> {
    let io_path = hook_test_path("io", 1)?;
    let io_bytes: Vec<u8> = (0..2 * PAGE_SIZE).map(|index| (index % 233) as u8).collect();
    drop(create_with(&io_path, &io_bytes)?);
    let io_file = File::open(&io_path)?;
    let io_addr = map_file(&io_file, 0, 2 * PAGE_SIZE);
    println!("PAGE_CACHE_MMAP_FAILURE_BEGIN");
    let io_second = unsafe { io_addr.add(PAGE_SIZE) };
    let status = fork_child_status(|| {
        unsafe {
            let _ = core::ptr::read_volatile(io_second);
        }
    });
    assert_ne!(status, 0);
    check_mapping(io_addr, 2 * PAGE_SIZE, &io_bytes);
    unmap(io_addr, 2 * PAGE_SIZE);

    let frame_path = hook_test_path("frame", 0)?;
    let frame_bytes: Vec<u8> = (0..PAGE_SIZE).map(|index| (index % 239) as u8).collect();
    drop(create_with(&frame_path, &frame_bytes)?);
    let frame_file = File::open(&frame_path)?;
    let frame_addr = map_file(&frame_file, 0, PAGE_SIZE);
    let status = fork_child_status(|| {
        unsafe {
            let _ = core::ptr::read_volatile(frame_addr);
        }
    });
    assert_ne!(status, 0);
    check_mapping(frame_addr, PAGE_SIZE, &frame_bytes);
    unmap(frame_addr, PAGE_SIZE);
    println!("PAGE_CACHE_MMAP_FAILURE_OK");
    Ok(())
}

fn pressure_byte(page: usize, offset: usize) -> u8 {
    (((page * PAGE_SIZE + offset) * 29) % 251) as u8
}

fn check_pressure_page(addr: *mut u8, page: usize, expected: &mut [u8]) {
    for (offset, byte) in expected.iter_mut().enumerate() {
        *byte = pressure_byte(page, offset);
    }
    let start = page * PAGE_SIZE;
    let mapped = unsafe { core::slice::from_raw_parts(addr.add(start), PAGE_SIZE) };
    assert_eq!(mapped, expected);
}

pub(crate) fn run_mmap_pressure() -> io::Result<()> {
    let pages = 2 * 256 + 8;
    let len = pages * PAGE_SIZE;
    let path = unused_test_path("mmap-pressure")?;
    {
        let mut writer = OpenOptions::new()
            .create(true)
            .mode(0o600)
            .write(true)
            .open(&path)?;
        let mut page = vec![0u8; PAGE_SIZE];
        for page_index in 0..pages {
            for (offset, byte) in page.iter_mut().enumerate() {
                *byte = pressure_byte(page_index, offset);
            }
            writer.write_all(&page)?;
        }
    }
    let file = File::open(&path)?;
    let addr = map_file(&file, 0, len);
    println!("PAGE_CACHE_MMAP_PRESSURE_BEGIN");
    let _before = open_stats("/tests/cache-hook-stats-p0-0.bin")?;
    let mut expected = vec![0u8; PAGE_SIZE];
    for page in 0..pages {
        check_pressure_page(addr, page, &mut expected);
    }
    let _forward = open_stats("/tests/cache-hook-stats-p0-1.bin")?;
    for page in (0..pages).rev() {
        check_pressure_page(addr, page, &mut expected);
    }
    let _after = open_stats("/tests/cache-hook-stats-p0-2.bin")?;
    unmap(addr, len);
    println!("PAGE_CACHE_MMAP_PRESSURE_OK");
    Ok(())
}

pub(crate) fn run_mmap_quota() -> io::Result<()> {
    let path = unused_test_path("mmap-quota")?;
    let bytes: Vec<u8> = (0..PAGE_SIZE).map(|index| ((index * 37) % 251) as u8).collect();
    drop(create_with(&path, &bytes)?);
    let file = File::open(&path)?;
    println!("PAGE_CACHE_MMAP_QUOTA_BEGIN");
    let _s0 = open_stats("/tests/cache-hook-stats-p0-0.bin")?;
    let mut reader = File::open(&path)?;
    let mut readback = vec![0u8; PAGE_SIZE];
    assert_eq!(reader.read(&mut readback)?, PAGE_SIZE);
    assert_eq!(readback, bytes);
    let _s1 = open_stats("/tests/cache-hook-stats-p0-1.bin")?;
    let first = map_file(&file, 0, PAGE_SIZE);
    check_mapping(first, PAGE_SIZE, &bytes);
    let _s2 = open_stats("/tests/cache-hook-stats-p0-2.bin")?;
    let second = map_file(&file, 0, PAGE_SIZE);
    check_mapping(second, PAGE_SIZE, &bytes);
    let _s3 = open_stats("/tests/cache-hook-stats-p0-3.bin")?;
    unmap(first, PAGE_SIZE);
    let _s4 = open_stats("/tests/cache-hook-stats-p0-4.bin")?;
    unmap(second, PAGE_SIZE);
    let _s5 = open_stats("/tests/cache-hook-stats-p0-5.bin")?;
    println!("PAGE_CACHE_MMAP_QUOTA_OK");
    Ok(())
}
