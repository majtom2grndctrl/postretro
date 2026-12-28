// Memory ledger mechanism: rows, the thread-safe store, work-done epochs, claims, host rows,
// totals and the snapshot every reader renders.
// See: context/lib/rendering_pipeline.md §12 (Memory Accounting)

//! The renderer owns one [`Ledger`] per device and records every buffer,
//! texture and query set it creates. A [`LedgerEntry`] stands for one
//! resource: dropping it moves the row to pending-free, stamped with the
//! ledger's current epoch, and the row leaves only when the owner reports
//! that epoch's GPU work complete ([`Ledger::complete_through`]). A drop
//! inside a [`RecordingGuard`] span ([`Ledger::recording`]) parks until the
//! span ends, so a resource dropped while its commands are still being
//! recorded is stamped with the epoch they are submitted in, not an earlier
//! one that completes first.
//!
//! A row takes its family and lifetime from the innermost [`scope`] open on
//! the creating thread; with none open it reads in [`Family::Unclaimed`], so
//! a forgotten owner shows as a row, never as a smaller total.
//!
//! Host memory comes from its owners as [`HostRow`]s, which any crate can
//! make; host memory is the process's, so every row is read process-wide
//! ([`host_readings`]), not per device. A [`MemorySnapshot`] gathers rows, host rows, derived rows and
//! independent totals; every [`Total`] names its [`Source`] and [`Scope`],
//! and an absent figure is [`Amount::Unavailable`] with a reason, never zero.

mod claim;
#[cfg(test)]
mod gate_tests;
mod host;
mod ledger;
mod peaks;
mod pool;
mod row;
mod snapshot;
mod total;

pub use claim::{ClaimGuard, current_claim, family, lifetime, scope, scope_claim};
pub use host::{HostReading, HostRow, HostRowWatch, host_readings};
pub use ledger::{
    ClosedEpoch, FamilyRow, Ledger, LedgerEntry, LedgerSnapshot, LedgerSummary, RecordingGuard,
    RowState, SnapshotRow, StepPeak, UnclaimedRow,
};
pub use peaks::{FamilyPeak, LedgerPeaks};
pub use pool::{
    FREE_RUNS_LISTED, FreeRun, FreeRuns, HighWater, HighWaterRead, HighWaterSince, LayerRoom, Pool,
    PoolId, PoolPart, PoolRoom, PoolRow, RATIO_FIELD_WORDS, SOURCE_FIGURE_FIELD_WORDS,
    field_names_word,
};
pub use row::{Allocation, Claim, Family, Lifetime, ResourceKind, Row};
pub use snapshot::{
    GapTreatment, MemorySnapshot, NAMED_GAPS, NamedGap, OTHER_WGPU_DEVICES, SnapshotParts,
    SwapchainRow, Unattributed, unattributed,
};
pub use total::{Amount, BuildProfile, Extent, Scope, Source, Total};
