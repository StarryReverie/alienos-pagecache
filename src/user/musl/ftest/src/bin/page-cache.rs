use std::{
    env,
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

const PAGE_SIZE: usize = 4096;
const LARGE_READ_SIZE: usize = (256 + 8) * PAGE_SIZE;
const EIO: i32 = 5;
const ENOMEM: i32 = 12;

fn unused_test_path(name: &str) -> io::Result<String> {
    for index in 0..64 {
        let path = format!("/tests/cache-{name}-{index}.bin");
        match File::open(&path) {
            Ok(_) => continue,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(path),
            Err(error) => return Err(error),
        }
    }
    Err(io::Error::other(
        "no unused cache test file on the FAT image",
    ))
}

fn hook_test_path(mode: &str, page: usize) -> io::Result<String> {
    for index in 0..64 {
        let path = format!("/tests/cache-hook-{mode}-p{page}-{index}.bin");
        match File::open(&path) {
            Ok(_) => continue,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(path),
            Err(error) => return Err(error),
        }
    }
    Err(io::Error::other(
        "no unused cache hook test file on the FAT image",
    ))
}

fn create_with(path: &str, bytes: &[u8]) -> io::Result<File> {
    let mut file = OpenOptions::new()
        .create(true)
        .mode(0o600)
        .write(true)
        .open(path)?;
    file.write_all(bytes)?;
    Ok(file)
}

fn open_stats(path: &str) -> io::Result<File> {
    OpenOptions::new()
        .create(true)
        .mode(0o600)
        .write(true)
        .open(path)
}

fn read_crossing(file: &mut File, expected: &[u8]) -> io::Result<()> {
    file.seek(SeekFrom::Start((PAGE_SIZE - 3) as u64))?;
    let mut bytes = vec![0; expected.len()];
    assert_eq!(file.read(&mut bytes)?, expected.len());
    assert_eq!(&bytes[..expected.len()], expected);
    Ok(())
}

fn run_offset() -> io::Result<()> {
    let path = unused_test_path("shared")?;
    let bytes: Vec<u8> = (0..2 * PAGE_SIZE + 17)
        .map(|i| ((i * 3) % 251) as u8)
        .collect();
    create_with(&path, &bytes)?;
    let mut first = File::open(&path)?;
    let mut second = first.try_clone()?;
    let split = PAGE_SIZE / 2;
    let mut head = vec![0; split];
    println!("PAGE_CACHE_OFFSET_BEGIN");
    assert_eq!(first.read(&mut head)?, split);
    assert_eq!(head, bytes[..split]);
    let mut next = vec![0; PAGE_SIZE];
    assert_eq!(second.read(&mut next)?, PAGE_SIZE);
    assert_eq!(next, bytes[split..split + PAGE_SIZE]);
    assert_eq!(
        first.seek(SeekFrom::Current(0))?,
        (split + PAGE_SIZE) as u64
    );
    assert_eq!(first.read(&mut [])?, 0);
    println!("PAGE_CACHE_OFFSET_OK");
    Ok(())
}

fn run_basic() -> io::Result<()> {
    let path = unused_test_path("basic")?;
    let bytes: Vec<u8> = (0..PAGE_SIZE + 5).map(|i| (i % 251) as u8).collect();
    create_with(&path, &bytes)?;
    let mut file = File::open(&path)?;
    println!("PAGE_CACHE_BASIC_BEGIN");
    assert_eq!(file.read(&mut [])?, 0);
    file.seek(SeekFrom::Start(13))?;
    let mut middle = vec![0; 100];
    assert_eq!(file.read(&mut middle)?, 100);
    assert_eq!(middle, bytes[13..113]);
    read_crossing(&mut file, &bytes[PAGE_SIZE - 3..])?;
    assert_eq!(file.read(&mut [0; 1])?, 0);

    let tail_path = unused_test_path("basic-tail")?;
    let tail: Vec<u8> = (0..PAGE_SIZE + 2).map(|i| (i % 241) as u8).collect();
    create_with(&tail_path, &tail)?;
    let mut tail_file = File::open(&tail_path)?;
    read_crossing(&mut tail_file, &tail[PAGE_SIZE - 3..PAGE_SIZE + 2])?;
    assert_eq!(tail_file.read(&mut [0; 1])?, 0);
    println!("PAGE_CACHE_BASIC_OK");
    Ok(())
}

fn run_reuse() -> io::Result<()> {
    let path = unused_test_path("reuse")?;
    let bytes: Vec<u8> = (0..PAGE_SIZE + 5).map(|i| (i % 251) as u8).collect();
    create_with(&path, &bytes)?;
    let mut first = File::open(&path)?;
    let mut second = File::open(&path)?;
    let expected = &bytes[PAGE_SIZE - 3..];
    println!("PAGE_CACHE_REUSE_BEGIN");
    read_crossing(&mut first, expected)?;
    println!("PAGE_CACHE_REUSE_WARM");
    read_crossing(&mut second, expected)?;
    println!("PAGE_CACHE_REUSE_OK");
    Ok(())
}

fn run_mutation() -> io::Result<()> {
    let path = unused_test_path("mutation")?;
    let mut writer = OpenOptions::new()
        .create(true)
        .mode(0o600)
        .write(true)
        .open(&path)?;
    let bytes: Vec<u8> = (0..PAGE_SIZE + 5).map(|i| (i % 251) as u8).collect();
    writer.write_all(&bytes)?;
    let mut first = File::open(&path)?;
    let mut second = File::open(&path)?;
    let expected = &bytes[PAGE_SIZE - 3..];
    println!("PAGE_CACHE_MUTATION_BEGIN");
    read_crossing(&mut first, expected)?;
    println!("PAGE_CACHE_MUTATION_WRITE");
    writer.seek(SeekFrom::Start(PAGE_SIZE as u64))?;
    writer.write_all(b"fresh")?;
    let mut updated = expected.to_vec();
    updated[3..].copy_from_slice(b"fresh");
    read_crossing(&mut second, &updated)?;
    println!("PAGE_CACHE_MUTATION_TRUNCATE");
    writer.set_len((PAGE_SIZE + 2) as u64)?;
    read_crossing(&mut first, &updated[..5])?;
    assert_eq!(first.read(&mut [0; 1])?, 0);
    println!("PAGE_CACHE_MUTATION_OK");
    Ok(())
}

fn run_large() -> io::Result<()> {
    let large_path = unused_test_path("large")?;
    let mut writer = OpenOptions::new()
        .create(true)
        .mode(0o600)
        .write(true)
        .open(&large_path)?;
    let large_file: Vec<u8> = (0..LARGE_READ_SIZE).map(|i| (i % 239) as u8).collect();
    writer.write_all(&large_file)?;
    let mut large = File::open(&large_path)?;
    let mut large_read = vec![0; LARGE_READ_SIZE];
    println!("PAGE_CACHE_LARGE_BEGIN");
    assert_eq!(large.read(&mut large_read)?, LARGE_READ_SIZE);
    assert_eq!(large_read, large_file);
    assert_eq!(large.seek(SeekFrom::Current(0))?, LARGE_READ_SIZE as u64);
    assert_eq!(large.read(&mut [0; 1])?, 0);
    assert_eq!(large.seek(SeekFrom::Current(0))?, LARGE_READ_SIZE as u64);
    println!("PAGE_CACHE_LARGE_OK");
    Ok(())
}

fn run_pressure() -> io::Result<()> {
    let path = unused_test_path("pressure")?;
    let bytes: Vec<u8> = (0..LARGE_READ_SIZE).map(|i| (i % 239) as u8).collect();
    create_with(&path, &bytes)?;
    let bytes = Arc::new(bytes);
    let files = [File::open(&path)?, File::open(&path)?, File::open(&path)?];
    let ready = Arc::new(AtomicUsize::new(0));
    let go = Arc::new(AtomicBool::new(false));
    let mut handles = Vec::new();
    for mut file in files {
        let ready = ready.clone();
        let go = go.clone();
        let expected = bytes.clone();
        handles.push(thread::spawn(move || {
            ready.fetch_add(1, Ordering::SeqCst);
            while !go.load(Ordering::SeqCst) {
                thread::yield_now();
            }
            let mut buf = vec![0; expected.len()];
            assert_eq!(file.read(&mut buf).unwrap(), expected.len());
            assert_eq!(buf.as_slice(), expected.as_slice());
        }));
    }
    while ready.load(Ordering::SeqCst) != 3 {
        thread::yield_now();
    }
    println!("PAGE_CACHE_PRESSURE_BEGIN");
    go.store(true, Ordering::SeqCst);
    for handle in handles {
        handle.join().unwrap();
    }
    println!("PAGE_CACHE_PRESSURE_OK");
    Ok(())
}

fn run_concurrent() -> io::Result<()> {
    let path = hook_test_path("pause", 0)?;
    let bytes: Vec<u8> = (0..PAGE_SIZE).map(|i| (i % 251) as u8).collect();
    create_with(&path, &bytes)?;
    let files = [File::open(&path)?, File::open(&path)?];
    let ready = Arc::new(AtomicUsize::new(0));
    let go = Arc::new(AtomicBool::new(false));
    let mut handles = Vec::new();
    for mut file in files {
        let ready = ready.clone();
        let go = go.clone();
        let expected = bytes.clone();
        handles.push(thread::spawn(move || {
            ready.fetch_add(1, Ordering::SeqCst);
            while !go.load(Ordering::SeqCst) {
                thread::yield_now();
            }
            let mut buf = vec![0; expected.len()];
            assert_eq!(file.read(&mut buf).unwrap(), expected.len());
            assert_eq!(buf, expected);
        }));
    }
    while ready.load(Ordering::SeqCst) != 2 {
        thread::yield_now();
    }
    println!("PAGE_CACHE_CONCURRENT_BEGIN");
    go.store(true, Ordering::SeqCst);
    for handle in handles {
        handle.join().unwrap();
    }
    println!("PAGE_CACHE_CONCURRENT_OK");
    Ok(())
}

fn run_fail_io() -> io::Result<()> {
    println!("PAGE_CACHE_FAIL_IO_BEGIN");
    let path = hook_test_path("io", 1)?;
    let bytes: Vec<u8> = (0..2 * PAGE_SIZE).map(|i| (i % 239) as u8).collect();
    create_with(&path, &bytes)?;
    let mut file = File::open(&path)?;
    file.seek(SeekFrom::Start(PAGE_SIZE as u64))?;
    let mut buf = vec![0; PAGE_SIZE];
    let error = file.read(&mut buf).unwrap_err();
    assert_eq!(error.raw_os_error(), Some(EIO));
    assert_eq!(file.read(&mut buf)?, PAGE_SIZE);
    assert_eq!(buf, bytes[PAGE_SIZE..]);

    let short_path = hook_test_path("io", 2)?;
    let four: Vec<u8> = (0..4 * PAGE_SIZE).map(|i| (i % 241) as u8).collect();
    create_with(&short_path, &four)?;
    let mut short_file = File::open(&short_path)?;
    let start = PAGE_SIZE - 3;
    short_file.seek(SeekFrom::Start(start as u64))?;
    let mut short_buf = vec![0; 3 * PAGE_SIZE];
    let short = short_file.read(&mut short_buf)?;
    assert_eq!(short, PAGE_SIZE + 3);
    assert_eq!(&short_buf[..short], &four[start..start + short]);
    let mut rest = Vec::new();
    let rest_len = short_file.read_to_end(&mut rest)?;
    assert_eq!(rest_len, 2 * PAGE_SIZE);
    assert_eq!(rest, four[2 * PAGE_SIZE..]);
    println!("PAGE_CACHE_FAIL_IO_OK");
    Ok(())
}

fn run_fail_alloc() -> io::Result<()> {
    println!("PAGE_CACHE_FAIL_ALLOC_BEGIN");
    let path = hook_test_path("alloc", 1)?;
    let bytes: Vec<u8> = (0..2 * PAGE_SIZE).map(|i| (i % 233) as u8).collect();
    create_with(&path, &bytes)?;
    let mut file = File::open(&path)?;
    file.seek(SeekFrom::Start(PAGE_SIZE as u64))?;
    let mut buf = vec![0; PAGE_SIZE];
    let error = file.read(&mut buf).unwrap_err();
    assert_eq!(error.raw_os_error(), Some(ENOMEM));
    assert_eq!(file.read(&mut buf)?, PAGE_SIZE);
    assert_eq!(buf, bytes[PAGE_SIZE..]);

    let frame_path = hook_test_path("frame", 0)?;
    let frame_bytes: Vec<u8> = (0..PAGE_SIZE).map(|i| (i % 237) as u8).collect();
    create_with(&frame_path, &frame_bytes)?;
    let mut frame_file = File::open(&frame_path)?;
    let mut frame_buf = vec![0; PAGE_SIZE];
    let frame_error = frame_file.read(&mut frame_buf).unwrap_err();
    assert_eq!(frame_error.raw_os_error(), Some(ENOMEM));
    assert_eq!(frame_file.read(&mut frame_buf)?, PAGE_SIZE);
    assert_eq!(frame_buf, frame_bytes);
    println!("PAGE_CACHE_FAIL_ALLOC_OK");
    Ok(())
}

fn run_beforewait() -> io::Result<()> {
    let path = hook_test_path("beforewait", 0)?;
    let bytes: Vec<u8> = (0..PAGE_SIZE).map(|i| (i % 229) as u8).collect();
    create_with(&path, &bytes)?;
    let files = [File::open(&path)?, File::open(&path)?];
    let ready = Arc::new(AtomicUsize::new(0));
    let go = Arc::new(AtomicBool::new(false));
    let mut handles = Vec::new();
    for mut file in files {
        let ready = ready.clone();
        let go = go.clone();
        let expected = bytes.clone();
        handles.push(thread::spawn(move || {
            ready.fetch_add(1, Ordering::SeqCst);
            while !go.load(Ordering::SeqCst) {
                thread::yield_now();
            }
            let mut buf = vec![0; expected.len()];
            assert_eq!(file.read(&mut buf).unwrap(), expected.len());
            assert_eq!(buf, expected);
        }));
    }
    while ready.load(Ordering::SeqCst) != 2 {
        thread::yield_now();
    }
    println!("PAGE_CACHE_BEFOREWAIT_BEGIN");
    go.store(true, Ordering::SeqCst);
    for handle in handles {
        handle.join().unwrap();
    }
    println!("PAGE_CACHE_BEFOREWAIT_OK");
    Ok(())
}

fn run_failure() -> io::Result<()> {
    let path = hook_test_path("failure", 0)?;
    let bytes: Vec<u8> = (0..PAGE_SIZE).map(|i| (i % 229) as u8).collect();
    create_with(&path, &bytes)?;
    let files = [File::open(&path)?, File::open(&path)?];
    let ready = Arc::new(AtomicUsize::new(0));
    let go = Arc::new(AtomicBool::new(false));
    let mut handles = Vec::new();
    for mut file in files {
        let ready = ready.clone();
        let go = go.clone();
        handles.push(thread::spawn(move || {
            ready.fetch_add(1, Ordering::SeqCst);
            while !go.load(Ordering::SeqCst) {
                thread::yield_now();
            }
            let mut buf = vec![0; PAGE_SIZE];
            match file.read(&mut buf) {
                Ok(n) => {
                    assert_eq!(n, PAGE_SIZE);
                    Ok(buf)
                }
                Err(error) => Err(error),
            }
        }));
    }
    while ready.load(Ordering::SeqCst) != 2 {
        thread::yield_now();
    }
    println!("PAGE_CACHE_FAILURE_BEGIN");
    go.store(true, Ordering::SeqCst);
    let mut successes = Vec::new();
    let mut failures = Vec::new();
    for handle in handles {
        match handle.join().unwrap() {
            Ok(buf) => successes.push(buf),
            Err(error) => failures.push(error),
        }
    }
    assert_eq!(successes.len(), 1);
    assert_eq!(failures.len(), 1);
    assert_eq!(failures[0].raw_os_error(), Some(EIO));
    assert_eq!(successes[0], bytes);
    println!("PAGE_CACHE_FAILURE_OK");
    Ok(())
}

fn run_mutate() -> io::Result<()> {
    let path = hook_test_path("mutate", 1)?;
    let original: Vec<u8> = (0..2 * PAGE_SIZE).map(|i| (i % 227) as u8).collect();
    let mut writer = create_with(&path, &original)?;
    let mut reader = File::open(&path)?;
    println!("PAGE_CACHE_MUTATE_RACE_BEGIN");
    let handle = thread::spawn(move || {
        let mut buf = vec![0; PAGE_SIZE];
        reader.seek(SeekFrom::Start(PAGE_SIZE as u64)).unwrap();
        assert_eq!(reader.read(&mut buf).unwrap(), PAGE_SIZE);
        buf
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
    println!("PAGE_CACHE_MUTATE_RACE_OK");
    Ok(())
}

fn read_page(path: &str) -> io::Result<Vec<u8>> {
    let mut file = File::open(path)?;
    let mut buf = vec![0; PAGE_SIZE];
    assert_eq!(file.read(&mut buf)?, PAGE_SIZE);
    Ok(buf)
}

fn run_namespace() -> io::Result<()> {
    let path = unused_test_path("ns-reuse")?;
    create_with(&path, &vec![b'a'; PAGE_SIZE])?;
    assert_eq!(read_page(&path)?, vec![b'a'; PAGE_SIZE]);
    fs::remove_file(&path)?;
    create_with(&path, &vec![b'b'; PAGE_SIZE])?;
    assert_eq!(read_page(&path)?, vec![b'b'; PAGE_SIZE]);

    let source = unused_test_path("ns-source")?;
    let target = unused_test_path("ns-target")?;
    create_with(&source, &vec![b'c'; PAGE_SIZE])?;
    assert_eq!(read_page(&source)?, vec![b'c'; PAGE_SIZE]);
    fs::rename(&source, &target)?;
    assert_eq!(read_page(&target)?, vec![b'c'; PAGE_SIZE]);
    create_with(&source, &vec![b'd'; PAGE_SIZE])?;
    assert_eq!(read_page(&source)?, vec![b'd'; PAGE_SIZE]);
    println!("PAGE_CACHE_NAMESPACE_OK");
    Ok(())
}

fn run_identity() -> io::Result<()> {
    let path = hook_test_path("identity", 0)?;
    let bytes: Vec<u8> = (0..PAGE_SIZE).map(|i| (i % 223) as u8).collect();
    create_with(&path, &bytes)?;
    let mut file = File::open(&path)?;
    let mut buf = vec![0; PAGE_SIZE];
    println!("PAGE_CACHE_IDENTITY_BEGIN");
    assert_eq!(file.read(&mut buf)?, PAGE_SIZE);
    assert_eq!(buf, bytes);
    println!("PAGE_CACHE_IDENTITY_OK");
    Ok(())
}

fn run_retired() -> io::Result<()> {
    let path = hook_test_path("hit", 0)?;
    let original: Vec<u8> = (0..PAGE_SIZE).map(|i| (i % 223) as u8).collect();
    let mut writer = create_with(&path, &original)?;
    let mut reader = File::open(&path)?;
    let mut fresh = File::open(&path)?;
    let mut warm = vec![0; PAGE_SIZE];
    assert_eq!(reader.read(&mut warm)?, PAGE_SIZE);
    assert_eq!(warm, original);

    println!("PAGE_CACHE_RETIRED_BEGIN");
    let handle = thread::spawn(move || {
        let mut buf = vec![0; PAGE_SIZE];
        reader.seek(SeekFrom::Start(0)).unwrap();
        assert_eq!(reader.read(&mut buf).unwrap(), PAGE_SIZE);
        buf
    });
    let start = Instant::now();
    let mut yields = 0;
    while start.elapsed().as_millis() < 20 && yields < 200_000 {
        thread::yield_now();
        yields += 1;
    }

    let pinned_stats = "/tests/cache-hook-stats-p0-0.bin";
    let _pinned_file = open_stats(pinned_stats)?;

    writer.seek(SeekFrom::Start(0))?;
    writer.write_all(b"fresh")?;

    let mut updated = vec![0; PAGE_SIZE];
    assert_eq!(fresh.read(&mut updated)?, PAGE_SIZE);
    let mut expected = original.clone();
    expected[..5].copy_from_slice(b"fresh");
    assert_eq!(updated, expected);

    let old = handle.join().unwrap();
    assert_eq!(old, original);

    let released_stats = "/tests/cache-hook-stats-p0-1.bin";
    let _released_file = open_stats(released_stats)?;
    println!("PAGE_CACHE_RETIRED_OK");
    Ok(())
}

fn run_stats() -> io::Result<()> {
    let path = unused_test_path("stats-data")?;
    let bytes: Vec<u8> = (0..2 * PAGE_SIZE).map(|i| (i % 239) as u8).collect();
    let mut writer = create_with(&path, &bytes)?;
    let mut reader = File::open(&path)?;

    println!("PAGE_CACHE_STATS_BEGIN");
    let first = "/tests/cache-hook-stats-p0-0.bin";
    let _first = open_stats(first)?;

    let mut cold = vec![0; 2 * PAGE_SIZE];
    assert_eq!(reader.read(&mut cold)?, 2 * PAGE_SIZE);
    assert_eq!(cold, bytes);
    let second = "/tests/cache-hook-stats-p0-1.bin";
    let _second = open_stats(second)?;

    reader.seek(SeekFrom::Start(0))?;
    let mut warm = vec![0; 2 * PAGE_SIZE];
    assert_eq!(reader.read(&mut warm)?, 2 * PAGE_SIZE);
    assert_eq!(warm, bytes);
    let third = "/tests/cache-hook-stats-p0-2.bin";
    let _third = open_stats(third)?;

    writer.seek(SeekFrom::Start(0))?;
    writer.write_all(b"fresh")?;
    let fourth = "/tests/cache-hook-stats-p0-3.bin";
    let _fourth = open_stats(fourth)?;
    println!("PAGE_CACHE_STATS_OK");
    Ok(())
}

fn run_capacity() -> io::Result<()> {
    let _cap1 = create_with("/tests/cache-hook-cap1-p0-0.bin", &[b'c'; PAGE_SIZE])?;
    let hook_path = hook_test_path("hit", 0)?;
    let original: Vec<u8> = (0..PAGE_SIZE).map(|i| (i % 227) as u8).collect();
    let mut writer = create_with(&hook_path, &original)?;
    let mut reader = File::open(&hook_path)?;

    let bypass_path = unused_test_path("cap-bypass")?;
    let bypass: Vec<u8> = (0..PAGE_SIZE).map(|i| (i % 211) as u8).collect();
    let _bypass_writer = create_with(&bypass_path, &bypass)?;
    let mut bypass_reader = File::open(&bypass_path)?;

    let mut warm = vec![0; PAGE_SIZE];
    assert_eq!(reader.read(&mut warm)?, PAGE_SIZE);
    assert_eq!(warm, original);

    println!("PAGE_CACHE_CAPACITY_BEGIN");
    let handle = thread::spawn(move || {
        let mut buf = vec![0; PAGE_SIZE];
        reader.seek(SeekFrom::Start(0)).unwrap();
        assert_eq!(reader.read(&mut buf).unwrap(), PAGE_SIZE);
        buf
    });
    let start = Instant::now();
    let mut yields = 0;
    while start.elapsed().as_millis() < 20 && yields < 200_000 {
        thread::yield_now();
        yields += 1;
    }

    let mut got = vec![0; PAGE_SIZE];
    assert_eq!(bypass_reader.read(&mut got)?, PAGE_SIZE);
    assert_eq!(got, bypass);

    let _pinned = open_stats("/tests/cache-hook-stats-p0-0.bin")?;
    writer.seek(SeekFrom::Start(0))?;
    writer.write_all(b"fresh")?;
    let old = handle.join().unwrap();
    assert_eq!(old, original);
    let _released = open_stats("/tests/cache-hook-stats-p0-1.bin")?;
    println!("PAGE_CACHE_CAPACITY_OK");
    Ok(())
}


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

fn run_mmap_bounds() -> io::Result<()> {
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

fn run_mmap_protect() -> io::Result<()> {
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

fn run_mmap_mutation() -> io::Result<()> {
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
    println!("PAGE_CACHE_MMAP_MUTATION_OK");
    Ok(())
}

fn run_mmap_pressure() -> io::Result<()> {
    let pages = 2 * 256 + 8;
    let len = pages * PAGE_SIZE;
    let path = unused_test_path("mmap-pressure")?;
    let bytes: Vec<u8> = (0..len)
        .map(|index| ((index * 29) % 251) as u8)
        .collect();
    drop(create_with(&path, &bytes)?);
    let file = File::open(&path)?;
    let addr = map_file(&file, 0, len);
    println!("PAGE_CACHE_MMAP_PRESSURE_BEGIN");
    let _before = open_stats("/tests/cache-hook-stats-p0-0.bin")?;
    for page in 0..pages {
        let start = page * PAGE_SIZE;
        let mapped = unsafe { core::slice::from_raw_parts(addr.add(start), PAGE_SIZE) };
        assert_eq!(mapped, &bytes[start..start + PAGE_SIZE]);
    }
    let _forward = open_stats("/tests/cache-hook-stats-p0-1.bin")?;
    for page in (0..pages).rev() {
        let start = page * PAGE_SIZE;
        let mapped = unsafe { core::slice::from_raw_parts(addr.add(start), PAGE_SIZE) };
        assert_eq!(mapped, &bytes[start..start + PAGE_SIZE]);
    }
    let _after = open_stats("/tests/cache-hook-stats-p0-2.bin")?;
    unmap(addr, len);
    println!("PAGE_CACHE_MMAP_PRESSURE_OK");
    Ok(())
}

fn main() -> io::Result<()> {
    match env::args().nth(1).as_deref() {
        Some("basic") => run_basic(),
        Some("offset") => run_offset(),
        Some("reuse") => run_reuse(),
        Some("mutation") => run_mutation(),
        Some("large") => run_large(),
        Some("concurrent") => run_concurrent(),
        Some("pressure") => run_pressure(),
        Some("fail-io") => run_fail_io(),
        Some("fail-alloc") => run_fail_alloc(),
        Some("failure") => run_failure(),
        Some("beforewait") => run_beforewait(),
        Some("mutate") => run_mutate(),
        Some("namespace") => run_namespace(),
        Some("identity") => run_identity(),
        Some("retired") => run_retired(),
        Some("stats") => run_stats(),
        Some("capacity") => run_capacity(),
        Some("mmap-basic") => run_mmap_basic(),
        Some("mmap-lifecycle") => run_mmap_lifecycle(),
        Some("mmap-sharing") => run_mmap_sharing(),
        Some("mmap-partial") => run_mmap_partial(),
        Some("mmap-bounds") => run_mmap_bounds(),
        Some("mmap-protect") => run_mmap_protect(),
        Some("mmap-mutation") => run_mmap_mutation(),
        Some("mmap-pressure") => run_mmap_pressure(),
        _ => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "usage: page-cache <basic|offset|reuse|mutation|large|concurrent|pressure|fail-io|fail-alloc|failure|beforewait|mutate|namespace|identity|retired|stats|capacity>",
        )),
    }
}
