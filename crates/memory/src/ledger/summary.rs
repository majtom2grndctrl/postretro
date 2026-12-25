// A ledger's rows summed by family and lifetime, with the unclaimed ones listed by label.
// See: context/lib/rendering_pipeline.md §12 (Memory Accounting)

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::{Ledger, RowState};
use crate::peaks::LedgerPeaks;
use crate::pool::HighWaterRead;
use crate::row::{Family, Lifetime, ResourceKind};

impl Ledger {
    /// Rows summed by family and lifetime under one lock, with the
    /// `unclaimed` rows listed by label and the peaks peeked. Copies no row,
    /// so a reader can ask for it on demand.
    pub fn summary(&self) -> LedgerSummary {
        self.summary_with(HighWaterRead::Peek)
    }

    /// [`Self::summary`], the peaks read as `read` asks: only the playback
    /// window snapshot takes a window and moves their baseline.
    pub fn summary_with(&self, read: HighWaterRead) -> LedgerSummary {
        let mut state = self.state();
        let peaks = state.held.read(read);
        let mut groups: BTreeMap<(Family, Lifetime), FamilyRow> = BTreeMap::new();
        let mut unclaimed = Vec::new();
        let rows = state
            .live
            .values()
            .map(|row| (row, RowState::Live))
            .chain(
                state
                    .pending
                    .iter()
                    .map(|pending| (&pending.row, RowState::PendingFree)),
            )
            .chain(
                state
                    .parked
                    .iter()
                    .map(|parked| (&parked.row, RowState::PendingFree)),
            );
        for (row, row_state) in rows {
            let group = groups
                .entry((row.family, row.lifetime))
                .or_insert_with(|| FamilyRow {
                    family: row.family,
                    lifetime: row.lifetime,
                    live_bytes: 0,
                    pending_free_bytes: 0,
                    assumed_bytes: 0,
                    rows: 0,
                });
            match row_state {
                RowState::Live => group.live_bytes += row.bytes,
                RowState::PendingFree => group.pending_free_bytes += row.bytes,
            }
            if row.bytes_assumed {
                group.assumed_bytes += row.bytes;
            }
            group.rows += 1;
            if row.family == Family::Unclaimed {
                unclaimed.push(UnclaimedRow {
                    label: row.label.as_deref().unwrap_or("").to_owned(),
                    kind: row.kind,
                    lifetime: row.lifetime,
                    bytes: row.bytes,
                    state: row_state,
                });
            }
        }
        LedgerSummary {
            epoch: state.epoch,
            families: groups.into_values().collect(),
            unclaimed,
            peaks,
        }
    }
}

/// One family and lifetime's rows, summed: what a memory snapshot reports.
/// Pending-free bytes still hold memory and count in the family's total.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FamilyRow {
    pub family: Family,
    pub lifetime: Lifetime,
    pub live_bytes: u64,
    pub pending_free_bytes: u64,
    /// The share of both whose size rests on a stated assumption.
    pub assumed_bytes: u64,
    pub rows: u64,
}

impl FamilyRow {
    /// Live and pending-free bytes: what the family holds now.
    pub fn bytes(&self) -> u64 {
        self.live_bytes + self.pending_free_bytes
    }
}

/// A resource no family claimed, by its label, so a reader can name the
/// owner that forgot to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnclaimedRow {
    pub label: String,
    pub kind: ResourceKind,
    pub lifetime: Lifetime,
    pub bytes: u64,
    pub state: RowState,
}

/// [`Ledger::summary`]: rows by family and lifetime, in family then
/// lifetime order, the `unclaimed` rows one by one, and the peaks since the
/// window baseline.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LedgerSummary {
    pub epoch: u64,
    pub families: Vec<FamilyRow>,
    pub unclaimed: Vec<UnclaimedRow>,
    pub peaks: LedgerPeaks,
}

impl LedgerSummary {
    /// Every row's bytes, live and pending-free.
    pub fn bytes(&self) -> u64 {
        self.families.iter().map(FamilyRow::bytes).sum()
    }

    pub fn pending_free_bytes(&self) -> u64 {
        self.families.iter().map(|row| row.pending_free_bytes).sum()
    }

    /// Bytes held under `family`, every lifetime.
    pub fn family_bytes(&self, family: Family) -> u64 {
        self.families
            .iter()
            .filter(|row| row.family == family)
            .map(FamilyRow::bytes)
            .sum()
    }

    /// Bytes held under `family` and `lifetime`.
    pub fn bytes_of(&self, family: Family, lifetime: Lifetime) -> u64 {
        self.families
            .iter()
            .filter(|row| row.family == family && row.lifetime == lifetime)
            .map(FamilyRow::bytes)
            .sum()
    }

    /// Bytes held under `lifetime`, every family.
    pub fn lifetime_bytes(&self, lifetime: Lifetime) -> u64 {
        self.families
            .iter()
            .filter(|row| row.lifetime == lifetime)
            .map(FamilyRow::bytes)
            .sum()
    }
}
