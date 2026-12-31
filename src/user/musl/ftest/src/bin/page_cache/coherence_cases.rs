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

pub(crate) fn run_mutate() -> io::Result<()> {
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

pub(crate) fn run_namespace() -> io::Result<()> {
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

pub(crate) fn run_identity() -> io::Result<()> {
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

pub(crate) fn run_retired() -> io::Result<()> {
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

pub(crate) fn run_stats() -> io::Result<()> {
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

pub(crate) fn run_capacity() -> io::Result<()> {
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
