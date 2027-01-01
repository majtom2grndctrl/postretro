//! The world-structure stages: runtime cells and vis, geometry, the BVH, cell
//! visibility, the navmesh, and the cell residency set.
//! See: context/lib/build_pipeline.md §Compiler pipeline

use std::collections::HashSet;
use std::sync::Arc;

use bvh::bvh::Bvh;
use postretro_level_format::assemblies::AssembliesSection;
use postretro_level_format::bsp::BspLeafRecord;
use postretro_level_format::bvh::BvhSection;
use postretro_level_format::cell_draw_index::CellDrawIndexSection;
use postretro_level_format::cell_residency_set::CellResidencySetSection;
use postretro_level_format::cell_visibility::CellVisibilitySection;
use postretro_level_format::kinematic_geometry::KinematicGeometrySection;
use postretro_level_format::navmesh::NavMeshSection;
use postretro_level_format::trigger_volumes::TriggerVolumesSection;

use super::cell_partition::CellPartitionPlan;
use super::runtime_cells::{self, RuntimeCells};
use super::{StageId, begin_stage, finish_stage, stage_units};
use crate::bake_control::BakeControl;
use crate::bvh_build::BvhPrimitive;
use crate::digest::LazyGeometryDigests;
use crate::governor::Governor;
use crate::light_namespaces::AlphaLightsNs;
use crate::map_data::MapStreamingHintRegion;
use crate::partition::{BspTree, OccluderTier};
use crate::reporter::{Reporter, Timings, UnitKind};
use crate::surface_classes::SurfaceClasses;
use crate::{
    bvh_build, cache, cell_draw_index_bake, cell_residency_bake, cell_visibility_bake, geometry,
    kinematic_geometry, level_groups, map_data, navmesh_bake, pack, trigger_volumes, visibility,
};

/// What the Visibility stage reads: the full tree, the uncollapsed occluder
/// tier and the full tree's exterior flood.
pub(super) struct VisibilityInputs<'a> {
    pub(super) tree: &'a BspTree,
    pub(super) tier: OccluderTier,
    pub(super) full_exterior_leaves: &'a HashSet<usize>,
    pub(super) doors: &'a [runtime_cells::collapse::DoorPlanes],
    pub(super) seams: &'a [crate::partition::SeamBrush],
    pub(super) split_hints: &'a [MapStreamingHintRegion],
    pub(super) pitch_m: f64,
    pub(super) full_tree_portal_count: usize,
    pub(super) verbose: bool,
}

/// The Visibility stage: the runtime cells and their encoded vis.
pub(super) fn run_visibility(
    inputs: VisibilityInputs<'_>,
    reporter: &Arc<dyn Reporter>,
    timings: &mut Timings,
) -> anyhow::Result<(RuntimeCells, visibility::VisibilityResult)> {
    let VisibilityInputs {
        tree,
        tier,
        full_exterior_leaves,
        doors,
        seams,
        split_hints,
        pitch_m,
        full_tree_portal_count,
        verbose,
    } = inputs;
    let stage_start = begin_stage(reporter.as_ref(), StageId::Visibility);
    // Every later stage that reads cell ids reads the runtime cells: the cell
    // view of the tree, its exterior cells, and the portals between
    // occluder-tier cells. The exterior set lets the cell encoder emit
    // `face_count = 0` for outside-the-map cells in lockstep with the
    // geometry section. The collapse undoes the tier splits that hide
    // nothing first, so the cells group by the collapsed tier.
    let tier = runtime_cells::collapse::collapse(
        tree,
        tier,
        full_exterior_leaves,
        doors,
        seams,
        split_hints,
        pitch_m,
    );
    let runtime = runtime_cells::RuntimeCells::build(
        tree,
        &tier,
        full_exterior_leaves,
        full_tree_portal_count,
        pitch_m,
    );
    let portal_count = runtime.portals.len();
    if portal_count == 0 {
        log::warn!(
            "Portal generation produced 0 portals between cells. Vis will treat all cells as mutually visible."
        );
    }

    let vis_result = visibility::encode_vis(&runtime.cells.tree, &runtime.cells.exterior_cells);
    runtime.log_digest(&vis_result.leaves_section)?;
    stage_units::whole_stage(reporter.as_ref(), StageId::Visibility, UnitKind::Fresh);
    finish_stage(
        timings,
        reporter.as_ref(),
        StageId::Visibility,
        stage_start,
        true,
    );
    if verbose {
        visibility::log_stats(&vis_result, portal_count);
    }
    Ok((runtime, vis_result))
}

/// What the Geometry stage produces beside the world geometry.
pub(super) struct GeometryStage {
    pub(super) geo_result: geometry::GeometryResult,
    pub(super) face_brushes: Vec<Option<u32>>,
    pub(super) kinematic_geometry_section: Option<KinematicGeometrySection>,
    pub(super) trigger_volumes_section: Option<TriggerVolumesSection>,
    pub(super) assemblies_section: Option<AssembliesSection>,
}

