// A copy of a ledger's rows at one moment, and its totals.
// See: context/lib/rendering_pipeline.md §12 (Memory Accounting)

use std::collections::BTreeMap;

use super::{Ledger, RowState};
use crate::row::{Family, Lifetime, Row};
use crate::total::{Amount, Scope, Source, Total, signed};

impl Ledger {
    /// Every row, live and pending-free, in creation order.
    pub fn snapshot(&self) -> LedgerSnapshot {
        let state = self.state();
        let mut rows: Vec<(u64, SnapshotRow)> = state
            .live
            .iter()
            .map(|(id, row)| {
                (
                    *id,
                    SnapshotRow {
                        row: row.clone(),
                        state: RowState::Live,
                    },
                )
            })
            .chain(state.pending.iter().map(|pending| {
                (
                    pending.id,
                    SnapshotRow {
                        row: pending.row.clone(),
                        state: RowState::PendingFree,
                    },
                )
            }))
            .chain(state.parked.iter().map(|parked| {
                (
                    parked.id,
                    SnapshotRow {
                        row: parked.row.clone(),
                        state: RowState::PendingFree,
                    },
                )
            }))
            .collect();
        let epoch = state.epoch;
        drop(state);
        rows.sort_unstable_by_key(|(id, _)| *id);
        LedgerSnapshot {
            epoch,
            rows: rows.into_iter().map(|(_, row)| row).collect(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SnapshotRow {
    pub row: Row,
    pub state: RowState,
}

/// A copy of a ledger's rows at one moment. Pending-free rows still hold
/// memory, so they count in every total; `pending_free_bytes` names them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LedgerSnapshot {
    pub epoch: u64,
    pub rows: Vec<SnapshotRow>,
}

impl LedgerSnapshot {
    /// Bytes of every row, live and pending-free.
    pub fn bytes(&self) -> u64 {
        self.rows.iter().map(|row| row.row.bytes).sum()
    }

    /// Bytes of rows dropped and waiting on GPU work.
    pub fn pending_free_bytes(&self) -> u64 {
        self.rows
            .iter()
            .filter(|row| row.state == RowState::PendingFree)
            .map(|row| row.row.bytes)
            .sum()
    }

    /// Bytes per family, every family listed in [`Family::ALL`] order, zero
    /// rows included.
    pub fn family_bytes(&self) -> Vec<(Family, u64)> {
        Family::ALL
            .iter()
            .map(|family| {
                let bytes = self
                    .rows
                    .iter()
                    .filter(|row| row.row.family == *family)
                    .map(|row| row.row.bytes)
                    .sum();
                (*family, bytes)
            })
            .collect()
    }

    /// Bytes per lifetime present in the snapshot, in lifetime order.
    pub fn lifetime_bytes(&self) -> Vec<(Lifetime, u64)> {
        let mut totals: BTreeMap<Lifetime, u64> = BTreeMap::new();
        for row in &self.rows {
            *totals.entry(row.row.lifetime).or_default() += row.row.bytes;
        }
        totals.into_iter().collect()
    }

    /// The ledger total: requested bytes, scoped by the caller (the device,
    /// its backend and the build profile).
    pub fn total(&self, scope: Scope) -> Total {
        Total {
            source: Source::Ledger,
            scope,
            amount: Amount::Bytes(signed(self.bytes())),
        }
    }
}
