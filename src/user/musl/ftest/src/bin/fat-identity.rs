use std::{fs::File, io::Read, os::unix::fs::MetadataExt};

fn main() -> std::io::Result<()> {
    let mut first = File::open("/tests/hello.txt")?;
    let mut second = File::open("/tests/hello.txt")?;
    let other = File::open("/tests/bash")?;
    let identity = |file: &File| file.metadata().map(|stat| (stat.dev(), stat.ino()));

    assert_eq!(identity(&first)?, identity(&second)?);
    assert_ne!(identity(&first)?, identity(&other)?);
    for file in [&mut first, &mut second] {
        let mut contents = Vec::new();
        file.read_to_end(&mut contents)?;
        assert_eq!(contents, b"alien isolation block read ok\n");
    }

    println!("FAT_IDENTITY_OK");
    Ok(())
}
