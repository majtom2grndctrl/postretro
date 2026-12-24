//! Partitioning at its pipeline seam: the occluder-tier partition, the full
//! tree's exterior flood and the faces listed by it, and the watertightness
//! diagnostic over those faces.
//! See: context/lib/build_pipeline.md §Compiler pipeline

use std::sync::Arc;
use std::time::Instant;

use super::{StageId, begin_stage, finish_stage, runtime_cells, stage_units};
use crate::reporter::{Reporter, Timings, UnitKind, WallSpan};
use crate::{door_gaps, leaks, map_data, map_format, partition};

/// Resolve an open-edge sample to its assembly provenance, when the source
/// brush came from a recognized static editor group. A name two groups share
/// is suffixed with the group's address, which a linked-group sync keeps, or
/// with its id when same-named siblings in one linked instance share that
/// address too.
pub(crate) fn watertight_open_edge_provenance(
    edge: &partition::OpenEdge,
    brush_assembly: &[Option<usize>],
    assemblies: &[map_data::MapAssembly],
) -> Option<String> {
    let assembly_index = brush_assembly.get(edge.brush_index).copied().flatten()?;
    let assembly = assemblies.get(assembly_index)?;
    let same_name = assemblies
        .iter()
        .filter(|candidate| candidate.provenance == assembly.provenance);
    if same_name.clone().nth(1).is_none() {
        return Some(assembly.provenance.clone());
    }
    let address_collides = same_name
        .filter(|candidate| candidate.address == assembly.address)
        .nth(1)
        .is_some();
    let suffix = if address_collides {
        assembly.group_id.clone()
    } else {
        assembly.address.join("/")
    };
    Some(format!("{} ({suffix})", assembly.provenance))
}

/// The Partitioning stage: the occluder-tier partition, its exterior flood,
/// and the world faces per (side, pre-collapse pocket). Every face reader
/// (area-light exposure, the watertightness check, the runtime cells,
/// geometry and the leaf face counts) reads these faces, after the flood.
/// The leak test runs on the same flood's portals: each leaking point entity
/// warns, and `fail_on_leak` fails the build on one. Each closed door with a
/// narrow gap at its edge warns too, in `format`'s units.
pub(super) fn run_partitioning(
    map_data: &map_data::MapData,
    format: map_format::MapFormat,
    verbose: bool,
    fail_on_leak: bool,
    reporter: &Arc<dyn Reporter>,
    timings: &mut Timings,
) -> anyhow::Result<runtime_cells::OccluderPartition> {
    let stage_start = begin_stage(reporter.as_ref(), StageId::Partitioning);
    let cell_pitch_m = partition::resolve_cell_pitch(map_data.cell_grid_pitch_m)?;
    let partition = runtime_cells::partition_with_occluders(
        &map_data.brush_volumes,
        &map_data.kinematic_movers,
        cell_pitch_m,
    )?
    .with_split_hints(&map_data.streaming_split_regions);
    stage_units::whole_stage(reporter.as_ref(), StageId::Partitioning, UnitKind::Fresh);
    finish_stage(
        timings,
        reporter.as_ref(),
        StageId::Partitioning,
        stage_start,
        true,
    );
    if verbose {
        partition::log_stats(&partition.result.tree, &partition.result.faces);
    }
    let leaks = leaks::check(
        &partition.result.tree,
        &partition.void_reach,
        &map_data.brush_volumes,
        map_data.leak_seeds.iter().map(|seed| seed.point),
    );
    leaks::warn_leaks(&leaks, &map_data.leak_seeds);
    if fail_on_leak {
        leaks::fail_on_leak(&leaks, &map_data.leak_seeds)?;
    }
    let doors = door_gaps::check(
        &map_data.brush_volumes,
        &map_data.kinematic_movers,
        &map_data.kinematic_waypoints,
    );
    door_gaps::warn(&doors, &map_data.kinematic_movers, format);
    Ok(partition)
}

/// The watertightness diagnostic's Build Summary row: an edge-parity pass
/// over every world face, whose cost grows with the map.
pub(super) const WATERTIGHTNESS_ROW: &str = "Watertightness";

/// Watertightness diagnostic: edge parity over the drawn face set, which
/// holds no face of exterior space. Edges that stay within the coverage
/// proof's weld (100 µm) of each other cancel, so a crack wider than the
/// weld reads open and a narrower one passes; a parity span is not always a
/// visible hole, so it logs at info. The coverage proof (after atlas
/// preparation) owns the author-facing hole warning.
pub(super) fn log_watertightness(
    faces: &[map_data::Face],
    map_data: &map_data::MapData,
    verbose: bool,
    timings: &mut Timings,
) {
    let started = Instant::now();
    log_parity(faces, map_data, verbose);
    timings.row(WATERTIGHTNESS_ROW, WallSpan::since(started));
}

fn log_parity(faces: &[map_data::Face], map_data: &map_data::MapData, verbose: bool) {
    let watertight = partition::check_watertight(faces);
    if watertight.open_edge_count > 0 {
        log::info!(
            "[Compiler] Watertightness (edge parity): {} odd-covered edge span(s) in world \
             geometry. A parity diagnostic, not a hole test: the coverage proof reports holes. \
             Sample locations (world-space meters, showing up to {}):",
            watertight.open_edge_count,
            watertight.samples.len(),
        );
        for edge in &watertight.samples {
            if let Some(provenance) = watertight_open_edge_provenance(
                edge,
                &map_data.brush_assembly,
                &map_data.assemblies,
            ) {
                log::info!(
                    "[Compiler]   odd-covered span near ({:.3}, {:.3}, {:.3}) — near brush {} in group {}",
                    edge.midpoint.x,
                    edge.midpoint.y,
                    edge.midpoint.z,
                    edge.brush_index,
                    provenance,
                );
            } else {
                log::info!(
                    "[Compiler]   odd-covered span near ({:.3}, {:.3}, {:.3}) — near brush {}",
                    edge.midpoint.x,
                    edge.midpoint.y,
                    edge.midpoint.z,
                    edge.brush_index,
                );
            }
        }
    } else if verbose {
        log::info!("[Compiler] Watertightness: world geometry is closed (0 open edges)");
    }
}
