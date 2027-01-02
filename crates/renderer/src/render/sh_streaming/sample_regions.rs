//! GPU-free world-region to resident affinity-row planning.
//!
//! The per-frame gate reads the load-time caches in `sample_region_index`.
//! The brick-walking `resolve_regions` remains as the test oracle those
//! caches must reproduce exactly. The region and row helpers live in
//! render-cpu with the residency plan.

#[cfg(test)]
use postretro_render_cpu::sh_residency::{SAMPLE_REGION_DILATION_CELLS, clamp_probe};
#[cfg(test)]
pub(super) use postretro_render_cpu::sh_residency::{SampleRegionGrid, scaled_writer_row};
pub(super) use postretro_render_cpu::sh_residency::{
    affinity_row, brick_rows_in, region_brick_bounds,
};

use super::sample_region_index::GateInputs;
use super::*;
#[cfg(test)]
use crate::render::ShSampleRegion;

impl ShResidencyState {
    /// Resolve this frame's gate inputs against current, post-drain
    /// residency. The caller owns `rows`, retaining its allocation across
    /// warm frames; the row order is unspecified.
    pub(super) fn resolve_sample_region_rows(
        &mut self,
        inputs: GateInputs<'_>,
        rows: &mut Vec<u32>,
    ) -> Result<(), ShResidencyDrainError> {
        self.sample_region_index.resolve(
            inputs,
            [
                &self.indirect_resident_rows,
                &self.direct_promotion_resident_rows,
                &self.direct_animated_resident_rows,
            ],
            rows,
        )
    }

    /// Close install, slot-reuse, partial-eviction, and eviction work over the
    /// canonical writer of any scaled node touched by the changed rows.
    pub(super) fn close_residency_rows_over_scaled_writers(
        &self,
        changed_rows: impl IntoIterator<Item = u32>,
        is_resident: impl Fn(u32) -> bool,
        rows: &mut Vec<u32>,
    ) -> Result<(), ShResidencyDrainError> {
        rows.clear();
        for row in changed_rows {
            if is_resident(row) {
                rows.push(row);
            }
            if let Some(writer) = self.sample_region_index.writer_row(row)?
                && is_resident(writer)
            {
                rows.push(writer);
            }
        }
        rows.sort_unstable();
        rows.dedup();
        Ok(())
    }
}

/// Test oracle: the brick-walking gate the load-time caches replaced.
#[cfg(test)]
pub(super) fn resolve_regions(
    grid: SampleRegionGrid<'_>,
    regions: &[ShSampleRegion],
    fog_draw_all: bool,
    resident_row_sets: &[&BTreeSet<u32>],
    rows: &mut Vec<u32>,
) -> Result<(), ShResidencyDrainError> {
    rows.clear();
    if fog_draw_all {
        rows.extend(
            resident_row_sets
                .iter()
                .flat_map(|resident_rows| resident_rows.iter().copied()),
        );
    } else {
        for region in regions {
            append_region_rows(&grid, *region, resident_row_sets, rows)?;
        }
        rows.sort_unstable();
        rows.dedup();
    }

    // Do not recursively close writer rows: each sampled row adds at most one.
    let sampled_len = rows.len();
    for index in 0..sampled_len {
        if let Some(writer) = scaled_writer_row(&grid, rows[index])?
            && resident_row_sets
                .iter()
                .any(|resident_rows| resident_rows.contains(&writer))
        {
            rows.push(writer);
        }
    }
    rows.sort_unstable();
    rows.dedup();
    Ok(())
}

