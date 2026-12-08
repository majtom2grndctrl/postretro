// Reflection-probe section capture: every probe's tiles and light share, traced row-parallel and assembled into id 54.
// See: context/lib/resource_management.md §5.2 · build_pipeline.md §PRL section IDs (id 54)

use postretro_level_format::lightmap::IRRADIANCE_FORMAT_BC6H;
use postretro_level_format::reflection_probes::{
    REFLECTION_PROBE_DISTANCE_F16_INVERSE_L1, REFLECTION_PROBE_TILE_BORDER, ReflectionProbeRecord,
    ReflectionProbesSection,
};
use std::time::{Duration, Instant};

use rayon::prelude::*;

use crate::bake_control::BakeControl;

use super::capture::{RowCapture, capture_row, encode_distance_tile};
use super::capture_exclusion::ProbeExclusion;
use super::placement::{PlacedProbe, fluid_bindings, world_bindings};
use super::prefilter::{ChainTimes, colour_mip_count, encode_colour_chain_timed};
use super::shading::CaptureScene;
use super::share::{ShareHemisphere, ShareReport, ShareSums};
use super::tile::ProbeTile;

/// [`capture_probes`] with each probe's primary rays skipping its
/// `excluded` brushes (sorted brush indices, one set per probe).
#[cfg(test)]
pub(super) fn capture_section(
    scene: &CaptureScene<'_>,
    probes: &[PlacedProbe],
    excluded: &[Vec<u32>],
    references: &[[f32; 3]],
    control: &BakeControl,
) -> anyhow::Result<(ReflectionProbesSection, Vec<ShareReport>)> {
    anyhow::ensure!(
        excluded.len() == probes.len(),
        "{} excluded set(s) for {} probe(s)",
        excluded.len(),
        probes.len()
    );
    let exclusions: Vec<ProbeExclusion<'_>> = probes
        .iter()
        .zip(excluded)
        .map(|(probe, excluded)| ProbeExclusion::new(&scene.tracer, scene.brushes, excluded, probe))
        .collect();
    capture_probes(scene, probes, &exclusions, references, control)
        .map(|(section, reports, _)| (section, reports))
}

/// Where a capture's time went, each phase summed over every worker that
/// ran it, so the three can exceed the stage's wall time.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct CapturePhaseTimes {
    /// Tracing and shading every tile row.
    pub(crate) capture: Duration,
    /// The colour-mip prefilter.
    pub(crate) prefilter: Duration,
    /// BC6H colour chains and the distance tiles.
    pub(crate) encode: Duration,
}

/// Progress units capturing `probes` probes of `tile` advances: one per
/// tile row, plus one per probe's colour-mip prefilter.
pub(super) fn capture_units(probes: usize, tile: ProbeTile) -> usize {
    probes * (tile.interior() as usize + 1)
}

/// Capture every probe's colour and distance tiles and light share, each
/// probe's primary rays under its exclusion (one per probe). Work items are
/// tile rows, so one probe spreads across workers; rows land in item order
/// and each probe's share sums merge in row order, so the bytes never depend
/// on the worker count. Advances [`capture_units`] progress units, all
/// fresh; the stage publishes the total.
pub(super) fn capture_probes(
    scene: &CaptureScene<'_>,
    probes: &[PlacedProbe],
    exclusions: &[ProbeExclusion<'_>],
    references: &[[f32; 3]],
    control: &BakeControl,
) -> anyhow::Result<(ReflectionProbesSection, Vec<ShareReport>, CapturePhaseTimes)> {
    anyhow::ensure!(
        exclusions.len() == probes.len(),
        "{} exclusion(s) for {} probe(s)",
        exclusions.len(),
        probes.len()
    );
    let tile = scene.tile;
    let rows_per_tile = tile.interior() as usize;
    let items: Vec<(usize, u32)> = (0..probes.len())
        .flat_map(|probe| (0..tile.interior()).map(move |row| (probe, row)))
        .collect();
    let rows = items
        .par_iter()
        .map(|&(probe, row)| {
            let _permit = control.governor().enter();
            let started = Instant::now();
            let captured = capture_row(
                scene,
                probes[probe].capture_point_vec3(),
                ShareHemisphere::of(&probes[probe].facing),
                &exclusions[probe],
                row,
                references,
            );
            control.advance_fresh(1);
            captured.map(|captured| (captured, started.elapsed()))
        })
        .collect::<anyhow::Result<Vec<(RowCapture, Duration)>>>()?;
    let mut times = CapturePhaseTimes {
        capture: rows.iter().map(|(_, elapsed)| *elapsed).sum(),
        ..CapturePhaseTimes::default()
    };
    let rows: Vec<RowCapture> = rows.into_iter().map(|(row, _)| row).collect();
    let mip_count = colour_mip_count(probes, tile);
    let chains: Vec<(Vec<u8>, ChainTimes)> = rows
        .par_chunks(rows_per_tile)
        .zip(probes.par_iter())
        .map(|(rows, probe)| {
            let _permit = control.governor().enter();
            let texels: Vec<&[glam::Vec3]> = rows.iter().map(|r| r.texels.as_slice()).collect();
            let chain =
                encode_colour_chain_timed(&texels, mip_count, ShareHemisphere::of(&probe.facing));
            // The colour-mip prefilter and encode: one unit per probe.
            control.advance_fresh(1);
            chain
        })
        .collect();
    for (_, chain) in &chains {
        times.prefilter += chain.prefilter;
        times.encode += chain.encode;
    }
    let tiles: Vec<Vec<u8>> = chains.into_iter().map(|(tile, _)| tile).collect();
    let started = Instant::now();
    let distances: Vec<u8> = rows
        .chunks(rows_per_tile)
        .flat_map(|rows| {
            let texels: Vec<&[f32]> = rows.iter().map(|r| r.distances.as_slice()).collect();
            encode_distance_tile(&texels)
        })
        .collect();
    times.encode += started.elapsed();
    let shares: Vec<_> = rows
        .chunks(rows_per_tile)
        .map(|rows| {
            let mut sums = ShareSums::default();
            for row in rows {
                sums.merge(&row.shares);
            }
            sums.finish(references)
        })
        .collect();

    let section = ReflectionProbesSection {
        tile_dimension: tile.dimension(),
        tile_border: REFLECTION_PROBE_TILE_BORDER,
        atlas_format: IRRADIANCE_FORMAT_BC6H,
        // The full prefiltered chain when a world face binds, else mip 0.
        colour_mip_count: mip_count,
        probes: probes
            .iter()
            .zip(&shares)
            .enumerate()
            .map(|(layer, (probe, share))| ReflectionProbeRecord {
                source_entity: probe.source_entity,
                box_min: probe.box_min,
                box_max: probe.box_max,
                capture_point: probe.capture_point,
                layer: layer as u32,
                lights: share.entries,
            })
            .collect(),
        fluid_bindings: fluid_bindings(probes),
        world_bindings: world_bindings(probes),
        tiles: tiles.concat(),
        distance_format: REFLECTION_PROBE_DISTANCE_F16_INVERSE_L1,
        distances,
    };
    Ok((
        section,
        shares.iter().map(|share| share.report).collect(),
        times,
    ))
}
