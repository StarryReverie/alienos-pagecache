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

pub(crate) const PAGE_SIZE: usize = 4096;
pub(crate) const LARGE_READ_SIZE: usize = (256 + 8) * PAGE_SIZE;
pub(crate) const EIO: i32 = 5;
pub(crate) const ENOMEM: i32 = 12;

pub(crate) fn unused_test_path(name: &str) -> io::Result<String> {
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

pub(crate) fn hook_test_path(mode: &str, page: usize) -> io::Result<String> {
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

pub(crate) fn create_with(path: &str, bytes: &[u8]) -> io::Result<File> {
    let mut file = OpenOptions::new()
        .create(true)
        .mode(0o600)
        .write(true)
        .open(path)?;
    file.write_all(bytes)?;
    Ok(file)
}

pub(crate) fn open_stats(path: &str) -> io::Result<File> {
    OpenOptions::new()
        .create(true)
        .mode(0o600)
        .write(true)
        .open(path)
}

pub(crate) fn read_crossing(file: &mut File, expected: &[u8]) -> io::Result<()> {
    file.seek(SeekFrom::Start((PAGE_SIZE - 3) as u64))?;
    let mut bytes = vec![0; expected.len()];
    assert_eq!(file.read(&mut bytes)?, expected.len());
    assert_eq!(&bytes[..expected.len()], expected);
    Ok(())
}


pub(crate) fn read_page(path: &str) -> io::Result<Vec<u8>> {
    let mut file = File::open(path)?;
    let mut bytes = vec![0; PAGE_SIZE];
    assert_eq!(file.read(&mut bytes)?, PAGE_SIZE);
    Ok(bytes)
}