/// The Geometry stage: world faces over the runtime cells, the kinematic
/// geometry, the trigger volumes and the map groups. `see_through_brushes`
/// indexes the map's whole brush list, and its brushes' faces come back
/// flagged; a mover's own brushes are classed by `surface_classes`.
#[allow(clippy::too_many_arguments)]
pub(super) fn run_geometry(
    faces: &[map_data::Face],
    see_through_brushes: &[bool],
    surface_classes: &SurfaceClasses,
    runtime: &RuntimeCells,
    map_data: &map_data::MapData,
    alpha_lights_ns: &AlphaLightsNs<'_>,
    verbose: bool,
    reporter: &Arc<dyn Reporter>,
    timings: &mut Timings,
) -> GeometryStage {
    let stage_start = begin_stage(reporter.as_ref(), StageId::Geometry);
    let (mut geo_result, face_brushes) = geometry::extract_geometry_with_brushes(
        faces,
        &runtime.cells.tree,
        &runtime.cells.exterior_cells,
    );
    geo_result.flag_see_through_faces(&face_brushes, see_through_brushes);
    #[cfg(test)]
    super::face_removal_seam::remove_faces(&mut geo_result);
    let carried_lights_by_mover = kinematic_geometry::member_lights_by_mover(
        &map_data.kinematic_movers,
        &map_data.carried_light_links,
        alpha_lights_ns,
    );
    let kinematic_geometry_section = kinematic_geometry::encode_kinematic_geometry_section(
        &map_data.kinematic_movers,
        surface_classes,
        &carried_lights_by_mover,
        &runtime.portals,
        &mut geo_result.texture_names,
    );
    let trigger_volumes_section =
        trigger_volumes::encode_trigger_volumes_section(&map_data.trigger_volumes);
    let runtime_lights: Vec<usize> = alpha_lights_ns
        .entries()
        .iter()
        .map(|entry| entry.source_index)
        .collect();
    let assemblies_section = level_groups::recorded_groups(
        &map_data.member_groups,
        &map_data.map_entities,
        &runtime_lights,
    )
    .section;
    stage_units::whole_stage(reporter.as_ref(), StageId::Geometry, UnitKind::Fresh);
    finish_stage(
        timings,
        reporter.as_ref(),
        StageId::Geometry,
        stage_start,
        true,
    );
    if verbose {
        geometry::log_stats(&geo_result, runtime.cells.interior_cell_count());
    }
    GeometryStage {
        geo_result,
        face_brushes,
        kinematic_geometry_section,
        trigger_volumes_section,
        assemblies_section,
    }
}

/// What the BVH Build stage hands on: the BVH, its primitives and id 21,
/// and the cell draw index (id 37) derived from its leaves.
pub(super) struct BvhStage {
    pub(super) bvh: Bvh<f32, 3>,
    pub(super) primitives: Vec<BvhPrimitive>,
    pub(super) section: BvhSection,
    pub(super) cell_draw_index: Option<CellDrawIndexSection>,
}

/// The BVH Build stage, with the cell draw index (id 37): per-cell BVH-leaf
/// spans for the runtime visible-cell candidate cull, joined from the sorted
/// flat leaves and `cell_leaves`' encoded records (a leaf's cell is its
/// face's). Uncached, a cheap CSR pass over the leaves just built, so it
/// shares the row. `None` for a zero-leaf map, whatever its portals.
pub(super) fn run_bvh_build(
    geo_result: &geometry::GeometryResult,
    cell_leaves: &[BspLeafRecord],
    verbose: bool,
    reporter: &Arc<dyn Reporter>,
    timings: &mut Timings,
) -> anyhow::Result<BvhStage> {
    let stage_start = begin_stage(reporter.as_ref(), StageId::BvhBuild);
    let (bvh, primitives, section) =
        bvh_build::build_bvh(geo_result).map_err(|e| anyhow::anyhow!("BVH build failed: {e}"))?;
    let cell_draw_index = cell_draw_index_bake::bake_cell_draw_index(&section.leaves, cell_leaves);
    stage_units::whole_stage(reporter.as_ref(), StageId::BvhBuild, UnitKind::Fresh);
    finish_stage(
        timings,
        reporter.as_ref(),
        StageId::BvhBuild,
        stage_start,
        true,
    );
    if verbose {
        bvh_build::log_stats(&section);
    }
    Ok(BvhStage {
        bvh,
        primitives,
        section,
        cell_draw_index,
    })
}

