// Memory ledger mechanism: rows, the thread-safe store, work-done epochs, claims and totals.
// See: context/lib/rendering_pipeline.md §12 (Memory Accounting)

//! The renderer owns one [`Ledger`] per device and records every buffer,
//! texture and query set it creates. A [`LedgerEntry`] stands for one
//! resource: dropping it moves the row to pending-free, stamped with the
//! ledger's current epoch, and the row leaves only when the owner reports
//! that epoch's GPU work complete ([`Ledger::complete_through`]).
//!
//! A row takes its family and lifetime from the innermost [`scope`] open on
//! the creating thread; with none open it reads in [`Family::Unclaimed`], so
//! a forgotten owner shows as a row, never as a smaller total.
//!
//! Every [`Total`] names its [`Source`] and [`Scope`]; an absent figure is
//! [`Amount::Unavailable`] with a reason, never zero.

mod claim;
mod ledger;
mod row;
mod total;

pub use claim::{ClaimGuard, current_claim, scope};
pub use ledger::{
    ClosedEpoch, Ledger, LedgerEntry, LedgerSnapshot, RecordingGuard, RowState, SnapshotRow,
};
pub use row::{Allocation, Claim, Family, Lifetime, ResourceKind, Row};
pub use total::{Amount, BuildProfile, Extent, Scope, Source, Total};
