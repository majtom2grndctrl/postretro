// What a resource's owner holds: its ledger entry, and the recording span its drops park in.
// See: context/lib/rendering_pipeline.md §12 (Memory Accounting)

use std::marker::PhantomData;
use std::sync::Arc;
use std::thread::ThreadId;

use super::Ledger;
use crate::row::{Claim, Lifetime};

/// One recorded resource. Dropping it moves the row to pending-free; hold it
/// exactly as long as the resource it stands for.
#[derive(Debug)]
pub struct LedgerEntry {
    pub(super) ledger: Arc<Ledger>,
    pub(super) id: u64,
}

impl LedgerEntry {
    pub fn ledger(&self) -> &Arc<Ledger> {
        &self.ledger
    }

    /// The family and lifetime this resource is charged to now. A growth
    /// that replaces it opens this claim, so the replacement lands where the
    /// generation it replaces did.
    pub fn claim(&self) -> Claim {
        self.ledger
            .claim_of(self.id)
            .expect("a live entry's row is live")
    }

    /// Re-tags this resource's row: a pool generation moving into retirement
    /// sets `retiring`.
    pub fn set_lifetime(&self, lifetime: Lifetime) {
        self.ledger.retag(self.id, lifetime);
    }
}

impl Drop for LedgerEntry {
    fn drop(&mut self) {
        self.ledger.release(self.id);
    }
}

/// A recording span on one thread: see [`Ledger::recording`]. Ending it (by
/// drop) stamps the thread's parked drops with the then-current epoch.
#[derive(Debug)]
#[must_use = "a recording span ends when its guard drops"]
pub struct RecordingGuard {
    pub(super) ledger: Arc<Ledger>,
    pub(super) thread: ThreadId,
    // The span belongs to the thread that opened it.
    pub(super) _not_send: PhantomData<*const ()>,
}

impl Drop for RecordingGuard {
    fn drop(&mut self) {
        self.ledger.end_recording(self.thread);
    }
}
