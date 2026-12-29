// The highest total a ledger holds over one step of a caller's, from its opening to its close.
// See: context/lib/rendering_pipeline.md §12 (Memory Accounting)

use std::sync::Arc;

use super::Ledger;

/// One open step's peak: the most requested bytes the ledger held at once
/// since [`Ledger::open_step_peak`]. Steps may overlap, and none moves the
/// playback window's baseline. Dropping it closes the step.
#[derive(Debug)]
#[must_use = "a step's peak is read until its guard drops"]
pub struct StepPeak {
    ledger: Arc<Ledger>,
    id: u64,
}

impl Ledger {
    /// Open a step at what the ledger holds now. Rows created on any thread
    /// raise its peak, each by one comparison under the lock a creation
    /// already takes.
    pub fn open_step_peak(self: &Arc<Self>) -> StepPeak {
        StepPeak {
            ledger: Arc::clone(self),
            id: self.state().held.open_step(),
        }
    }
}

impl StepPeak {
    /// The highest held total since the step opened, pending-free rows
    /// included.
    pub fn bytes(&self) -> u64 {
        self.ledger.state().held.step_peak(self.id)
    }

    /// End the step: its peak.
    pub fn close(self) -> u64 {
        self.bytes()
    }
}

impl Drop for StepPeak {
    fn drop(&mut self) {
        self.ledger.state().held.close_step(self.id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::claim::scope;
    use crate::ledger::LedgerEntry;
    use crate::pool::HighWaterRead;
    use crate::row::{Allocation, Family, Lifetime, ResourceKind};

    const SET: Lifetime = Lifetime::LevelSet(1);

    fn pool(ledger: &Arc<Ledger>, bytes: u64) -> LedgerEntry {
        let _claim = scope(Family::Sh, SET);
        ledger.record(Allocation {
            kind: ResourceKind::Texture,
            bytes,
            bytes_assumed: false,
            label: Some("pool"),
        })
    }

    fn complete(ledger: &Ledger) {
        let closed = ledger.advance_epoch();
        ledger.complete_through(closed.epoch);
    }

    /// Replace `old` with a pool of `bytes`, and let the old one leave.
    fn replace(ledger: &Arc<Ledger>, old: LedgerEntry, bytes: u64) -> LedgerEntry {
        let new = pool(ledger, bytes);
        old.set_lifetime(Lifetime::Retiring);
        drop(old);
        complete(ledger);
        new
    }

    #[test]
    fn a_step_peak_covers_the_old_and_new_pool_and_the_next_step_starts_from_what_is_held() {
        let ledger = Arc::new(Ledger::new());
        let full = pool(&ledger, 1_000);
        let shrink = ledger.open_step_peak();
        assert_eq!(shrink.bytes(), 1_000, "it opens on what is held");
        let small = replace(&ledger, full, 400);
        assert_eq!(ledger.held_bytes(), 400, "the old pool left");
        assert_eq!(shrink.close(), 1_400, "both pools at once");

        let regrow = ledger.open_step_peak();
        assert_eq!(regrow.bytes(), 400, "the last step's peak is gone");
        let _grown = replace(&ledger, small, 600);
        assert_eq!(regrow.close(), 1_000);
    }

    // A wait's step can stay open over another's, and a playback window's
    // take belongs to the window alone.
    #[test]
    fn overlapping_steps_and_window_takes_leave_each_others_peaks() {
        let ledger = Arc::new(Ledger::new());
        let outer = ledger.open_step_peak();
        let first = pool(&ledger, 500);
        let inner = ledger.open_step_peak();
        drop(first);
        complete(&ledger);
        ledger.summary_with(HighWaterRead::TakeWindow);
        let _second = pool(&ledger, 300);
        assert_eq!(inner.close(), 500, "the inner step opened at 500");
        assert_eq!(outer.close(), 500);
        assert_eq!(ledger.open_step_peak().bytes(), 300);
        assert_eq!(ledger.summary().peaks.total_bytes, 300);
    }
}
