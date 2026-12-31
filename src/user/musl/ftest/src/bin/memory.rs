use std::{
    env,
    fs::{File, OpenOptions},
    io::{self, Read, Write},
    os::fd::AsRawFd,
    os::unix::fs::OpenOptionsExt,
    time::{Duration, Instant},
};

const PAGE_SIZE: usize = 4096;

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
    fn fork() -> i32;
    fn waitpid(pid: i32, status: *mut i32, options: i32) -> i32;
    fn pipe(fds: *mut i32) -> i32;
    fn read(fd: i32, buf: *mut u8, count: usize) -> isize;
    fn write(fd: i32, buf: *const u8, count: usize) -> isize;
    fn close(fd: i32) -> i32;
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

fn warm_active_cache() -> io::Result<()> {
    let pages = 128usize;
    let path = "/tests/memory-active-file.bin";
    {
        let mut writer = OpenOptions::new()
            .create(true)
            .mode(0o600)
            .write(true)
            .open(path)?;
        let mut page = vec![0u8; PAGE_SIZE];
        for page_index in 0..pages {
            for (offset, byte) in page.iter_mut().enumerate() {
                *byte = ((page_index * PAGE_SIZE + offset) % 239) as u8;
            }
            writer.write_all(&page)?;
        }
    }
    let mut reader = File::open(path)?;
    let mut buf = vec![0u8; PAGE_SIZE];
    for _ in 0..pages {
        let mut read = 0usize;
        while read < PAGE_SIZE {
            let count = reader.read(&mut buf[read..])?;
            if count == 0 {
                return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "warm file"));
            }
            read += count;
        }
    }
    println!("MEMORY_WARM_ACTIVE_OK");
    Ok(())
}

fn active_pressure(low: usize, high: usize, pages: usize) -> io::Result<()> {
    let hook_path = format!("/tests/cache-hook-watermark-p{low}-{high}.bin");
    println!("MEMORY_ACTIVE_PRESSURE_BEGIN");
    let _watermark = open_hook(&hook_path)?;
    println!("MEMORY_ACTIVE_CHECK_BEGIN");
    let _before = memstats()?;
    let len = pages * PAGE_SIZE;
    let addr = unsafe { mmap(core::ptr::null_mut(), len, 3, 0x22, -1, 0) };
    if addr as usize == usize::MAX {
        return Err(io::Error::last_os_error());
    }
    for page in 0..pages {
        unsafe {
            core::ptr::write_volatile(addr.add(page * PAGE_SIZE), page as u8);
        }
    }
    let start = Instant::now();
    while start.elapsed() < Duration::from_millis(100) {
        std::thread::yield_now();
    }
    let _after = memstats()?;
    if unsafe { munmap(addr, len) } != 0 {
        return Err(io::Error::last_os_error());
    }
    println!("MEMORY_ACTIVE_PRESSURE_OK");
    Ok(())
}

fn pressure_exhaust(pages: usize) -> io::Result<()> {
    println!("MEMORY_EXHAUST_CHECK_BEGIN");
    let _before = memstats()?;
    let len = pages * PAGE_SIZE;
    let addr = unsafe { mmap(core::ptr::null_mut(), len, 3, 0x22, -1, 0) };
    if addr as usize == usize::MAX {
        return Err(io::Error::last_os_error());
    }
    for page in 0..pages {
        unsafe {
            core::ptr::write_volatile(addr.add(page * PAGE_SIZE), page as u8);
        }
    }
    let _after = memstats()?;
    if unsafe { munmap(addr, len) } != 0 {
        return Err(io::Error::last_os_error());
    }
    println!("MEMORY_EXHAUST_OK");
    Ok(())
}

fn mapped_byte(page: usize, offset: usize) -> u8 {
    (((page * PAGE_SIZE + offset) * 29) % 251) as u8
}

