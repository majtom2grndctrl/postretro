//! Atlas preparation stage: the oversize-face cut, the face-identity rebuild, the cell partition, block packing.
//! See: context/lib/build_pipeline.md §Compiler pipeline (atlas preparation)

use std::collections::HashSet;
use std::ops::Range;
use std::sync::Arc;

use bvh::bvh::Bvh;
use glam::DVec3;
use postretro_level_format::animated_lightmap_atlas::ANIMATED_BLOCK_CAP;
use postretro_level_format::bsp::BspLeavesSection;
use postretro_level_format::bvh::BvhSection;
use postretro_level_format::cell_draw_index::CellDrawIndexSection;
use postretro_level_format::lightmap::LIGHTMAP_POOL_LAYER_EDGE;

use super::cell_partition::{CellPartitionInputs, CellPartitionPlan, plan_cell_partition};
use super::runtime_cells::RuntimeCells;
use super::{StageId, begin_stage, finish_stage, lightmap_stage, stage_units};
use crate::animated_block_ids::AnimatedBlockGuardError;
use crate::animated_light_chunks::animated_candidate_face_count;
use crate::bake_control::BakeControl;
use crate::bvh_build::{BvhPrimitive, build_bvh};
use crate::cell_draw_index_bake::bake_cell_draw_index;
use crate::geometry::{FaceIndexRange, GeometryResult};
use crate::governor::Governor;
use crate::light_namespaces::{AlphaLightsNs, AnimatedBakedLights, StaticBakedLights};
use crate::lightmap_bake::{self, BlockOrdering, LightmapConfig, PreparedAtlas};
use crate::map_data::MapData;
use crate::map_needs_sdf_atlas;
use crate::mover_light_gate::MoverPoses;
use crate::reporter::{Reporter, Timings, UnitKind};
use crate::{Args, portals};

pub(super) struct AtlasStageInputs<'a> {
    pub(super) map_data: &'a MapData,
    pub(super) static_lights: &'a StaticBakedLights<'a>,
    pub(super) animated_lights: &'a AnimatedBakedLights<'a>,
    pub(super) config: &'a LightmapConfig,
    pub(super) working_set_max_bytes: u64,
    /// `--pack-heuristic`: `None` keeps each cell's smallest packing.
    pub(super) pack_heuristic: Option<lightmap_bake::PackHeuristic>,
    pub(super) generated_portals: &'a [portals::Portal],
    pub(super) exterior_leaves: &'a HashSet<usize>,
    pub(super) control: &'a BakeControl,
}

/// The pre-atlas face-identity set, rebuilt over cut geometry. Every stage
/// after atlas preparation that names faces, index ranges or BVH leaves reads
/// these, never the pre-cut ones.
pub(super) struct RebuiltFaceIdentity {
    pub(super) bvh: Bvh<f32, 3>,
    pub(super) primitives: Vec<BvhPrimitive>,
    pub(super) bvh_section: BvhSection,
    pub(super) cell_draw_index: Option<CellDrawIndexSection>,
}

pub(super) struct AtlasStageOutput {
    pub(super) prepared: PreparedAtlas,
    pub(super) partition: CellPartitionPlan,
    /// `Some` when a face was cut.
    pub(super) rebuilt: Option<RebuiltFaceIdentity>,
    /// `Some` when a face was cut: the geometry before the cut, which the SDF
    /// bakes so density edits that move a cut never re-key it.
    pub(super) pre_cut_geometry: Option<GeometryResult>,
    /// `Some` when a face was cut: `face_remap[old]` is the range of final
    /// faces that replaced pre-cut face `old`, for per-face tables taken
    /// before the cut ([`crate::geometry::remap_per_face`]).
    pub(super) face_remap: Option<Vec<Range<usize>>>,
}

