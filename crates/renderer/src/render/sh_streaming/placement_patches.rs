//! A placement's writes: each probe patch rewritten and referenced, then
//! each sparse row referenced and allocated, a record at a time under the
//! drain's placement limit and under the open placement's journal.
//! See: context/lib/rendering_pipeline.md §4 (Bounded SH pool, Write stream)

use super::drain_limits::LimitedStep;
use super::patches::probe_patch_bytes;
use super::placement::OpenPlacement;
use super::placement_split::PlacementStep;
use super::*;

impl ShResidencyState {
    /// Rewrite and reference every probe the chunk names. Each word is fully
    /// determined by id-34 metadata and its node's live slot, so a word
    /// another cluster already wrote stays as it is.
    pub(super) fn place_patches(
        &mut self,
        open: &mut OpenPlacement,
        prepared: &PreparedShCluster,
    ) -> Result<bool, ShResidencyDrainError> {
        if !open.has_dense_payload {
            return Ok(true);
        }
        let cluster_id = open.cluster_id;
        let bytes = probe_patch_bytes(cluster_id, &prepared.chunk)?;
        let patches = bytes.len() / 16;
        if open.patch == 0 {
            self.meter.placement.start_patch_runs();
        }
        while open.patch < patches {
            if !self.budget.may_continue_cheap(LimitedStep::Placement) {
                return Ok(false);
            }
            let offset = open.patch * 16;
            open.patch += 1;
            self.budget.work.place_patches += 1;
            self.budget.record(LimitedStep::Placement);
            self.place_one_patch(open, cluster_id, bytes, offset)?;
        }
        self.meter.placement.step(PlacementStep::PatchRows);
        // Row refs and dirty rows follow stored words, not references: a
        // shared word changes nothing compose reads.
        let dense_rows = open
            .patches
            .first_written
            .iter()
            .map(|&dense| self.affinity_row_for_dense(dense))
            .collect::<Result<Vec<_>, _>>()?;
        let rows = row_counts(dense_rows);
        self.meter.placement.count_affinity_rows(rows.len());
        for (row, count) in rows {
            self.journal_insert_row(&mut open.journal, RowSet::IndirectDirty, row);
            self.journal_add_row_refs(&mut open.journal, RowRefTable::IndirectBase, row, count)?;
            if self.direct_required {
                // An id-35 base without id-41/id-45 is sampled directly: no
                // direct pass will ever consume these dirty rows.
                if self.direct_compose_required {
                    self.journal_insert_row(&mut open.journal, RowSet::DirectPromotionDirty, row);
                    self.journal_insert_row(&mut open.journal, RowSet::DirectAnimatedDirty, row);
                }
                self.journal_add_row_refs(&mut open.journal, RowRefTable::DirectBase, row, count)?;
            }
        }
        Ok(true)
    }

    fn place_one_patch(
        &mut self,
        open: &mut OpenPlacement,
        cluster_id: u32,
        bytes: &[u8],
        offset: usize,
    ) -> Result<(), ShResidencyDrainError> {
        let dense = u32_at(bytes, offset).ok_or(malformed(cluster_id, "truncated probe patch"))?;
        let word =
            u32_at(bytes, offset + 4).ok_or(malformed(cluster_id, "truncated probe word"))?;
        let mean_distance = bytes
            .get(offset + 8..offset + 10)
            .map(|value| u16::from_le_bytes(value.try_into().expect("two-byte slice")))
            .ok_or(malformed(cluster_id, "truncated probe mean distance"))?;
        let mean_sq_distance = bytes
            .get(offset + 10..offset + 12)
            .map(|value| u16::from_le_bytes(value.try_into().expect("two-byte slice")))
            .ok_or(malformed(
                cluster_id,
                "truncated probe mean-square distance",
            ))?;
        let Some(node) = self.dense_node.get(dense as usize).copied().flatten() else {
            return Err(malformed(cluster_id, "patch names an invalid dense probe"));
        };
        if word & PROBE_INDIRECTION_VALID_BIT == 0
            || word & PROBE_INDIRECTION_LEVEL_MASK != u32::from(node.level)
            || (word & PROBE_INDIRECTION_SCALE_MASK) >> PROBE_INDIRECTION_SCALE_SHIFT
                != u32::from(node.scale)
        {
            return Err(malformed(
                cluster_id,
                "probe patch flags disagree with retained id-34 node metadata",
            ));
        }
        // Consecutive patches mostly share a node, so reuse the last node's
        // live range instead of searching the node map once per probe.
        let slot = match open.patch_slot {
            Some((cached, slot)) if cached == node => slot,
            _ => {
                let slot = self
                    .node_slots
                    .get(&node)
                    .copied()
                    .ok_or(malformed(cluster_id, "stored node slot was not allocated"))?;
                open.patch_slot = Some((node, slot));
                slot
            }
        };
        let local_slot = self
            .dense_node_local_slot
            .get(dense as usize)
            .copied()
            .flatten()
            .ok_or(malformed(
                cluster_id,
                "dense probe lacks a node-local stored rank",
            ))?;
        let wire_rank = word >> PROBE_INDIRECTION_SLOT_SHIFT;
        if wire_rank < local_slot {
            return Err(malformed(
                cluster_id,
                "probe patch rank precedes its node-local stored rank",
            ));
        }
        if local_slot >= slot.len {
            return Err(malformed(
                cluster_id,
                "node-local stored rank exceeds live slot range",
            ));
        }
        self.meter
            .placement
            .count_patch(dense, node, wire_rank - local_slot);
        let slot = slot
            .start
            .checked_add(local_slot)
            .ok_or(ShResidencyDrainError::SlotOverflow)?;
        let rewritten = rewrite_slot(word, slot)?;
        if self.journal_reference_word(&mut open.journal, dense)? {
            self.journal_compose_word(&mut open.journal, dense, rewritten)?;
            open.patches.first_written.push(dense);
        } else {
            debug_assert_eq!(
                self.compose_words[dense as usize], rewritten,
                "a shared probe word follows its node's live slot"
            );
        }
        open.patches.probes.push(InstalledProbe {
            dense,
            mean_distance,
            mean_sq_distance,
        });
        Ok(())
    }

    /// Reference every row and allocate the ones this install writes first,
    /// each checked against the pools as they will stand.
    pub(super) fn place_sparse_rows(
        &mut self,
        open: &mut OpenPlacement,
        prepared: &PreparedShCluster,
    ) -> Result<bool, ShResidencyDrainError> {
        let cluster_id = open.cluster_id;
        while open.row < open.rows.len() {
            // Two marks a row: the budget reads the clock per row already,
            // and the rows a drain takes are few (`DrainCeilings`).
            self.meter.placement.step(PlacementStep::SparseAllocate);
            if !self.budget.may_continue(LimitedStep::Placement) {
                return Ok(false);
            }
            self.budget.work.place_rows += 1;
            self.budget.record(LimitedStep::Placement);
            let (section_id, payload) = open.rows[open.row].clone();
            open.row += 1;
            self.meter.placement.count_sparse_row(payload.entry_count);
            let Some(plan) =
                self.allocate_sparse_row(&mut open.journal, cluster_id, section_id, payload)?
            else {
                continue;
            };
            self.meter.placement.step(PlacementStep::SparseValidate);
            self.validate_planned_row(prepared, &plan)?;
            open.sparse_plan.push(plan);
        }
        Ok(true)
    }
}