/// The CellVisibility stage.
pub(super) fn run_cell_visibility(
    runtime: &RuntimeCells,
    stage_cache: &Option<cache::StageCache>,
    governor: &Arc<Governor>,
    reporter: &Arc<dyn Reporter>,
    timings: &mut Timings,
) -> anyhow::Result<CellVisibilitySection> {
    let stage_start = begin_stage(reporter.as_ref(), StageId::CellVisibility);
    // This is deliberately an all-cells pass: solid and zero-portal leaves
    // remain valid CellIds as singleton components instead of being elided.
    let cell_visibility_progress = stage_units::declare(reporter.as_ref(), StageId::CellVisibility);
    let cell_visibility_control = BakeControl::new(Arc::clone(governor), &cell_visibility_progress);
    let cell_visibility_section = cell_visibility_bake::cell_visibility_bake_cached(
        &runtime.cells.tree,
        &runtime.portals,
        stage_cache.as_ref(),
        &cell_visibility_control,
    )?;
    finish_stage(
        timings,
        reporter.as_ref(),
        StageId::CellVisibility,
        stage_start,
        true,
    );
    Ok(cell_visibility_section)
}

/// The NavMesh stage. `see_through_brushes` indexes the map's whole brush list.
pub(super) fn run_navmesh(
    geo_result: &geometry::GeometryResult,
    pre_atlas_geometry: Option<&LazyGeometryDigests<'_>>,
    map_data: &map_data::MapData,
    see_through_brushes: &[bool],
    stage_cache: &Option<cache::StageCache>,
    reporter: &Arc<dyn Reporter>,
    timings: &mut Timings,
) -> anyhow::Result<Option<NavMeshSection>> {
    let stage_start = begin_stage(reporter.as_ref(), StageId::NavMesh);
    // The first key to read the pre-atlas state digests it, in this row.
    let pre_atlas_geometry = pre_atlas_geometry
        .map(LazyGeometryDigests::get)
        .transpose()?;
    // Walkable navigation graph baked from the extracted geometry's triangles
    // (already filtered to empty, non-exterior leaf faces), plus mover gates and
    // links from the kinematic movers. `None` when no walkable
    // region survives — the section is then omitted and the build still
    // succeeds (SDF-atlas precedent). The see-through brushes go in beside the
    // geometry, which still holds the floor under them. This runs before atlas
    // preparation, so the stage key sees no lightmap attributes.
    let (navmesh_section, navmesh_hit) = navmesh_bake::bake_or_load_navmesh(
        geo_result,
        &map_data.nav_params,
        &map_data.kinematic_movers,
        &map_data.blocking_volumes,
        &navmesh_bake::see_through_hulls(&map_data.brush_volumes, see_through_brushes),
        stage_cache
            .as_ref()
            .zip(pre_atlas_geometry)
            .map(|(cache, geometry)| navmesh_bake::NavMeshCache {
                cache,
                geometry: *geometry.whole().as_bytes(),
            }),
    );
    stage_units::whole_stage(
        reporter.as_ref(),
        StageId::NavMesh,
        stage_units::served(navmesh_hit),
    );
    finish_stage(
        timings,
        reporter.as_ref(),
        StageId::NavMesh,
        stage_start,
        navmesh_section.is_some(),
    );
    Ok(navmesh_section)
}

/// The CellResidencySet stage, over the canonical cell partition.
pub(super) fn run_cell_residency_set(
    cell_partition: &CellPartitionPlan,
    runtime: &RuntimeCells,
    map_data: &map_data::MapData,
    stage_cache: &Option<cache::StageCache>,
    governor: &Arc<Governor>,
    reporter: &Arc<dyn Reporter>,
    timings: &mut Timings,
) -> anyhow::Result<Option<CellResidencySetSection>> {
    // Lightmap residency set (id 51): reads the partition plan's Cells and
    // Portals, the encoded locator, and for teleporter routes the id-55 section
    // plus the f64 cell hulls (bounds and defining planes), all final here. It
    // never feeds a bake.
    let stage_start = begin_stage(reporter.as_ref(), StageId::CellResidencySet);
    let cell_residency_progress =
        stage_units::declare(reporter.as_ref(), StageId::CellResidencySet);
    let cell_residency_control = BakeControl::new(Arc::clone(governor), &cell_residency_progress);
    let cell_residency_set_section = cell_residency_bake::cell_residency_set_bake_cached(
        &cell_partition.cells,
        &cell_partition.portals,
        &pack::encode_cell_locator(&runtime.cells.tree)?,
        Some(
            cell_residency_bake::teleport_routes::TeleportResidencyInput {
                section: &map_data.teleporters,
                hulls: &runtime.cells.hulls,
            },
        ),
        stage_cache.as_ref(),
        &cell_residency_control,
    )?;
    finish_stage(
        timings,
        reporter.as_ref(),
        StageId::CellResidencySet,
        stage_start,
        cell_residency_set_section.is_some(),
    );
    Ok(cell_residency_set_section)
}
