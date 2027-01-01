// The ledger store: live rows, and pending-free rows stamped with a work-done epoch.
// See: context/lib/rendering_pipeline.md §12 (Memory Accounting)

use std::collections::BTreeMap;
use std::marker::PhantomData;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, ThreadId};

use serde::{Deserialize, Serialize};

use crate::claim::current_claim;
use crate::peaks::HeldBytes;
use crate::row::{Allocation, Claim, Family, Lifetime, Row};

mod entry;
mod snapshot;
mod step_peak;
mod summary;
#[cfg(test)]
mod tests;

pub use entry::{LedgerEntry, RecordingGuard};
pub use snapshot::{LedgerSnapshot, SnapshotRow};
pub use step_peak::StepPeak;
pub use summary::{FamilyRow, LedgerSummary, UnclaimedRow};

/// Thread-safe store of one device's rows.
///
/// Liveness rides epochs. A dropped [`LedgerEntry`] moves its row to
/// pending-free, stamped with the current epoch. The owner closes an epoch
/// after a submit ([`Ledger::advance_epoch`]) and, once the GPU reports all
/// work submitted so far complete, calls [`Ledger::complete_through`] with the
/// closed epoch. A dropped row therefore leaves at the first completion after
/// its drop, never before.
///
/// A thread that records GPU work and submits it later holds a
/// [`RecordingGuard`] across both. Its drops park until the guard ends,
/// just after its submit, and are stamped then: a completion for an epoch
/// closed elsewhere in between cannot cover the late submit, so it cannot
/// free them.
#[derive(Debug, Default)]
pub struct Ledger {
    state: Mutex<State>,
}

#[derive(Debug, Default)]
struct State {
    epoch: u64,
    /// Rows released while `epoch` is current: no completion covers them yet.
    released_this_epoch: usize,
    next_id: u64,
    live: BTreeMap<u64, Row>,
    pending: Vec<Pending>,
    /// Threads holding a [`RecordingGuard`], with their nesting depth.
    recording: Vec<(ThreadId, u32)>,
    /// Rows dropped on a recording thread: no epoch yet, stamped when the
    /// thread's guard ends.
    parked: Vec<Parked>,
    /// Bytes every row holds, and their peaks since the window baseline.
    held: HeldBytes,
}

#[derive(Debug)]
struct Parked {
    id: u64,
    thread: ThreadId,
    row: Row,
}

#[derive(Debug)]
struct Pending {
    id: u64,
    epoch: u64,
    row: Row,
}

/// The epoch an [`Ledger::advance_epoch`] call closed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClosedEpoch {
    pub epoch: u64,
    /// Whether any row was released during it. Only then does the owner
    /// need a completion for it: an epoch with no releases has nothing to
    /// free, and skipping it keeps a steady-state frame allocation-free.
    pub has_releases: bool,
}

impl Ledger {
    pub fn new() -> Ledger {
        Ledger::default()
    }

    fn state(&self) -> MutexGuard<'_, State> {
        // A panic elsewhere must not turn every later drop into a second
        // panic: the rows stay consistent across any single operation.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Records a resource under the claim open on this thread, or under
    /// [`Claim::UNCLAIMED`] when none is.
    pub fn record(self: &Arc<Self>, allocation: Allocation<'_>) -> LedgerEntry {
        self.record_claimed(current_claim().unwrap_or(Claim::UNCLAIMED), allocation)
    }

    /// Records a resource under an explicit claim, whatever scope is open.
    pub fn record_claimed(
        self: &Arc<Self>,
        claim: Claim,
        allocation: Allocation<'_>,
    ) -> LedgerEntry {
        let row = Row::new(claim, allocation);
        let mut state = self.state();
        let id = state.next_id;
        state.next_id += 1;
        state.held.add(&row);
        state.live.insert(id, row);
        LedgerEntry {
            ledger: Arc::clone(self),
            id,
        }
    }

    /// The claim a live row was recorded (or last re-tagged) under.
    fn claim_of(&self, id: u64) -> Option<Claim> {
        self.state().live.get(&id).map(|row| Claim {
            family: row.family,
            lifetime: row.lifetime,
        })
    }

    /// Moves a live row to `lifetime`: a pool generation that starts retiring
    /// re-tags its rows `retiring`.
    fn retag(&self, id: u64, lifetime: Lifetime) {
        let mut state = self.state();
        let State { live, held, .. } = &mut *state;
        if let Some(row) = live.get_mut(&id) {
            held.retag(row, lifetime);
            row.lifetime = lifetime;
        }
    }

