// The ledger's peaks: requested bytes held, in total and per family, at their highest since
// the last playback window closed, kept as rows land and leave.
// See: context/lib/rendering_pipeline.md §12 (Memory Accounting)

use serde::{Deserialize, Serialize};

use crate::pool::{HighWaterRead, HighWaterSince};
use crate::row::Family;

const FAMILIES: usize = Family::ALL.len();

/// Bytes the ledger holds (live, pending-free and parked rows) and their
/// peaks since the window baseline. Kept under the ledger's lock: a row's
/// creation raises them, its completion lowers what is held, and nothing
/// allocates.
#[derive(Debug, Default)]
pub(crate) struct HeldBytes {
    total: u64,
    families: [u64; FAMILIES],
    peak_total: u64,
    peak_families: [u64; FAMILIES],
    /// Window takes so far, so a peek can name its baseline.
    takes: u64,
}

impl HeldBytes {
    /// A row of `bytes` under `family` entered the ledger.
    pub(crate) fn add(&mut self, family: Family, bytes: u64) {
        let index = family as usize;
        self.total += bytes;
        self.families[index] += bytes;
        self.peak_total = self.peak_total.max(self.total);
        self.peak_families[index] = self.peak_families[index].max(self.families[index]);
    }

    /// A row of `bytes` under `family` left the ledger: its GPU work completed.
    pub(crate) fn remove(&mut self, family: Family, bytes: u64) {
        self.total -= bytes;
        self.families[family as usize] -= bytes;
    }

    /// Requested bytes every row holds now.
    pub(crate) fn total(&self) -> u64 {
        self.total
    }

    /// The peaks since the baseline, as `read` asks. A window take starts
    /// the next window from what the ledger holds now.
    pub(crate) fn read(&mut self, read: HighWaterRead) -> LedgerPeaks {
        let peaks = LedgerPeaks {
            read,
            since: match self.takes {
                0 => HighWaterSince::Created,
                takes => HighWaterSince::WindowTake { takes },
            },
            total_bytes: self.peak_total.max(self.total),
            families: Family::ALL
                .iter()
                .map(|family| FamilyPeak {
                    family: *family,
                    bytes: self.peak_families[*family as usize]
                        .max(self.families[*family as usize]),
                })
                .filter(|peak| peak.bytes > 0)
                .collect(),
        };
        if read == HighWaterRead::TakeWindow {
            self.peak_total = self.total;
            self.peak_families = self.families;
            self.takes += 1;
        }
        peaks
    }
}

/// The ledger's requested bytes at their highest since the last playback
/// window closed, or since the device was made when none has. A row counts
/// from creation until its GPU work completes, so a pool growth whose old
/// generation retired before the read still shows here.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LedgerPeaks {
    /// `take_window` when this read closed a playback window and started the
    /// next; `peek` for every other reader, which moves no baseline.
    pub read: HighWaterRead,
    /// The baseline these peaks count from: the device's creation, or the
    /// `takes`-th playback memory window, as it stood before this read.
    pub since: HighWaterSince,
    pub total_bytes: u64,
    /// Every family that held bytes since the baseline, in report order.
    pub families: Vec<FamilyPeak>,
}