fn write_pattern_file(path: &str, pages: usize) -> io::Result<()> {
    const CHUNK_PAGES: usize = 64;
    let mut writer = OpenOptions::new()
        .create(true)
        .mode(0o600)
        .write(true)
        .open(path)?;
    let mut chunk = vec![0u8; CHUNK_PAGES * PAGE_SIZE];
    let mut done = 0usize;
    while done < pages {
        let count = core::cmp::min(CHUNK_PAGES, pages - done);
        for page_index in done..done + count {
            let base = (page_index - done) * PAGE_SIZE;
            for offset in 0..PAGE_SIZE {
                chunk[base + offset] = mapped_byte(page_index, offset);
            }
        }
        writer.write_all(&chunk[..count * PAGE_SIZE])?;
        done += count;
    }
    Ok(())
}

fn verify_page(addr: *mut u8, page: usize) -> bool {
    let mut expected = [0u8; PAGE_SIZE];
    for (offset, byte) in expected.iter_mut().enumerate() {
        *byte = mapped_byte(page, offset);
    }
    let start = page * PAGE_SIZE;
    let mapped = unsafe { core::slice::from_raw_parts(addr.add(start), PAGE_SIZE) };
    mapped == expected
}

fn allocate_anonymous(pages: usize) -> io::Result<*mut u8> {
    let len = pages * PAGE_SIZE;
    let addr = unsafe { mmap(core::ptr::null_mut(), len, 3, 0x22, -1, 0) };
    if addr as usize == usize::MAX {
        return Err(io::Error::last_os_error());
    }
    for page in 0..pages {
        unsafe {
            core::ptr::write_volatile(addr.add(page * PAGE_SIZE), page as u8);
        }
    }
    Ok(addr)
}

fn wait_for_worker() {
    let start = Instant::now();
    while start.elapsed() < Duration::from_millis(100) {
        std::thread::yield_now();
    }
}

fn mapped_pressure(pages: usize, anon_pages: usize) -> io::Result<()> {
    let _active = open_hook("/tests/cache-hook-cap1-p0-0.bin")?;
    let path = "/tests/memory-mapped-file.bin";
    write_pattern_file(path, pages)?;
    let file = File::open(path)?;
    let len = pages * PAGE_SIZE;
    let addr = unsafe {
        mmap(
            core::ptr::null_mut(),
            len,
            1,
            2,
            file.as_raw_fd(),
            0,
        )
    };
    if addr as usize == usize::MAX {
        return Err(io::Error::last_os_error());
    }
    for page in 0..pages {
        if !verify_page(addr, page) {
            return Err(io::Error::other("mapped warm data mismatch"));
        }
    }
    println!("MEMORY_MAPPED_PRESSURE_BEGIN");
    let _watermark = open_hook("/tests/cache-hook-watermarkrel-p64-32.bin")?;
    println!("MEMORY_MAPPED_CHECK_BEGIN");
    let _before = memstats()?;
    let anon = allocate_anonymous(anon_pages)?;
    wait_for_worker();
    let _after = memstats()?;
    if unsafe { munmap(anon, anon_pages * PAGE_SIZE) } != 0 {
        return Err(io::Error::last_os_error());
    }
    for page in 0..pages {
        if !verify_page(addr, page) {
            return Err(io::Error::other("mapped refault data mismatch"));
        }
    }
    if unsafe { munmap(addr, len) } != 0 {
        return Err(io::Error::last_os_error());
    }
    println!("MEMORY_MAPPED_PRESSURE_OK");
    Ok(())
}