/// Plan charts and cut oversize faces; when a face was cut, rebuild the
/// face-identity set (leaf face ranges, BVH, CellDrawIndex) over the cut
/// geometry; resolve the cell partition from the final leaves and BVH; check
/// the conservative animated-block bound; then pack blocks in partition
/// order. `leaves` and `face_brushes`, the face → brush table index-aligned
/// with `geometry`'s faces, are updated in place; `bvh_section` is the
/// pre-atlas BVH.
pub(super) fn prepare_atlas_stage(
    inputs: AtlasStageInputs<'_>,
    geometry: &mut GeometryResult,
    face_brushes: &mut Vec<Option<u32>>,
    leaves: &mut BspLeavesSection,
    bvh_section: &BvhSection,
) -> anyhow::Result<AtlasStageOutput> {
    let prepare_error = |e| anyhow::anyhow!("Lightmap atlas prepare failed: {e}");
    let cut = lightmap_bake::plan_cut_charts(
        geometry,
        inputs.static_lights,
        inputs.config.lightmap_density,
        &inputs.map_data.lightmap_scale_regions,
        LIGHTMAP_POOL_LAYER_EDGE,
        inputs.working_set_max_bytes,
        inputs.config.uncompressed_irradiance,
    )
    .map_err(prepare_error)?;
    #[cfg(test)]
    floor_recorded::record(cut.floor_overrun);
    let rebuilt = match &cut.face_remap {
        Some(face_remap) => {
            let cut_faces = face_remap.iter().filter(|range| range.len() != 1).count();
            log::info!(
                "[Compiler] cut {cut_faces} oversize lightmap face(s) into {} sub-faces; {} faces in all",
                face_remap
                    .iter()
                    .filter(|range| range.len() != 1)
                    .map(|range| range.len())
                    .sum::<usize>(),
                face_remap.last().map_or(0, |range| range.end),
            );
            *face_brushes = crate::geometry::remap_per_face(face_brushes, face_remap);
            Some(rebuild_face_identity(geometry, leaves, face_remap)?)
        }
        None => None,
    };

    let partition = plan_cell_partition(CellPartitionInputs {
        generated_portals: inputs.generated_portals,
        streaming_split_regions: &inputs.map_data.streaming_split_regions,
        stream_resident_regions: &inputs.map_data.stream_resident_regions,
        stream_priority_regions: &inputs.map_data.stream_priority_regions,
        leaves,
        exterior_leaves: inputs.exterior_leaves,
        bvh: rebuilt.as_ref().map_or(bvh_section, |r| &r.bvh_section),
    })?;

    let prepared = lightmap_bake::pack_cut_charts(
        geometry,
        inputs.static_lights,
        cut.charts,
        cut.cut_parents,
        BlockOrdering {
            direction_texel_scale: inputs.config.direction_texel_scale,
            cell_clusters: &partition.cell_clusters(),
            heuristic: inputs.pack_heuristic,
        },
        LIGHTMAP_POOL_LAYER_EDGE,
        inputs.control,
    )
    .map_err(prepare_error)?;
    // Without placements the animated passes emit nothing, so there is no
    // block to bound.
    if !prepared.placements.is_empty() {
        check_animated_block_bound(
            inputs.animated_lights,
            &prepared.charts,
            &geometry.face_index_ranges,
        )?;
    }
    Ok(AtlasStageOutput {
        prepared,
        partition,
        rebuilt,
        pre_cut_geometry: cut.pre_cut,
        face_remap: cut.face_remap,
    })
}