#[cfg(test)]
fn append_region_rows(
    grid: &SampleRegionGrid<'_>,
    region: ShSampleRegion,
    resident_row_sets: &[&BTreeSet<u32>],
    rows: &mut Vec<u32>,
) -> Result<(), ShResidencyDrainError> {
    if grid.dimensions.contains(&0)
        || grid
            .cell_size
            .iter()
            .any(|spacing| !spacing.is_finite() || *spacing <= 0.0)
        || !region.min.is_finite()
        || !region.max.is_finite()
    {
        return Ok(());
    }

    let min = region.min.min(region.max);
    let max = region.min.max(region.max);
    let origin = glam::Vec3::from_array(grid.origin);
    let spacing = glam::Vec3::from_array(grid.cell_size);
    let dilation = spacing * SAMPLE_REGION_DILATION_CELLS;
    let normalized_min = (min - dilation - origin) / spacing;
    let normalized_max = (max + dilation - origin) / spacing;
    let grid_max = grid.dimensions.map(|dimension| dimension.saturating_sub(1));
    let first = [
        clamp_probe(normalized_min.x.floor(), grid_max[0]),
        clamp_probe(normalized_min.y.floor(), grid_max[1]),
        clamp_probe(normalized_min.z.floor(), grid_max[2]),
    ];
    // `floor + 1` includes the high trilinear corner on a probe plane.
    let last = [
        clamp_probe(normalized_max.x.floor() + 1.0, grid_max[0]),
        clamp_probe(normalized_max.y.floor() + 1.0, grid_max[1]),
        clamp_probe(normalized_max.z.floor() + 1.0, grid_max[2]),
    ];

    for brick_z in first[2] / 4..=last[2] / 4 {
        for brick_y in first[1] / 4..=last[1] / 4 {
            for brick_x in first[0] / 4..=last[0] / 4 {
                let row = affinity_row([brick_x, brick_y, brick_z], grid.dimensions)?;
                if resident_row_sets
                    .iter()
                    .any(|resident_rows| resident_rows.contains(&row))
                {
                    rows.push(row);
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn grid<'a>(nodes: &'a [Option<StoredNode>]) -> SampleRegionGrid<'a> {
        SampleRegionGrid {
            origin: [0.0; 3],
            cell_size: [1.0; 3],
            dimensions: [16, 4, 4],
            dense_nodes: nodes,
        }
    }

    #[test]
    fn region_dilation_matches_sampler_footprint() {
        let nodes = vec![None; 16 * 4 * 4];
        let resident = BTreeSet::from([0, 1, 2, 3]);
        let mut rows = Vec::new();
        resolve_regions(
            grid(&nodes),
            &[ShSampleRegion::new(
                glam::Vec3::new(4.91, 1.0, 1.0),
                glam::Vec3::new(4.91, 1.0, 1.0),
            )],
            false,
            &[&resident],
            &mut rows,
        )
        .unwrap();
        assert!(rows.contains(&0));

        resolve_regions(
            grid(&nodes),
            &[ShSampleRegion::new(
                glam::Vec3::new(5.11, 1.0, 1.0),
                glam::Vec3::new(5.11, 1.0, 1.0),
            )],
            false,
            &[&resident],
            &mut rows,
        )
        .unwrap();
        assert!(!rows.contains(&0));
    }

    #[test]
    fn scaled_node_gate_adds_single_writer_row() {
        let scaled = StoredNode {
            brick_origin: [0, 0, 0],
            scale: 1,
            level: 1,
        };
        let mut nodes = vec![None; 16 * 4 * 4];
        for z in 0..4 {
            for y in 0..4 {
                for x in 4..8 {
                    nodes[(x + y * 16 + z * 64) as usize] = Some(scaled);
                }
            }
        }
        let resident = BTreeSet::from([0, 1]);
        let mut rows = Vec::new();
        resolve_regions(
            grid(&nodes),
            &[ShSampleRegion::new(
                glam::Vec3::new(6.0, 1.0, 1.0),
                glam::Vec3::new(6.0, 1.0, 1.0),
            )],
            false,
            &[&resident],
            &mut rows,
        )
        .unwrap();
        assert_eq!(rows, vec![0, 1]);
    }

    proptest! {
        #[test]
        fn scaled_node_gate_adds_at_most_one_canonical_writer_row(
            sampled_row in 0u32..4,
            writer_row in 0u32..4,
            occupied_offsets in prop::collection::vec(0u32..64, 1..65),
        ) {
            let mut nodes = vec![None; 16 * 4 * 4];
            let sampled_x = sampled_row * 4;
            let scaled = StoredNode {
                brick_origin: [writer_row, 0, 0],
                scale: 1,
                level: 1,
            };
            for offset in occupied_offsets {
                let x = sampled_x + offset % 4;
                let y = (offset / 4) % 4;
                let z = offset / 16;
                nodes[(x + y * 16 + z * 64) as usize] = Some(scaled);
            }

            let writer = scaled_writer_row(&grid(&nodes), sampled_row).unwrap();
            prop_assert_eq!(writer, Some(writer_row));
        }
    }

    #[test]
    fn fog_reachability_sentinel_controls_gate_scope() {
        let nodes = vec![None; 16 * 4 * 4];
        let resident = BTreeSet::from([0, 1, 2, 3]);
        let region = ShSampleRegion::new(glam::Vec3::ZERO, glam::Vec3::ZERO);
        let mut rows = Vec::new();
        resolve_regions(grid(&nodes), &[region], false, &[&resident], &mut rows).unwrap();
        assert_ne!(rows, vec![0, 1, 2, 3]);
        resolve_regions(grid(&nodes), &[region], true, &[&resident], &mut rows).unwrap();
        assert_eq!(rows, vec![0, 1, 2, 3]);
    }

    #[test]
    fn residency_change_closes_over_foreign_writer_row() {
        let scaled = StoredNode {
            brick_origin: [0, 0, 0],
            scale: 1,
            level: 2,
        };
        let mut nodes = vec![None; 16 * 4 * 4];
        nodes[4] = Some(scaled);
        let resident = BTreeSet::from([0]);
        let grid = grid(&nodes);
        assert_eq!(scaled_writer_row(&grid, 1).unwrap(), Some(0));
        assert!(resident.contains(&0));
    }

    #[test]
    fn gate_resolution_observes_post_drain_residency() {
        let nodes = vec![None; 16 * 4 * 4];
        let region = ShSampleRegion::new(
            glam::Vec3::new(5.0, 1.0, 1.0),
            glam::Vec3::new(5.0, 1.0, 1.0),
        );
        let mut rows = Vec::new();
        let before = BTreeSet::from([0]);
        resolve_regions(grid(&nodes), &[region], false, &[&before], &mut rows).unwrap();
        assert_eq!(rows, vec![0]);
        let after = BTreeSet::from([1]);
        resolve_regions(grid(&nodes), &[region], false, &[&after], &mut rows).unwrap();
        assert_eq!(rows, vec![1]);
    }

    // Regression: id-41/id-45-only resident rows were omitted from the shared gate.
    #[test]
    fn direct_only_region_rows_enter_the_gate_and_compose_plan() {
        let nodes = vec![None; 16 * 4 * 4];
        let indirect = BTreeSet::from([0]);
        let static_direct = BTreeSet::from([2]);
        let animated_direct = BTreeSet::from([2, 3]);
        let region = ShSampleRegion::new(
            glam::Vec3::new(9.0, 1.0, 1.0),
            glam::Vec3::new(13.0, 1.0, 1.0),
        );
        let mut gated = Vec::new();
        resolve_regions(
            grid(&nodes),
            &[region],
            false,
            &[&indirect, &static_direct, &animated_direct],
            &mut gated,
        )
        .unwrap();
        assert_eq!(gated, vec![2, 3]);

        let controls = compose_plan::ComposeControlSnapshot {
            light_term_mask: LightTermMask::ALL,
            promotion_override: DirectShDebugOverride::default(),
            animated_override: AnimatedDirectShDebugOverride::default(),
        };
        let membership = |indirect: bool, static_direct: bool, animated: bool| {
            let pass = |present: bool| compose_plan::PassMembership {
                resident: present,
                contributing: present,
            };
            compose_plan::RowMembership {
                indirect: pass(indirect),
                static_direct: pass(static_direct),
                animated_direct: pass(static_direct || animated),
            }
        };
        // Row 2 alone names the light whose weight moves.
        let light_rows =
            light_rows::DirectLightRows::of_row_lights(&[vec![], vec![], vec![0], vec![]], &[]);
        let membership_changes = [
            (0, membership(true, false, false)),
            (2, membership(false, true, true)),
            (3, membership(false, false, true)),
        ];
        let mut planner = StreamedComposePlanner::with_row_capacity(4);
        let initial_static_weights = [0.0];
        let animated_weights = [1.0];
        let initial = compose_plan::ComposePlannerFrame {
            records_compose: false,
            force_full_resident: false,
            gated_rows: &gated,
            membership_changes: &membership_changes,
            indirect_active: false,
            animated_direct_active: false,
            effective_static_weights: &initial_static_weights,
            effective_animated_weights: &animated_weights,
            light_rows: &light_rows,
            mover_changes: &[],
            mover_rows: &crate::render::mover_channel::NO_MOVER_ROWS,
            deferred: None,
            pending_only: false,
            controls,
        };
        planner.plan_frame(initial);

        let changed_static_weights = [0.5];
        let plan = planner.plan_frame(compose_plan::ComposePlannerFrame {
            records_compose: true,
            force_full_resident: false,
            gated_rows: &gated,
            membership_changes: &[],
            indirect_active: false,
            animated_direct_active: true,
            effective_static_weights: &changed_static_weights,
            effective_animated_weights: &animated_weights,
            light_rows: &light_rows,
            mover_changes: &[],
            mover_rows: &crate::render::mover_channel::NO_MOVER_ROWS,
            deferred: None,
            pending_only: false,
            controls,
        });
        assert_eq!(plan.static_direct.rows(), &[2]);
        assert_eq!(plan.animated_direct.rows(), &[2, 3]);
    }

    #[test]
    fn compose_planning_reuses_warmed_scratch() {
        let nodes = vec![None; 16 * 4 * 4];
        let resident = BTreeSet::from([0, 1, 2, 3]);
        let region = ShSampleRegion::new(glam::Vec3::ZERO, glam::Vec3::new(15.0, 3.0, 3.0));
        let mut rows = Vec::with_capacity(16);
        resolve_regions(grid(&nodes), &[region], false, &[&resident], &mut rows).unwrap();
        let warmed_capacity = rows.capacity();
        for _ in 0..32 {
            resolve_regions(grid(&nodes), &[region], false, &[&resident], &mut rows).unwrap();
            assert_eq!(rows.capacity(), warmed_capacity);
        }
    }
}