fn idle_pressure(file_pages: usize, anon_pages: usize) -> io::Result<()> {
    let path = "/tests/memory-idle-mapped-file.bin";
    write_pattern_file(path, file_pages)?;
    let file = File::open(path)?;
    let len = file_pages * PAGE_SIZE;
    let addr = unsafe {
        mmap(
            core::ptr::null_mut(),
            len,
            1,
            2,
            file.as_raw_fd(),
            0,
        )
    };
    if addr as usize == usize::MAX {
        return Err(io::Error::last_os_error());
    }
    for page in 0..file_pages {
        if !verify_page(addr, page) {
            return Err(io::Error::other("idle warm data mismatch"));
        }
    }
    println!("MEMORY_IDLE_BEGIN");
    let mut go = [-1i32; 2];
    let mut done = [-1i32; 2];
    let mut release = [-1i32; 2];
    unsafe {
        if pipe(go.as_mut_ptr()) != 0
            || pipe(done.as_mut_ptr()) != 0
            || pipe(release.as_mut_ptr()) != 0
        {
            return Err(io::Error::last_os_error());
        }
    }
    let pid = unsafe { fork() };
    if pid < 0 {
        return Err(io::Error::last_os_error());
    }
    if pid == 0 {
        unsafe {
            close(go[1]);
            close(done[0]);
            close(release[1]);
        }
        let mut byte = 0u8;
        if unsafe { read(go[0], &mut byte, 1) } != 1 {
            return Err(io::Error::other("child wait go failed"));
        }
        let phase_pages = anon_pages / 2;
        let anon_first = allocate_anonymous(phase_pages)?;
        wait_for_worker();
        println!("MEMORY_IDLE_PHASE1_BEGIN");
        let _phase1_stats = memstats()?;
        let anon_second = allocate_anonymous(anon_pages - phase_pages)?;
        wait_for_worker();
        println!("MEMORY_IDLE_PHASE2_BEGIN");
        let _phase2_stats = memstats()?;
        let done_byte = b'D';
        if unsafe { write(done[1], &done_byte, 1) } != 1 {
            return Err(io::Error::other("child done signal failed"));
        }
        if unsafe { read(release[0], &mut byte, 1) } != 1 {
            return Err(io::Error::other("child release signal failed"));
        }
        println!("MEMORY_IDLE_CHILD_OK");
        if unsafe { munmap(anon_first, phase_pages * PAGE_SIZE) } != 0
            || unsafe { munmap(anon_second, (anon_pages - phase_pages) * PAGE_SIZE) } != 0
        {
            return Err(io::Error::last_os_error());
        }
        unsafe {
            close(go[0]);
            close(done[1]);
            close(release[0]);
        }
        std::process::exit(0);
    }
    unsafe {
        close(go[0]);
        close(done[1]);
        close(release[0]);
    }
    let _watermark = open_hook("/tests/cache-hook-watermarkrel-p64-32.bin")?;
    println!("MEMORY_IDLE_BEFORE_BEGIN");
    let _before = memstats()?;
    let go_byte = b'G';
    if unsafe { write(go[1], &go_byte, 1) } != 1 {
        return Err(io::Error::other("parent go signal failed"));
    }
    let mut byte = 0u8;
    if unsafe { read(done[0], &mut byte, 1) } != 1 {
        return Err(io::Error::other("parent wait child failed"));
    }
    println!("MEMORY_IDLE_AFTER_BEGIN");
    let _after = memstats()?;
    let release_byte = b'R';
    if unsafe { write(release[1], &release_byte, 1) } != 1 {
        return Err(io::Error::other("parent release signal failed"));
    }
    let mut status = 0i32;
    if unsafe { waitpid(pid, &mut status, 0) } != pid || status != 0 {
        return Err(io::Error::other("child did not exit cleanly"));
    }
    println!("MEMORY_IDLE_VERIFY_BEGIN");
    for page in 0..file_pages {
        if !verify_page(addr, page) {
            return Err(io::Error::other("idle parent refault mismatch"));
        }
    }
    println!("MEMORY_IDLE_WARM_BEGIN");
    let _warm = memstats()?;
    for page in 0..file_pages {
        if !verify_page(addr, page) {
            return Err(io::Error::other("idle parent second pass mismatch"));
        }
    }
    println!("MEMORY_IDLE_SECOND_BEGIN");
    let _second = memstats()?;
    unsafe {
        close(go[1]);
        close(done[0]);
        close(release[1]);
    }
    if unsafe { munmap(addr, len) } != 0 {
        return Err(io::Error::last_os_error());
    }
    println!("MEMORY_IDLE_OK");
    Ok(())
}