impl LedgerPeaks {
    /// The peak under `family`; zero when it held nothing since the baseline.
    pub fn family_bytes(&self, family: Family) -> u64 {
        self.families
            .iter()
            .find(|peak| peak.family == family)
            .map_or(0, |peak| peak.bytes)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FamilyPeak {
    pub family: Family,
    pub bytes: u64,
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use crate::claim::scope;
    use crate::ledger::Ledger;
    use crate::row::{Allocation, Lifetime, ResourceKind};

    use super::*;

    fn buffer(bytes: u64, label: &str) -> Allocation<'_> {
        Allocation {
            kind: ResourceKind::Buffer,
            bytes,
            bytes_assumed: false,
            label: Some(label),
        }
    }

    fn sh_buffer(ledger: &Arc<Ledger>, bytes: u64) -> crate::LedgerEntry {
        let _claim = scope(Family::Sh, Lifetime::LevelSet(1));
        ledger.record(buffer(bytes, "sh generation"))
    }

    fn complete(ledger: &Ledger) {
        let closed = ledger.advance_epoch();
        ledger.complete_through(closed.epoch);
    }

    // A pool grows (the new generation beside the old) and the old
    // generation retires and completes inside one window. That
    // window's take still holds active plus retiring, in the ledger total
    // and in the pool's own family; the next window starts from what is held.
    #[test]
    fn window_take_keeps_a_growth_that_retired_inside_the_window() {
        let ledger = Arc::new(Ledger::new());
        let _loose = ledger.record(buffer(100, "loose"));
        let old = sh_buffer(&ledger, 1_000);
        let opened = ledger.summary_with(HighWaterRead::TakeWindow).peaks;
        assert_eq!(
            opened.total_bytes, 1_100,
            "the window opens on what is held"
        );
        assert_eq!(
            opened.since,
            HighWaterSince::Created,
            "nothing took it before"
        );
        let _grown = sh_buffer(&ledger, 3_000);
        old.set_lifetime(Lifetime::Retiring);
        drop(old);
        complete(&ledger);
        let held = ledger.summary();
        assert_eq!(held.bytes(), 3_100, "the old generation left");

        let window = ledger.summary_with(HighWaterRead::TakeWindow).peaks;
        assert_eq!(window.read, HighWaterRead::TakeWindow);
        assert_eq!(
            window.since,
            HighWaterSince::WindowTake { takes: 1 },
            "the window counts from the take that opened it"
        );
        assert_eq!(window.total_bytes, 4_100, "active plus retiring");
        assert_eq!(window.family_bytes(Family::Sh), 4_000);
        assert_eq!(window.family_bytes(Family::Unclaimed), 100);

        let next = ledger.summary_with(HighWaterRead::TakeWindow).peaks;
        assert_eq!(
            next.total_bytes, 3_100,
            "the next window starts from what is held"
        );
        assert_eq!(next.family_bytes(Family::Sh), 3_000);
    }

    // Peeks (live, dev panel, streaming windows) see the peak and move no
    // baseline; the window's take still sees it.
    #[test]
    fn peeks_leave_the_window_baseline() {
        let ledger = Arc::new(Ledger::new());
        ledger.summary_with(HighWaterRead::TakeWindow);
        let old = sh_buffer(&ledger, 2_000);
        let _grown = sh_buffer(&ledger, 5_000);
        drop(old);
        for _ in 0..3 {
            let peek = ledger.summary().peaks;
            assert_eq!(peek.read, HighWaterRead::Peek);
            assert_eq!(peek.total_bytes, 7_000);
            complete(&ledger);
        }
        assert_eq!(ledger.summary().bytes(), 5_000);
        let window = ledger.summary_with(HighWaterRead::TakeWindow).peaks;
        assert_eq!(window.total_bytes, 7_000);
        assert_eq!(window.family_bytes(Family::Sh), 7_000);
    }

    #[test]
    fn held_bytes_track_the_summary_through_parks_and_completions() {
        let ledger = Arc::new(Ledger::new());
        let a = ledger.record(buffer(10, "a"));
        let b = sh_buffer(&ledger, 20);
        let span = ledger.recording();
        drop(a);
        assert_eq!(ledger.held_bytes(), ledger.summary().bytes());
        drop(span);
        drop(b);
        assert_eq!(ledger.held_bytes(), 30);
        complete(&ledger);
        assert_eq!(ledger.held_bytes(), 0);
        assert_eq!(ledger.summary().bytes(), 0);
        let peaks = ledger.summary().peaks;
        assert_eq!(peaks.total_bytes, 30, "nothing took the window");
        assert!(
            peaks.families.iter().all(|peak| peak.bytes > 0),
            "only families that held bytes"
        );
    }
}
