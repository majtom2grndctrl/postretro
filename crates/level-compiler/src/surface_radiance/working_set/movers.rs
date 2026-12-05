// The mover probe channel priced into the SH base working-set gate's phases.
// See: context/lib/build_pipeline.md §Compiler pipeline

use super::{ShBaseWorkingSetGateError, ShBaseWorkingSetProjection, sum};
use crate::mover_probe_channel::MoverChannelCost;

/// The SH sections alive beside the mover channel's direct half, priced
/// before any ray: the delta bakes' dense bound, id 35 from the probe grid
/// and the entity-shadow selection.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct DirectWindow {
    /// Ids 27, 41 and 45 at the SH-delta gate's dense bound, never their
    /// post-drop payload cap: they are still dense there.
    pub(crate) dense_delta_bytes: u64,
    /// Id 35 at its bound from the probe grid, and its `--sh-analyze`
    /// clone, held for every bake with a static light.
    pub(crate) direct_volume_bytes: u64,
    /// The entity-shadow light selection.
    pub(crate) entity_shadow_bytes: u64,
    /// The delta sections' per-cell vectors (CSR offsets, levels, valid
    /// masks) and light lists, in each copy the window holds (the copy
    /// chain less its base-copy share): they scale with the grid, not the
    /// payload.
    pub(crate) delta_metadata_bytes: u64,
}