fn revoke_unmap_race() -> io::Result<()> {
    let _cap = open_hook("/tests/cache-hook-cap1-p0-0.bin")?;
    let _pause = open_hook("/tests/cache-hook-mappedpause-p0-0.bin")?;
    let path = "/tests/memory-revoke-race.bin";
    write_pattern_file(path, 1)?;
    let file = File::open(path)?;
    let addr = unsafe {
        mmap(
            core::ptr::null_mut(),
            PAGE_SIZE,
            1,
            2,
            file.as_raw_fd(),
            0,
        )
    };
    if addr as usize == usize::MAX {
        return Err(io::Error::last_os_error());
    }
    if !verify_page(addr, 0) {
        return Err(io::Error::other("revoke race warm data mismatch"));
    }
    let _watermark = open_hook("/tests/cache-hook-watermarkrel-p64-32.bin")?;
    println!("MEMORY_REVOKE_RACE_BEGIN");
    let _before = memstats()?;
    let anon = allocate_anonymous(128)?;
    open_hook("/tests/cache-hook-mappedwait-p0-0.bin")?;
    let _paused = memstats()?;
    if unsafe { munmap(addr, PAGE_SIZE) } != 0 {
        return Err(io::Error::last_os_error());
    }
    open_hook("/tests/cache-hook-mappedrelease-p0-0.bin")?;
    open_hook("/tests/cache-hook-reclaimdone-p0-0.bin")?;
    if unsafe { munmap(anon, 128 * PAGE_SIZE) } != 0 {
        return Err(io::Error::last_os_error());
    }
    let _after = memstats()?;
    println!("MEMORY_REVOKE_RACE_OK");
    Ok(())
}

fn fence_quarantine() -> io::Result<()> {
    let _cap = open_hook("/tests/cache-hook-cap1-p0-0.bin")?;
    let _fail = open_hook("/tests/cache-hook-revokefail-p0-0.bin")?;
    let path = "/tests/memory-fence-file.bin";
    write_pattern_file(path, 1)?;
    let file = File::open(path)?;
    let addr = unsafe {
        mmap(
            core::ptr::null_mut(),
            PAGE_SIZE,
            1,
            2,
            file.as_raw_fd(),
            0,
        )
    };
    if addr as usize == usize::MAX {
        return Err(io::Error::last_os_error());
    }
    if !verify_page(addr, 0) {
        return Err(io::Error::other("fence warm data mismatch"));
    }
    let _watermark = open_hook("/tests/cache-hook-watermarkrel-p64-32.bin")?;
    println!("MEMORY_FENCE_CHECK_BEGIN");
    let _before = memstats()?;
    let anon = allocate_anonymous(128)?;
    wait_for_worker();
    let _after = memstats()?;
    if !verify_page(addr, 0) {
        return Err(io::Error::other("quarantined mapping data mismatch"));
    }
    if unsafe { munmap(anon, 128 * PAGE_SIZE) } != 0 {
        return Err(io::Error::last_os_error());
    }
    if unsafe { munmap(addr, PAGE_SIZE) } != 0 {
        return Err(io::Error::last_os_error());
    }
    let _released = memstats()?;
    println!("MEMORY_FENCE_OK");
    Ok(())
}

fn beyond_ram(pages: usize) -> io::Result<()> {
    let path = "/tests/memory-beyond-ram-file.bin";
    let file = File::open(path)?;
    let len = pages * PAGE_SIZE;
    let addr = unsafe {
        mmap(
            core::ptr::null_mut(),
            len,
            1,
            2,
            file.as_raw_fd(),
            0,
        )
    };
    if addr as usize == usize::MAX {
        return Err(io::Error::last_os_error());
    }
    println!("MEMORY_BEYOND_BEGIN");
    let _before = memstats()?;
    println!("MEMORY_BEYOND_CHECK_BEGIN");
    for page in 0..pages {
        if !verify_page(addr, page) {
            return Err(io::Error::other("beyond forward mismatch"));
        }
    }
    let _forward = memstats()?;
    println!("MEMORY_BEYOND_FORWARD_BEGIN");
    for page in (0..pages).rev() {
        if !verify_page(addr, page) {
            return Err(io::Error::other("beyond reverse mismatch"));
        }
    }
    let _reverse = memstats()?;
    println!("MEMORY_BEYOND_REVERSE_BEGIN");
    if unsafe { munmap(addr, len) } != 0 {
        return Err(io::Error::last_os_error());
    }
    println!("MEMORY_BEYOND_OK");
    Ok(())
}

