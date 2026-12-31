#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct MapRequest {
    pub space_id: u64,
    pub vaddr: u64,
    pub attempt: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct MapTicket {
    pub space_id: u64,
    pub vaddr: u64,
    pub attempt: u64,
    pub vfs_instance: u64,
    pub generation: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MappedFrame {
    pub ticket: MapTicket,
    pub pa: u64,
    pub valid_len: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MapAcquireOutcome {
    Frame(MappedFrame),
    Fallback,
    Retry,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RevokeAck {
    pub ticket: MapTicket,
    pub status: u8,
}

pub const REVOKE_OK: u8 = 0;
pub const REVOKE_PENDING_FENCE: u8 = 1;
pub const REVOKE_MISSING: u8 = 2;

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReclaimBatchResult {
    pub freed: usize,
    pub reason: u8,
}

pub const RECLAIM_PROGRESS: u8 = 0;
pub const RECLAIM_TEMPORARILY_PINNED: u8 = 1;
pub const RECLAIM_NO_VICTIMS: u8 = 2;
pub const RECLAIM_REPLACEMENT_BUSY: u8 = 3;
pub const RECLAIM_FENCE_ERROR: u8 = 4;
