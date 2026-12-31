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
        _ => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "usage: page-cache <basic|offset|reuse|mutation|large|concurrent|pressure|fail-io|fail-alloc|failure|beforewait|mutate|namespace|identity|retired|stats|capacity>",
        )),
    }
}