fn mapped_alias_pressure(aliases: usize, anon_pages: usize) -> io::Result<()> {
    let _active = open_hook("/tests/cache-hook-cap1-p0-0.bin")?;
    let path = "/tests/memory-mapped-alias-file.bin";
    write_pattern_file(path, 1)?;
    let file = File::open(path)?;
    let mut mapped = Vec::with_capacity(aliases);
    for _ in 0..aliases {
        let addr = unsafe {
            mmap(
                core::ptr::null_mut(),
                PAGE_SIZE,
                1,
                2,
                file.as_raw_fd(),
                0,
            )
        };
        if addr as usize == usize::MAX {
            return Err(io::Error::last_os_error());
        }
        if !verify_page(addr, 0) {
            return Err(io::Error::other("alias warm data mismatch"));
        }
        mapped.push(addr);
    }
    println!("MEMORY_MAPPED_ALIAS_BEGIN");
    let _watermark = open_hook("/tests/cache-hook-watermarkrel-p64-32.bin")?;
    println!("MEMORY_MAPPED_ALIAS_CHECK_BEGIN");
    let _before = memstats()?;
    let anon = allocate_anonymous(anon_pages)?;
    wait_for_worker();
    let _after = memstats()?;
    if unsafe { munmap(anon, anon_pages * PAGE_SIZE) } != 0 {
        return Err(io::Error::last_os_error());
    }
    for addr in mapped.iter().copied() {
        if !verify_page(addr, 0) {
            return Err(io::Error::other("alias refault data mismatch"));
        }
    }
    for addr in mapped {
        if unsafe { munmap(addr, PAGE_SIZE) } != 0 {
            return Err(io::Error::last_os_error());
        }
    }
    println!("MEMORY_MAPPED_ALIAS_OK");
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
    reader.read_exact(&mut buf)?;
    if buf != page {
        return Err(io::Error::other("reserve fallback data mismatch"));
    }
    let _after = memstats()?;
    println!("MEMORY_RESERVE_FALLBACK_OK");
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
        Some("warm-active") => warm_active_cache(),
        Some("active-pressure") => {
            let low = env::args().nth(2).unwrap().parse().unwrap();
            let high = env::args().nth(3).unwrap().parse().unwrap();
            let pages = env::args().nth(4).unwrap().parse().unwrap();
            active_pressure(low, high, pages)
        }
        Some("mapped-pressure") => {
            let pages = env::args().nth(2).unwrap().parse().unwrap();
            let anon_pages = env::args().nth(3).unwrap().parse().unwrap();
            mapped_pressure(pages, anon_pages)
        }
        Some("mapped-alias-pressure") => {
            let aliases = env::args().nth(2).unwrap().parse().unwrap();
            let anon_pages = env::args().nth(3).unwrap().parse().unwrap();
            mapped_alias_pressure(aliases, anon_pages)
        }
        Some("pressure-exhaust") => {
            let pages = env::args().nth(2).unwrap().parse().unwrap();
            pressure_exhaust(pages)
        }
        Some("idle-pressure") => {
            let file_pages = env::args().nth(2).unwrap().parse().unwrap();
            let anon_pages = env::args().nth(3).unwrap().parse().unwrap();
            idle_pressure(file_pages, anon_pages)
        }
        Some("beyond-ram") => {
            let pages = env::args().nth(2).unwrap().parse().unwrap();
            beyond_ram(pages)
        }
        Some("fence-quarantine") => fence_quarantine(),
        Some("revoke-race") => revoke_unmap_race(),
        _ => Err(io::Error::new(io::ErrorKind::InvalidInput, "usage: memory")),
    }
}