impl ShBaseWorkingSetProjection {
    /// Price the mover probe channel into every phase it outlives: the posed
    /// scenes and the posed solids whole from the gate on; the summed bounce one kept for the posed
    /// bakes and id 34's later bounces kept for them from the sum on; the
    /// blocks at the cap in every phase from the mover bake to the id-34
    /// entry's write; its bake; and its direct window, beside `window`'s
    /// sections. Movers finish one at a time, so one mover's states are
    /// priced, never every mover's. The peak is re-taken. Every term the cap
    /// feeds is checked: `--mover-payload-max-size` reaches it directly, so
    /// a cap too large to price refuses by name.
    pub(crate) fn price_movers(
        &mut self,
        cost: &MoverChannelCost,
        window: &DirectWindow,
    ) -> Result<(), ShBaseWorkingSetGateError> {
        if *cost == MoverChannelCost::default() {
            return Ok(());
        }
        #[cfg(test)]
        {
            self.mover_cost = cost.clone();
            self.direct_window = window.clone();
        }
        self.mover_payload_cap = cost.payload_cap;
        let overflow = |calculation| ShBaseWorkingSetGateError::ArithmeticOverflow { calculation };
        let times = |factor: u64, bytes: u64, calculation| {
            factor
                .checked_mul(bytes)
                .ok_or_else(|| overflow(calculation))
        };
        let patch_count = self.patch_count;
        // The posed scenes, and the posed solids whole beside them: the
        // scenes' share counts only the solids' geometry.
        let scenes = sum(
            "mover scenes projection",
            &[cost.scene_bytes, cost.solid_bytes],
        )?;
        let blocks = cost.payload_cap;
        let kept = cost.kept_later_bytes(patch_count);
        let bounce_one = if cost.radiance_movers > 0 {
            self.sum_bytes
        } else {
            0
        };
        let held = scenes + bounce_one + kept;
        self.gate_phase_bytes += scenes;
        self.layer_phase_bytes += scenes;
        self.sum_phase_bytes += scenes + bounce_one;
        self.bounce_phase_bytes += held;
        self.gather_phase_bytes += held;
        // Cold, the volume's entry is written after the movers finish.
        self.volume_entry_phase_bytes = sum(
            "mover id-34 entry projection",
            &[self.volume_entry_phase_bytes, scenes, blocks],
        )?;
        let patch_cache = self.patch_set_bytes + self.resident_bytes;
        // Held from the first slot to the last, beside every pose's bake and
        // every mover's finish: the blocks joined so far and the loop's own
        // buffers.
        let resident = sum(
            "mover bake resident projection",
            &[
                patch_cache,
                self.reach_index_bytes,
                self.section_bytes,
                scenes,
                blocks,
                cost.loop_bytes(),
            ],
        )?;
        // One pose baking: cold beside the patch cache's radiance.
        let pose = sum(
            "mover pose projection",
            &[
                resident,
                bounce_one,
                kept,
                cost.pose_bytes(patch_count, self.light_reach_total),
            ],
        )?;
        // One mover finishing: its states and their skipped copy, encoding
        // into the blocks.
        let finish = sum(
            "mover finish projection",
            &[
                resident,
                bounce_one,
                kept,
                cost.states_bytes(),
                cost.finish_bytes(),
            ],
        )?;
        let cold = sum("mover cold projection", &[pose.max(finish), self.sum_bytes])?;
        // Warm, a slot whose read-back fails builds what its pose reads, its
        // other poses read back and everything the loop holds beside it:
        // the layers resolving or summing, with the slot's own reach index
        // beside the layers', then id 34's later bounces gathered or read
        // from their memo beside bounce one.
        let raw = cost.raw_mover_bytes();
        let resolve = sum(
            "mover read-back resolve projection",
            &[
                self.layer_phase_bytes.max(self.sum_phase_bytes),
                self.reach_index_bytes,
                self.section_bytes,
                blocks,
                cost.loop_bytes(),
                raw,
            ],
        )?;
        let warm_tail = sum(
            "mover read-back later bounce projection",
            &[
                resident,
                bounce_one,
                kept,
                self.bounce_buffer_bytes.max(kept),
                raw,
            ],
        )?;
        self.mover_bounce_phase_bytes = cold.max(resolve).max(warm_tail);
        // After the SH delta and direct-SH stages: id 34 and its analysis
        // clone, id 35 and its clone, the dense deltas, the entity-shadow
        // selection, the posed solids and the direct half's affinity cells;
        // the blocks, the id-57 section the
        // blocks assemble into and the copy they assemble from, each at the
        // cap; and the direct entries at their bound in the bake, in the
        // record parts the section assembles from and in the section.
        self.mover_direct_phase_bytes = sum(
            "mover direct window projection",
            &[
                self.resident_bytes,
                times(2, self.section_bytes, "mover direct id-34 projection")?,
                window.direct_volume_bytes,
                window.dense_delta_bytes,
                window.delta_metadata_bytes,
                window.entity_shadow_bytes,
                cost.solid_bytes,
                cost.affinity_cells * size_of::<u64>() as u64,
                times(3, blocks, "mover direct blocks projection")?,
                times(
                    3,
                    cost.direct_entry_bytes,
                    "mover direct entries projection",
                )?,
            ],
        )?;
        self.estimated_peak_bytes = [
            self.gate_phase_bytes,
            self.layer_phase_bytes,
            self.sum_phase_bytes,
            self.bounce_phase_bytes,
            self.gather_phase_bytes,
            self.volume_entry_phase_bytes,
            self.mover_bounce_phase_bytes,
            self.mover_direct_phase_bytes,
        ]
        .into_iter()
        .max()
        .expect("eight phases");
        Ok(())
    }

    /// What the mover channel carries through the SH delta and direct-SH
    /// stages, for the SH-delta gate's projection: the blocks at the cap,
    /// the posed solids, and id 34 (with id 59) and its analysis clone.
    /// Zero with no mover; a cap too large to price refuses by name.
    pub(crate) fn carried_bytes(
        &self,
        cost: &MoverChannelCost,
    ) -> Result<u64, ShBaseWorkingSetGateError> {
        if *cost == MoverChannelCost::default() {
            return Ok(0);
        }
        sum(
            "mover carried projection",
            &[
                cost.payload_cap,
                cost.solid_bytes,
                self.section_bytes,
                self.section_bytes,
            ],
        )
    }
}
