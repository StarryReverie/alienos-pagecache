use std::{
    fs::{File, OpenOptions},
    io::{self, Read, Seek, SeekFrom, Write},
    os::unix::fs::OpenOptionsExt,
};

const PAGE_SIZE: usize = 4096;
fn unused_test_path() -> io::Result<String> {
    for index in 0..64 {
        let path = format!("/tests/cache-check-{index}.bin");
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

fn read_crossing(file: &mut File, expected: &[u8]) -> io::Result<()> {
    file.seek(SeekFrom::Start((PAGE_SIZE - 3) as u64))?;
    let mut bytes = [0; 16];
    assert_eq!(file.read(&mut bytes)?, expected.len());
    assert_eq!(&bytes[..expected.len()], expected);
    Ok(())
}

fn main() -> io::Result<()> {
    let path = unused_test_path()?;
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
    println!("PAGE_CACHE_COLD");
    read_crossing(&mut first, expected)?;
    assert_eq!(first.read(&mut [0; 1])?, 0);
    println!("PAGE_CACHE_WARM");
    read_crossing(&mut second, expected)?;
    println!("PAGE_CACHE_MUTATE");

    writer.seek(SeekFrom::Start(PAGE_SIZE as u64))?;
    writer.write_all(b"fresh")?;
    let mut updated = expected.to_vec();
    updated[3..].copy_from_slice(b"fresh");
    read_crossing(&mut second, &updated)?;

    writer.set_len((PAGE_SIZE + 2) as u64)?;
    read_crossing(&mut first, &updated[..5])?;
    assert_eq!(first.read(&mut [0; 1])?, 0);
    println!("PAGE_CACHE_OK");
    Ok(())
}
