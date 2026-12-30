//! One frame's compose plan: the sampled-row gate, the waiting rows the
//! set's pace takes, and the inputs whose change stales a row.
//! See: context/lib/rendering_pipeline.md §4 (Sampled-row compose)

use std::time::Instant;

use postretro_render_cpu::mesh_instances;

use super::compose_plan::ComposePass;
use super::*;

/// The light and mover state a frame's rows compose from, beside what the
/// passes read off the GPU.
pub(in crate::render) struct ComposeInputs<'a> {
    pub(in crate::render) indirect_active: bool,
    pub(in crate::render) animated_direct_active: bool,
    pub(in crate::render) light_term_mask: LightTermMask,
    pub(in crate::render) promotion_override: DirectShDebugOverride,
    pub(in crate::render) animated_override: AnimatedDirectShDebugOverride,
    pub(in crate::render) promoted_static_weights: &'a [f32],
    pub(in crate::render) promoted_animated_states: &'a [PromotedBakedLightState],
    /// Mover slots whose travel changed since the last planned frame.
    pub(in crate::render) mover_changes: &'a [u32],
}

/// Which rows a frame may plan besides those the pace takes.
#[derive(Clone, Copy)]
struct FrameRows<'a> {
    records_compose: bool,
    force_full_resident: bool,
    gated: &'a [u32],
    /// Row-passes a held set may take; a drawn one reads none.
    held_cap: usize,
}