    fn release(&self, id: u64) {
        let mut state = self.state();
        let Some(row) = state.live.remove(&id) else {
            return;
        };
        if !state.recording.is_empty() {
            let thread = thread::current().id();
            if state.recording.iter().any(|(holder, _)| *holder == thread) {
                state.parked.push(Parked { id, thread, row });
                return;
            }
        }
        let epoch = state.epoch;
        state.pending.push(Pending { id, epoch, row });
        state.released_this_epoch += 1;
    }

    /// Opens a recording span on this thread, held until just after the
    /// submit of what it records. Drops on this thread while any span is
    /// open park, and are stamped with the epoch current when the outermost
    /// span ends. Spans nest.
    pub fn recording(self: &Arc<Self>) -> RecordingGuard {
        let thread = thread::current().id();
        let mut state = self.state();
        match state
            .recording
            .iter_mut()
            .find(|(holder, _)| *holder == thread)
        {
            Some((_, depth)) => *depth += 1,
            None => state.recording.push((thread, 1)),
        }
        RecordingGuard {
            ledger: Arc::clone(self),
            thread,
            _not_send: PhantomData,
        }
    }

    fn end_recording(&self, thread: ThreadId) {
        let mut state = self.state();
        let Some(index) = state
            .recording
            .iter()
            .position(|(holder, _)| *holder == thread)
        else {
            return;
        };
        state.recording[index].1 -= 1;
        if state.recording[index].1 > 0 {
            return;
        }
        state.recording.swap_remove(index);
        let epoch = state.epoch;
        let State {
            parked,
            pending,
            released_this_epoch,
            ..
        } = &mut *state;
        let before = pending.len();
        let mut index = 0;
        while index < parked.len() {
            if parked[index].thread == thread {
                let Parked { id, row, .. } = parked.swap_remove(index);
                pending.push(Pending { id, epoch, row });
            } else {
                index += 1;
            }
        }
        *released_this_epoch += pending.len() - before;
    }

    /// The epoch a release made now would be stamped with.
    pub fn current_epoch(&self) -> u64 {
        self.state().epoch
    }

    /// Closes the current epoch and opens the next. Call after a submit;
    /// when the result has releases, arrange for
    /// [`Self::complete_through`]`(closed.epoch)` once all work submitted so
    /// far completes.
    pub fn advance_epoch(&self) -> ClosedEpoch {
        let mut state = self.state();
        let closed = ClosedEpoch {
            epoch: state.epoch,
            has_releases: state.released_this_epoch > 0,
        };
        state.epoch += 1;
        state.released_this_epoch = 0;
        closed
    }

    /// Removes every pending-free row released in `epoch` or earlier: the GPU
    /// work that could still use them has completed. Returns how many left.
    pub fn complete_through(&self, epoch: u64) -> usize {
        let mut state = self.state();
        let State { pending, held, .. } = &mut *state;
        let before = pending.len();
        pending.retain(|pending| {
            let keep = pending.epoch > epoch;
            if !keep {
                held.remove(&pending.row);
            }
            keep
        });
        before - pending.len()
    }

    /// Whether a row released in `epoch` or earlier still waits on the GPU.
    /// A row parked by a recording span has no epoch yet, and is not one.
    pub fn is_pending_through(&self, epoch: u64) -> bool {
        let state = self.state();
        state.pending.iter().any(|pending| pending.epoch <= epoch)
    }

    /// Requested bytes every row holds now, live and pending-free.
    pub fn held_bytes(&self) -> u64 {
        self.state().held.total()
    }

    /// Requested bytes every row under `lifetime` holds now, live and
    /// pending-free: zero once the last of them has left. A running figure,
    /// cheap to poll each frame.
    pub fn lifetime_bytes(&self, lifetime: Lifetime) -> u64 {
        self.state().held.of_lifetime(lifetime)
    }

    /// Requested bytes `family` holds now under `lifetime`, live and
    /// pending-free. Walks every row: not for a frame with nothing to weigh.
    pub fn bytes_of(&self, family: Family, lifetime: Lifetime) -> u64 {
        let state = self.state();
        let rows = state.live.values();
        rows.chain(state.pending.iter().map(|pending| &pending.row))
            .chain(state.parked.iter().map(|parked| &parked.row))
            .filter(|row| row.family == family && row.lifetime == lifetime)
            .map(|row| row.bytes)
            .sum()
    }

    /// Rows released and not yet completed, parked ones included.
    pub fn pending_free_count(&self) -> usize {
        let state = self.state();
        state.pending.len() + state.parked.len()
    }
}

/// Whether a row's resource is still held, or dropped and waiting on GPU work.
/// Rows parked by a recording span read as pending-free.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RowState {
    Live,
    PendingFree,
}