/// What the AtlasPreparation stage reads, and the pre-atlas world it
/// rewrites in place when a face is cut.
pub(super) struct AtlasPreparationInputs<'a, 'l> {
    pub(super) args: &'a Args,
    pub(super) map_data: &'a MapData,
    pub(super) static_baked_lights: &'a StaticBakedLights<'l>,
    pub(super) animated_baked_lights: &'a AnimatedBakedLights<'l>,
    pub(super) alpha_lights_ns: &'a AlphaLightsNs<'l>,
    pub(super) lightmap_config: &'a LightmapConfig,
    pub(super) runtime: &'a RuntimeCells,
    pub(super) mover_poses: &'a MoverPoses,
    pub(super) geo_result: &'a mut GeometryResult,
    pub(super) face_brushes: &'a mut Vec<Option<u32>>,
    pub(super) leaves_section: &'a mut BspLeavesSection,
    pub(super) bvh: &'a mut Bvh<f32, 3>,
    pub(super) bvh_primitives: &'a mut Vec<BvhPrimitive>,
    pub(super) bvh_section: &'a mut BvhSection,
    pub(super) cell_draw_index_section: &'a mut Option<CellDrawIndexSection>,
    /// Per pre-cut face; remapped to the cut faces.
    pub(super) fragment_centroids: &'a mut Vec<Option<DVec3>>,
    pub(super) governor: &'a Arc<Governor>,
    pub(super) reporter: &'a Arc<dyn Reporter>,
    pub(super) timings: &'a mut Timings,
}

/// What the AtlasPreparation stage hands on.
pub(super) struct AtlasPreparation {
    pub(super) prepared_atlas: PreparedAtlas,
    pub(super) cell_partition: CellPartitionPlan,
    /// Kept only for the SDF stage that reads it.
    pub(super) pre_cut_geometry: Option<GeometryResult>,
}

/// The AtlasPreparation stage.
pub(super) fn run_atlas_preparation(
    inputs: AtlasPreparationInputs<'_, '_>,
) -> anyhow::Result<AtlasPreparation> {
    let AtlasPreparationInputs {
        args,
        map_data,
        static_baked_lights,
        animated_baked_lights,
        alpha_lights_ns,
        lightmap_config,
        runtime,
        mover_poses,
        geo_result,
        face_brushes,
        leaves_section,
        bvh,
        bvh_primitives,
        bvh_section,
        cell_draw_index_section,
        fragment_centroids,
        governor,
        reporter,
        timings,
    } = inputs;
    let stage_start = begin_stage(reporter.as_ref(), StageId::AtlasPreparation);
    // An oversize face is cut here; the face-identity set (leaf face ranges,
    // BVH, CellDrawIndex) is then rebuilt over the cut geometry, and the
    // canonical cell partition resolves from it, once: lightmap blocks are
    // stored in its cluster order, and the ClusterDirectory stage consumes the
    // same plan. Nothing after this point names faces of the pre-cut set; the
    // SDF reads the pre-cut geometry's positions only (below).
    let atlas_control = BakeControl::new(
        Arc::clone(governor),
        &crate::reporter::StageProgress::indeterminate(),
    );
    let AtlasStageOutput {
        prepared: prepared_atlas,
        partition: cell_partition,
        rebuilt,
        pre_cut_geometry,
        face_remap,
    } = prepare_atlas_stage(
        AtlasStageInputs {
            map_data,
            static_lights: static_baked_lights,
            animated_lights: animated_baked_lights,
            config: lightmap_config,
            working_set_max_bytes: args.working_set_max_bytes,
            pack_heuristic: args.pack_heuristic,
            generated_portals: &runtime.portals,
            exterior_leaves: &runtime.cells.exterior_cells,
            control: &atlas_control,
        },
        geo_result,
        face_brushes,
        leaves_section,
        bvh_section,
    )?;
    // A whole geometry copy: keep it only for the SDF stage that reads it.
    let pre_cut_geometry = pre_cut_geometry.filter(|_| map_needs_sdf_atlas(&map_data.lights));
    if let Some(face_remap) = &face_remap
        && !fragment_centroids.is_empty()
    {
        *fragment_centroids = crate::geometry::remap_per_face(fragment_centroids, face_remap);
    }
    if let Some(rebuilt) = rebuilt {
        *bvh = rebuilt.bvh;
        *bvh_primitives = rebuilt.primitives;
        *bvh_section = rebuilt.bvh_section;
        *cell_draw_index_section = rebuilt.cell_draw_index;
    }
    if args.verbose {
        lightmap_stage::log_predicted_peak(
            &prepared_atlas,
            lightmap_stage::MetadataCounts::new(
                static_baked_lights,
                alpha_lights_ns,
                bvh_primitives.len(),
            )
            .with_movers(mover_poses.analysed.len()),
            lightmap_config.uncompressed_irradiance,
            static_baked_lights,
            args.working_set_max_bytes,
        );
    }
    stage_units::whole_stage(
        reporter.as_ref(),
        StageId::AtlasPreparation,
        UnitKind::Fresh,
    );
    finish_stage(
        timings,
        reporter.as_ref(),
        StageId::AtlasPreparation,
        stage_start,
        !prepared_atlas.charts.is_empty(),
    );
    Ok(AtlasPreparation {
        prepared_atlas,
        cell_partition,
        pre_cut_geometry,
    })
}

