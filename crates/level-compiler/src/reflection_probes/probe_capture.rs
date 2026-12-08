// Reflection-probe section capture: every probe's tiles and light share, traced row-parallel and assembled into id 54.
// See: context/lib/resource_management.md §5.2 · build_pipeline.md §PRL section IDs (id 54)

use postretro_level_format::lightmap::IRRADIANCE_FORMAT_BC6H;
use postretro_level_format::reflection_probes::{
    REFLECTION_PROBE_DISTANCE_F16_INVERSE_L1, REFLECTION_PROBE_TILE_BORDER, ReflectionProbeRecord,
    ReflectionProbesSection, reflection_probe_colour_chain_bytes,
    reflection_probe_distance_tile_bytes,
};
use std::time::{Duration, Instant};

use rayon::prelude::*;

use crate::bake_control::BakeControl;

use super::capture::{RowCapture, capture_row, encode_distance_tile};
use super::capture_exclusion::ProbeExclusion;
use super::placement::{PlacedProbe, fluid_bindings, world_bindings};
use super::prefilter::{colour_mip_count, encode_colour_chain_timed};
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
        .map(|captured| (captured.section, captured.reports))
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

/// What [`capture_probes`] produced.
pub(super) struct CapturedSection {
    pub(super) section: ReflectionProbesSection,
    pub(super) reports: Vec<ShareReport>,
    pub(super) times: CapturePhaseTimes,
    /// Primary rays traced, one per supersample of every interior texel.
    #[cfg(test)]
    pub(super) primary_rays: u64,
}

/// One probe's capture, encoded: what outlives its float rows.
struct EncodedProbe {
    colour: Vec<u8>,
    distance: Vec<u8>,
    share: ShareSums,
    times: CapturePhaseTimes,
    #[cfg(test)]
    primary_rays: u64,
}

/// Capture every probe's colour and distance tiles and light share, each
/// probe's primary rays under its exclusion (one per probe).
///
/// Probes run a window at a time, the window as wide as the governor's
/// permits: within it, work items are tile rows, so one probe spreads
/// across workers; then each probe in it prefilters and encodes, and the
/// window's float rows are released before the next opens. So the stage
/// holds at most a window of probes' float rows beside the encoded section,
/// whatever the probe count. Rows land in item order and each probe's share
/// sums merge in row order, so the bytes never depend on the worker count
/// or the window. Advances [`capture_units`] progress units, all fresh; the
/// stage publishes the total.
pub(super) fn capture_probes(
    scene: &CaptureScene<'_>,
    probes: &[PlacedProbe],
    exclusions: &[ProbeExclusion<'_>],
    references: &[[f32; 3]],
    control: &BakeControl,
) -> anyhow::Result<CapturedSection> {
    anyhow::ensure!(
        exclusions.len() == probes.len(),
        "{} exclusion(s) for {} probe(s)",
        exclusions.len(),
        probes.len()
    );
    let tile = scene.tile;
    let mip_count = colour_mip_count(probes, tile);
    // Sized exactly up front, so growing them never holds two copies.
    let mut colour = Vec::with_capacity(
        probes.len()
            * reflection_probe_colour_chain_bytes(IRRADIANCE_FORMAT_BC6H, tile.dimension(), mip_count)
                .expect("an authored tile carries its full chain"),
    );
    let mut distances = Vec::with_capacity(
        probes.len()
            * reflection_probe_distance_tile_bytes(
                REFLECTION_PROBE_DISTANCE_F16_INVERSE_L1,
                tile.dimension(),
            )
            .expect("the f16 inverse-L1 format is known"),
    );
    let mut sums = Vec::with_capacity(probes.len());
    let mut times = CapturePhaseTimes::default();
    #[cfg(test)]
    let mut primary_rays = 0;
    let mut start = 0;
    while start < probes.len() {
        let window = control.governor().permits().max(1);
        let end = start.saturating_add(window).min(probes.len());
        for probe in capture_window(
            scene,
            &probes[start..end],
            &exclusions[start..end],
            references,
            control,
            mip_count,
        )? {
            colour.extend(probe.colour);
            distances.extend(probe.distance);
            sums.push(probe.share);
            times.capture += probe.times.capture;
            times.prefilter += probe.times.prefilter;
            times.encode += probe.times.encode;
            #[cfg(test)]
            {
                primary_rays += probe.primary_rays;
            }
        }
        start = end;
    }
    let shares: Vec<_> = sums.iter().map(|sums| sums.finish(references)).collect();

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
        tiles: colour,
        distance_format: REFLECTION_PROBE_DISTANCE_F16_INVERSE_L1,
        distances,
    };
    Ok(CapturedSection {
        section,
        reports: shares.iter().map(|share| share.report).collect(),
        times,
        #[cfg(test)]
        primary_rays,
    })
}

/// One window of probes, captured row-parallel, then each prefiltered and
/// encoded; returns them encoded, in order, their float rows dropped.
fn capture_window(
    scene: &CaptureScene<'_>,
    probes: &[PlacedProbe],
    exclusions: &[ProbeExclusion<'_>],
    references: &[[f32; 3]],
    control: &BakeControl,
    mip_count: u32,
) -> anyhow::Result<Vec<EncodedProbe>> {
    let interior = scene.tile.interior();
    let items: Vec<(usize, u32)> = (0..probes.len())
        .flat_map(|probe| (0..interior).map(move |row| (probe, row)))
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
    let encoded = rows
        .par_chunks(interior as usize)
        .zip(probes.par_iter())
        .map(|(rows, probe)| {
            let _permit = control.governor().enter();
            let texels: Vec<&[glam::Vec3]> =
                rows.iter().map(|(row, _)| row.texels.as_slice()).collect();
            let (colour, chain) =
                encode_colour_chain_timed(&texels, mip_count, ShareHemisphere::of(&probe.facing));
            let started = Instant::now();
            let distance_rows: Vec<&[f32]> =
                rows.iter().map(|(row, _)| row.distances.as_slice()).collect();
            let distance = encode_distance_tile(&distance_rows);
            let mut share = ShareSums::default();
            for (row, _) in rows {
                share.merge(&row.shares);
            }
            // The colour-mip prefilter and encode: one unit per probe.
            control.advance_fresh(1);
            EncodedProbe {
                colour,
                distance,
                share,
                times: CapturePhaseTimes {
                    capture: rows.iter().map(|(_, elapsed)| *elapsed).sum(),
                    prefilter: chain.prefilter,
                    encode: chain.encode + started.elapsed(),
                },
                #[cfg(test)]
                primary_rays: rows.iter().map(|(row, _)| row.primary_rays).sum(),
            }
        })
        .collect();
    Ok(encoded)
}
