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

pub(crate) fn run_fail_io() -> io::Result<()> {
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

pub(crate) fn run_fail_alloc() -> io::Result<()> {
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

pub(crate) fn run_beforewait() -> io::Result<()> {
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

pub(crate) fn run_failure() -> io::Result<()> {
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