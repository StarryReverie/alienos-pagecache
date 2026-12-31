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

pub(crate) fn run_offset() -> io::Result<()> {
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

pub(crate) fn run_basic() -> io::Result<()> {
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

pub(crate) fn run_reuse() -> io::Result<()> {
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

pub(crate) fn run_mutation() -> io::Result<()> {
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

pub(crate) fn run_large() -> io::Result<()> {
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

pub(crate) fn run_pressure() -> io::Result<()> {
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

pub(crate) fn run_concurrent() -> io::Result<()> {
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