/// Fail on the animated block cap's named error before any bake, from the
/// conservative count of faces an animated light can reach: a map whose
/// culled block count would fit can still fail here.
fn check_animated_block_bound(
    animated_lights: &AnimatedBakedLights<'_>,
    charts: &[crate::lightmap_bake::Chart],
    face_index_ranges: &[FaceIndexRange],
) -> anyhow::Result<()> {
    let count = animated_candidate_face_count(animated_lights, charts, face_index_ranges);
    if count > ANIMATED_BLOCK_CAP as usize {
        let error = AnimatedBlockGuardError::BlockCountOverCap {
            count,
            cap: ANIMATED_BLOCK_CAP,
        };
        anyhow::bail!(
            "Lightmap atlas prepare failed: {count} faces lie within an animated light's \
             reach, each a possible animated block: {error}"
        );
    }
    Ok(())
}

/// Rebuild the face-identity set over cut geometry: each leaf's face range
/// follows its faces' replacements, then the BVH and CellDrawIndex are built
/// as the pre-atlas stages built them.
pub(super) fn rebuild_face_identity(
    geometry: &GeometryResult,
    leaves: &mut BspLeavesSection,
    face_remap: &[Range<usize>],
) -> anyhow::Result<RebuiltFaceIdentity> {
    remap_leaf_face_ranges(leaves, face_remap);
    let (bvh, primitives, bvh_section) = build_bvh(geometry)
        .map_err(|e| anyhow::anyhow!("BVH rebuild after the face cut failed: {e}"))?;
    let cell_draw_index = bake_cell_draw_index(&bvh_section.leaves, &leaves.leaves);
    Ok(RebuiltFaceIdentity {
        bvh,
        primitives,
        bvh_section,
        cell_draw_index,
    })
}

/// A leaf's faces are contiguous, and each face's replacements take its
/// slot, so a leaf's new range runs from its first face's first replacement
/// to its last face's last.
fn remap_leaf_face_ranges(leaves: &mut BspLeavesSection, face_remap: &[Range<usize>]) {
    let total = face_remap.last().map_or(0, |range| range.end);
    for leaf in &mut leaves.leaves {
        let (start, count) = (leaf.face_start as usize, leaf.face_count as usize);
        let new_start = face_remap.get(start).map_or(total, |range| range.start);
        let new_end = if count == 0 {
            new_start
        } else {
            face_remap[start + count - 1].end
        };
        leaf.face_start = new_start as u32;
        leaf.face_count = (new_end - new_start) as u32;
    }
}

#[cfg(test)]
mod tests;

/// Test-only: the atlas-preparation floor's report from the last build on
/// this thread.
#[cfg(test)]
pub(super) mod floor_recorded {
    use std::cell::Cell;

    use crate::lightmap_bake::FloorOverrun;

    thread_local! {
        static LAST: Cell<Option<Option<FloorOverrun>>> = const { Cell::new(None) };
    }

    pub(in crate::pipeline) fn record(overrun: Option<FloorOverrun>) {
        LAST.with(|last| last.set(Some(overrun)));
    }

    /// `Some` when a build on this thread reached the floor: its overrun,
    /// if any.
    pub(in crate::pipeline) fn take() -> Option<Option<FloorOverrun>> {
        LAST.with(|last| last.take())
    }
}
