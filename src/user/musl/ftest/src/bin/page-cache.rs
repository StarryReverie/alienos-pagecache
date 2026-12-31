#[path = "page_cache/support.rs"]
mod support;
#[path = "page_cache/read_cases.rs"]
mod read_cases;
#[path = "page_cache/failure_cases.rs"]
mod failure_cases;
#[path = "page_cache/coherence_cases.rs"]
mod coherence_cases;
#[path = "page_cache/mmap_cases.rs"]
mod mmap_cases;

use std::{env, io};
use coherence_cases::*;
use failure_cases::*;
use mmap_cases::*;
use read_cases::*;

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
        Some("mmap-quota") => run_mmap_quota(),
        Some("mmap-waiter") => run_mmap_waiter(),
        Some("mmap-smp-alias") => run_mmap_smp_alias(),
        Some("mmap-failure") => run_mmap_failure(),
        _ => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "usage: page-cache <basic|offset|reuse|mutation|large|concurrent|pressure|fail-io|fail-alloc|failure|beforewait|mutate|namespace|identity|retired|stats|capacity|mmap-basic|mmap-lifecycle|mmap-sharing|mmap-partial|mmap-bounds|mmap-protect|mmap-mutation|mmap-pressure|mmap-quota|mmap-waiter|mmap-smp-alias|mmap-failure>",
        )),
    }
}