impl ShResidencyState {
    #[expect(
        clippy::too_many_arguments,
        reason = "compose planning keeps the three passes' exact frame inputs explicit"
    )]
    pub(in crate::render) fn prepare_compose_frame(
        &mut self,
        region_sets: crate::render::ShSampleRegionSets<'_>,
        mesh_frame_plans: Option<&mesh_instances::MeshFramePlans>,
        include_viewmodels: bool,
        fog_draw_all: bool,
        records_compose: bool,
        force_full_resident: bool,
        indirect_active: bool,
        animated_direct_active: bool,
        frame_light_term_mask: LightTermMask,
        promotion_override: DirectShDebugOverride,
        animated_override: AnimatedDirectShDebugOverride,
        promoted_static_weights: &[f32],
        promoted_animated_states: &[PromotedBakedLightState],
        mover_changes: &[u32],
    ) -> Result<(), ShResidencyDrainError> {
        if self.composes_nothing_under_a_clear() {
            return Ok(());
        }
        let started = Instant::now();
        // Scratch buffers leave `self` while borrowed alongside it and return
        // on every path, so an erroring frame keeps their warmed capacity.
        let mut dynamic_regions = std::mem::take(&mut self.compose_input_regions);
        let mut region_rows = std::mem::take(&mut self.compose_region_rows);
        // Cells resolve through the load-time cell index; only regions
        // that move with the frame walk bricks.
        dynamic_regions.clear();
        dynamic_regions.extend_from_slice(region_sets.movers);
        if let Some(plans) = mesh_frame_plans {
            dynamic_regions.extend(
                mesh_instances::planned_forward_sample_bounds(plans, include_viewmodels)
                    .map(|bounds| crate::render::ShSampleRegion::new(bounds.min, bounds.max)),
            );
        }
        let result = self
            .resolve_sample_region_rows(
                sample_region_index::GateInputs {
                    visible_cells: region_sets.visible_cells,
                    fog_cells: region_sets.fog_cells,
                    dynamic_regions: &dynamic_regions,
                    #[cfg(feature = "dev-tools")]
                    probe_bricks: self.probe_overlay_bricks(),
                    fog_draw_all,
                },
                &mut region_rows,
            )
            .and_then(|()| {
                self.plan_compose(
                    FrameRows {
                        records_compose,
                        force_full_resident,
                        gated: &region_rows,
                        held_cap: 0,
                    },
                    &ComposeInputs {
                        indirect_active,
                        animated_direct_active,
                        light_term_mask: frame_light_term_mask,
                        promotion_override,
                        animated_override,
                        promoted_static_weights,
                        promoted_animated_states,
                        mover_changes,
                    },
                )
            });
        self.compose_input_regions = dynamic_regions;
        self.compose_region_rows = region_rows;
        self.finish_compose_plan(started);
        result
    }

    /// Plan a held set's frame: at most `row_passes`, of its waiting rows and
    /// then of those a light's weight left stale. No frame samples it, so a
    /// gate adds nothing, and what a curve, a mover or the light terms stale
    /// stays stale for the first frame that does.
    pub(in crate::render) fn prepare_held_compose(
        &mut self,
        row_passes: usize,
        inputs: &ComposeInputs<'_>,
    ) -> Result<(), ShResidencyDrainError> {
        debug_assert!(self.compose_pace.is_held(), "a drawn set plans its frame");
        if self.composes_nothing_under_a_clear() {
            return Ok(());
        }
        let started = Instant::now();
        let result = self.plan_compose(
            FrameRows {
                records_compose: true,
                force_full_resident: false,
                gated: &[],
                held_cap: row_passes,
            },
            inputs,
        );
        if result.is_err() {
            self.compose_pace.refuse();
        }
        self.finish_compose_plan(started);
        result
    }

    /// A replacement clear composes nothing: its rows are being cleared
    /// under the old session's mirrors, which stay until the fresh ones
    /// swap in, and a probe samples the old session whole or invalid.
    fn composes_nothing_under_a_clear(&mut self) -> bool {
        self.compose_pace.begin_planning();
        let clearing = self.clearing();
        if clearing {
            self.compose_frame_plan = Some(ComposeFramePlan::default());
        }
        clearing
    }

    fn plan_compose(
        &mut self,
        rows: FrameRows<'_>,
        inputs: &ComposeInputs<'_>,
    ) -> Result<(), ShResidencyDrainError> {
        self.prune_nonresident_dirty_rows();
        self.pace_waiting_rows(rows.records_compose, rows.held_cap, rows.gated)?;
        self.mark_taken_rows()?;
        if self.compose_pace.is_held() {
            self.observe_light_weights(
                inputs.promoted_static_weights,
                inputs.promoted_animated_states,
            );
            self.take_reweighed_rows();
        } else {
            self.fill_compose_animated_weights(inputs.promoted_animated_states);
        }

        // Only rows whose row-ref presence changed since the last plan
        // can have changed membership; the planner re-observes just
        // those. The queue holds each row once.
        let mut membership_changes = std::mem::take(&mut self.compose_membership_changes);
        membership_changes.clear();
        membership_changes.extend(
            self.compose_membership_touched
                .rows()
                .iter()
                .map(|&row| (row, self.compose_row_membership(row))),
        );
        self.compose_membership_touched.clear();
        let mut frame_plan = self.compose_frame_plan.take().unwrap_or_default();
        self.compose_planner.plan_frame_into(
            compose_plan::ComposePlannerFrame {
                records_compose: rows.records_compose,
                force_full_resident: rows.force_full_resident,
                gated_rows: rows.gated,
                membership_changes: &membership_changes,
                indirect_active: inputs.indirect_active,
                animated_direct_active: inputs.animated_direct_active,
                effective_static_weights: inputs.promoted_static_weights,
                effective_animated_weights: &self.compose_animated_weights,
                light_rows: &self.direct_light_rows,
                controls: compose_plan::ComposeControlSnapshot {
                    light_term_mask: inputs.light_term_mask,
                    promotion_override: inputs.promotion_override,
                    animated_override: inputs.animated_override,
                },
                mover_changes: inputs.mover_changes,
                mover_rows: &self.mover_channel_rows,
                deferred: self.compose_pace.deferred(),
                pending_only: self.compose_pace.is_held(),
            },
            &mut frame_plan,
        );
        self.compose_frame_plan = Some(frame_plan);
        self.compose_membership_changes = membership_changes;
        Ok(())
    }

    pub(super) fn fill_compose_animated_weights(
        &mut self,
        promoted_animated_states: &[PromotedBakedLightState],
    ) {
        self.compose_animated_weights.clear();
        self.compose_animated_weights
            .extend((0..MAX_ANIMATED_BAKED_LIGHTS).map(|index| {
                1.0 - animated_baked_promotion_weight(index, promoted_animated_states.get(index))
            }));
    }

    /// Mark the waiting rows this frame takes as planned work, in every pass
    /// that has them, with the writers their tiles need.
    fn mark_taken_rows(&mut self) -> Result<(), ShResidencyDrainError> {
        let mut rows = std::mem::take(&mut self.compose_residency_rows);
        let marked = self.mark_taken_rows_into(&mut rows);
        self.compose_residency_rows = rows;
        marked
    }

    fn mark_taken_rows_into(&mut self, rows: &mut Vec<u32>) -> Result<(), ShResidencyDrainError> {
        self.close_residency_rows_over_scaled_writers(
            self.indirect_dirty_rows
                .iter()
                .copied()
                .filter(|&row| self.compose_pace.takes(row)),
            |row| self.indirect_resident_rows.contains(&row),
            rows,
        )?;
        self.compose_pace.count_residency_rows(rows.len());
        self.compose_planner
            .mark_residency_rows(ComposePass::Indirect, rows.iter().copied());

        // A level whose id-35 base has no id-41/id-45 data never
        // dispatches the direct passes; it holds no direct dirty rows.
        if !self.direct_compose_required {
            return Ok(());
        }
        self.close_residency_rows_over_scaled_writers(
            self.direct_promotion_dirty_rows
                .iter()
                .chain(&self.direct_animated_dirty_rows)
                .copied()
                .filter(|&row| self.compose_pace.takes(row)),
            |row| self.direct_compose_resident(row),
            rows,
        )?;
        self.compose_planner
            .mark_residency_rows(ComposePass::StaticDirect, rows.iter().copied());
        self.compose_pace.count_residency_rows(rows.len());
        if self.animated_direct_compose_required {
            self.compose_planner
                .mark_residency_rows(ComposePass::AnimatedDirect, rows.iter().copied());
            self.compose_pace.count_residency_rows(rows.len());
        }
        Ok(())
    }

    /// Lag counts are O(1) planner state, so an erroring frame still
    /// reports the rows it leaves lagging. A successful dispatch replaces
    /// these with its own counters.
    fn finish_compose_plan(&mut self, started: Instant) {
        let lag = |pass| lag_diagnostics(self.compose_planner.lagging_rows(pass));
        self.indirect_compose_diagnostics = lag(ComposePass::Indirect);
        self.static_direct_compose_diagnostics = lag(ComposePass::StaticDirect);
        self.animated_direct_compose_diagnostics = lag(ComposePass::AnimatedDirect);
        self.compose_planning_cpu_micros =
            u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX);
    }

    /// O(dirty rows): each membership check is a bitset or map lookup.
    pub(super) fn prune_nonresident_dirty_rows(&mut self) {
        let indirect_resident_rows = &self.indirect_resident_rows;
        self.indirect_dirty_rows
            .retain(|row| indirect_resident_rows.contains(row));
        let mut dirty = std::mem::take(&mut self.direct_promotion_dirty_rows);
        dirty.retain(|&row| self.direct_compose_resident(row));
        self.direct_promotion_dirty_rows = dirty;
        let mut dirty = std::mem::take(&mut self.direct_animated_dirty_rows);
        dirty.retain(|&row| {
            self.animated_direct_compose_required && self.direct_compose_resident(row)
        });
        self.direct_animated_dirty_rows = dirty;
        let indirect_delta_row_refs = &self.indirect_delta_row_refs;
        let direct_promotion_row_refs = &self.direct_promotion_row_refs;
        let direct_animated_row_refs = &self.direct_animated_row_refs;
        self.dirty_rows.retain(|&(section, row)| match section {
            INDIRECT_DELTA_ID => indirect_delta_row_refs.contains_key(&row),
            DIRECT_DELTA_ID => direct_promotion_row_refs.contains_key(&row),
            ANIMATED_DIRECT_DELTA_ID => direct_animated_row_refs.contains_key(&row),
            _ => true,
        });
    }
}

fn lag_diagnostics(remaining_lag: usize) -> ShComposePassDiagnostics {
    ShComposePassDiagnostics {
        resident_rows_still_lagging: u64::try_from(remaining_lag).unwrap_or(u64::MAX),
        ..ShComposePassDiagnostics::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_dispatch_diagnostics_preserve_resident_lag() {
        assert_eq!(
            lag_diagnostics(3),
            ShComposePassDiagnostics {
                resident_rows_still_lagging: 3,
                ..ShComposePassDiagnostics::default()
            }
        );
    }
}
