// Reflection-probe section capture: every probe's tiles and light share, served from its entry, re-shaded from its records or traced row-parallel, assembled into id 54.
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

use super::capture::{OutcomeSource, RowCapture, Traced, capture_row_with, encode_distance_tile};
use super::capture_exclusion::ProbeExclusion;
use super::placement::{PlacedProbe, fluid_bindings, world_bindings};
#[cfg(test)]
use super::prefilter::colour_mip_count;
use super::prefilter::encode_colour_chain_timed;
use super::probe_cache::{Lookup, ProbeCache, Served};
use super::probe_reach::ClipNote;
#[cfg(test)]
use super::probe_reach::TexelNote;
use super::probe_records::{
    CaptureWhy, Judgement, Plan, ProbeRecordSet, ProbeResolver, ProbeWork, RecordedProbe,
    Recorded, Recording, RowRecords, RowWork, Stamp, judge_row, rays_per_row,
};
use super::shading::CaptureScene;
use super::share::{ProbeShares, ShareHemisphere, ShareReport, ShareSums};
use super::tile::ProbeTile;

/// [`capture_probes`] with each probe's primary rays skipping its
/// `excluded` brushes (sorted brush indices, one set per probe), uncached.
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
    let mip_count = colour_mip_count(probes, scene.tile);
    capture_probes(scene, probes, &exclusions, references, None, mip_count, control)
        .map(|captured| (captured.section, captured.reports))
}

/// Where a capture's time went, each phase summed over every worker that
/// ran it, so the phases can exceed the stage's wall time.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct CapturePhaseTimes {
    /// Tracing and shading every row of a probe captured whole.
    pub(crate) capture: Duration,
    /// Judging records against the triangles changed since their stamp.
    pub(crate) judge: Duration,
    /// Shading every row of a probe re-shaded from its records, its
    /// re-traced rays included.
    pub(crate) reshade: Duration,
    /// The colour-mip prefilter.
    pub(crate) prefilter: Duration,
    /// BC6H colour chains and the distance tiles.
    pub(crate) encode: Duration,
}

/// Progress units capturing `probes` probes of `tile` advances: one per
/// tile row, plus one per probe's colour-mip prefilter. A probe served from
/// its entry advances its units cached.
pub(super) fn capture_units(probes: usize, tile: ProbeTile) -> usize {
    probes * probe_units(tile)
}

fn probe_units(tile: ProbeTile) -> usize {
    tile.interior() as usize + 1
}

/// What [`capture_probes`] produced.
pub(super) struct CapturedSection {
    pub(super) section: ReflectionProbesSection,
    pub(super) reports: Vec<ShareReport>,
    pub(super) times: CapturePhaseTimes,
    /// Per probe, in placement order, what its capture cost.
    pub(super) work: Vec<ProbeWork>,
    /// Per probe, in placement order, what its capture clipped, as captured
    /// or as its entry kept it.
    pub(super) clips: Vec<ClipNote>,
    /// Per probe, in placement order, the primary rays traced again from
    /// its records, by index in capture order.
    #[cfg(test)]
    pub(super) retraced: Vec<Vec<u32>>,
    /// Per probe, in placement order, its texel notes when the scene keeps
    /// them; empty for a probe served from its entry.
    #[cfg(test)]
    pub(super) notes: Vec<Vec<TexelNote>>,
    /// Primary rays traced, one per supersample of every interior texel a
    /// trace answered.
    #[cfg(test)]
    pub(super) primary_rays: u64,
}

/// Where one probe's rows take their outcomes from.
enum Source {
    /// Trace every ray, recording each when `record`.
    Trace { record: bool, why: CaptureWhy },
    /// Rebuild from records, tracing `retrace` (ascending) again; record
    /// every ray when `rewrite`.
    Records {
        records: RecordedProbe,
        retrace: Vec<u32>,
        rewrite: bool,
    },
}

/// One probe to shade this window.
struct Work {
    index: usize,
    source: Source,
    /// The stamp of records the probe's new ones replace.
    superseded: Option<[u8; 32]>,
}

/// One probe's capture, encoded: what outlives its float rows.
struct EncodedProbe {
    colour: Vec<u8>,
    distance: Vec<u8>,
    share: ProbeShares,
    /// The faces its rays shaded, sorted: its hit-face summary's source.
    faces: Vec<u32>,
    /// Its new records, stamped with this build's geometry.
    records: Option<ProbeRecordSet>,
    work: ProbeWork,
    clip: ClipNote,
    #[cfg(test)]
    notes: Vec<TexelNote>,
    /// Rays traced again from its records, by index in capture order.
    #[cfg(test)]
    retraced: Vec<u32>,
    times: CapturePhaseTimes,
    #[cfg(test)]
    primary_rays: u64,
}

/// One probe's place in a window: served, or shaded by the work at this
/// index of the window's work list.
enum Slot {
    Served(Box<Served>, ProbeWork),
    Shaded,
}

/// Capture every probe's colour and distance tiles and light share, each
/// probe's primary rays under its exclusion (one per probe): served from
/// its cache entry, re-shaded from its records, or traced whole.
///
/// Probes run a window at a time, the window as wide as the governor's
/// permits: within it each probe is keyed and planned, served on a hit;
/// probes with records from an earlier geometry are judged row-parallel,
/// and those no edit reaches served; the rest shade with tile rows as work
/// items, so one probe spreads across workers; then each prefilters and
/// encodes, files its parts, and the window's float rows and records are
/// released before the next opens. So the stage holds at most a window of
/// probes' float rows and record sets beside the encoded section, whatever
/// the probe count. The section assembles in placement order; rows land in
/// item order and each probe's share sums merge in row order, so the bytes
/// never depend on the worker count, the window or the cache. Advances
/// [`capture_units`] progress units; the stage publishes the total.
pub(super) fn capture_probes(
    scene: &CaptureScene<'_>,
    probes: &[PlacedProbe],
    exclusions: &[ProbeExclusion<'_>],
    references: &[[f32; 3]],
    cache: Option<&ProbeCache<'_>>,
    mip_count: u32,
    control: &BakeControl,
) -> anyhow::Result<CapturedSection> {
    anyhow::ensure!(
        exclusions.len() == probes.len(),
        "{} exclusion(s) for {} probe(s)",
        exclusions.len(),
        probes.len()
    );
    let tile = scene.tile;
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
    let mut shares = Vec::with_capacity(probes.len());
    let mut times = CapturePhaseTimes::default();
    let mut work_done = Vec::with_capacity(probes.len());
    let mut clips = Vec::with_capacity(probes.len());
    #[cfg(test)]
    let mut retraced_rays = Vec::with_capacity(probes.len());
    #[cfg(test)]
    let mut notes = Vec::with_capacity(probes.len());
    #[cfg(test)]
    let mut primary_rays = 0;
    let mut start = 0;
    while start < probes.len() {
        let window = control.governor().permits().max(1);
        let end = start.saturating_add(window).min(probes.len());
        // Each probe keyed and planned, and served when its entry holds it.
        let planned: Vec<(Option<Lookup>, Plan)> = (start..end)
            .into_par_iter()
            .map(|index| {
                let Some(cache) = cache else {
                    let plan = Plan::Capture {
                        why: CaptureWhy::Uncached,
                        superseded: None,
                    };
                    return (None, plan);
                };
                let _permit = control.governor().enter();
                let (lookup, plan) = cache.plan(index, &probes[index], &exclusions[index]);
                if matches!(plan, Plan::Served(..)) {
                    control.advance_cached(probe_units(tile));
                }
                (Some(lookup), plan)
            })
            .collect();
        let (lookups, plans): (Vec<Option<Lookup>>, Vec<Plan>) = planned.into_iter().unzip();
        let (slots, works, judge_time) =
            judge_window(scene, probes, exclusions, cache, &lookups, plans, start, control)?;
        times.judge += judge_time;
        let captured = capture_window(scene, probes, exclusions, &works, references, control, mip_count, cache)?;
        if let Some(cache) = cache {
            works.par_iter().zip(&captured).for_each(|(work, probe)| {
                if let Some(lookup) = &lookups[work.index - start] {
                    let _permit = control.governor().enter();
                    cache.store(
                        lookup,
                        &exclusions[work.index],
                        &probe.faces,
                        [&probe.colour, &probe.distance],
                        &probe.share,
                        probe.clip,
                        probe.records.as_ref(),
                        work.superseded.filter(|_| probe.records.is_some()),
                    );
                }
            });
        }
        let mut captured = captured.into_iter();
        for slot in slots {
            match slot {
                Slot::Served(served, work) => {
                    colour.extend(served.colour);
                    distances.extend(served.distance);
                    shares.push(served.share);
                    work_done.push(work);
                    clips.push(served.clip);
                    #[cfg(test)]
                    {
                        retraced_rays.push(Vec::new());
                        notes.push(Vec::new());
                    }
                }
                Slot::Shaded => {
                    let probe = captured.next().expect("one capture per shaded probe");
                    colour.extend(probe.colour);
                    distances.extend(probe.distance);
                    shares.push(probe.share);
                    work_done.push(probe.work);
                    clips.push(probe.clip);
                    times.capture += probe.times.capture;
                    times.reshade += probe.times.reshade;
                    times.prefilter += probe.times.prefilter;
                    times.encode += probe.times.encode;
                    #[cfg(test)]
                    {
                        primary_rays += probe.primary_rays;
                        retraced_rays.push(probe.retraced);
                        notes.push(probe.notes);
                    }
                }
            }
        }
        start = end;
    }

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
        work: work_done,
        clips,
        #[cfg(test)]
        retraced: retraced_rays,
        #[cfg(test)]
        notes,
        #[cfg(test)]
        primary_rays,
    })
}

/// Judge the window's probes whose plan asks it, rows in parallel, and turn
/// every plan into a slot: served, or a work item the window shades. A
/// judged probe whose judgement is clean serves the entry filed under its
/// records' stamp when one is; any other re-shades, re-tracing the rays its
/// judgement names. Records rewrite, stamped with
/// this build's geometry, only when a ray re-traced against an earlier
/// stamp; a clean or shadow-only verdict keeps them.
#[allow(clippy::too_many_arguments)]
fn judge_window(
    scene: &CaptureScene<'_>,
    probes: &[PlacedProbe],
    exclusions: &[ProbeExclusion<'_>],
    cache: Option<&ProbeCache<'_>>,
    lookups: &[Option<Lookup>],
    plans: Vec<Plan>,
    start: usize,
    control: &BakeControl,
) -> anyhow::Result<(Vec<Slot>, Vec<Work>, Duration)> {
    let judging: Vec<usize> = plans
        .iter()
        .enumerate()
        .filter(|(_, plan)| matches!(plan, Plan::Judge { .. }))
        .map(|(at, _)| at)
        .collect();
    let mut judged: Vec<Judgement> = Vec::new();
    let mut elapsed = Duration::ZERO;
    if let Some(cache) = cache
        && !judging.is_empty()
    {
        let records = |at: usize| match &plans[at] {
            Plan::Judge { records, .. } => records,
            _ => unreachable!("collected above"),
        };
        let resolvers: Vec<ProbeResolver<'_>> = judging
            .iter()
            .map(|&at| {
                ProbeResolver::new(&cache.current, records(at).stamp.clone(), &exclusions[start + at])
            })
            .collect();
        let interior = scene.tile.interior();
        let items: Vec<(usize, u32)> = (0..judging.len())
            .flat_map(|slot| (0..interior).map(move |row| (slot, row)))
            .collect();
        let rows: Vec<(Judgement, Duration)> = items
            .par_iter()
            .map(|&(slot, row)| {
                let at = judging[slot];
                let _permit = control.governor().enter();
                let started = Instant::now();
                let judgement = judge_row(
                    scene,
                    &exclusions[start + at],
                    &resolvers[slot],
                    &records(at).set,
                    probes[start + at].capture_point_vec3(),
                    row,
                );
                (judgement, started.elapsed())
            })
            .collect();
        elapsed = rows.iter().map(|(_, time)| *time).sum();
        let mut rows = rows.into_iter().map(|(judgement, _)| judgement);
        judged = judging
            .iter()
            .map(|_| Judgement::of_rows(rows.by_ref().take(interior as usize)))
            .collect();
    }
    let mut judged = judged.into_iter();
    let (mut slots, mut works) = (Vec::with_capacity(plans.len()), Vec::new());
    for (at, plan) in plans.into_iter().enumerate() {
        let index = start + at;
        let (source, superseded) = match plan {
            Plan::Served(served, work) => {
                slots.push(Slot::Served(served, work));
                continue;
            }
            Plan::Capture { why, superseded } => {
                let record = cache.is_some_and(|cache| cache.admission.admits(index));
                (Source::Trace { record, why }, superseded)
            }
            Plan::Reshade(records) => (
                Source::Records {
                    records,
                    retrace: Vec::new(),
                    rewrite: false,
                },
                None,
            ),
            // With its summary read, only the entry under this build's keys
            // was missing; a clean verdict may still find the one filed
            // under the stamp's (a shadow-scope edit no segment crosses).
            Plan::Judge { records } => {
                let judgement = judged.next().expect("one judgement per judged probe");
                if judgement.is_clean()
                    && let (Some(cache), Some(lookup)) = (cache, &lookups[at])
                    && let Some(served) = cache.serve_judged(
                        lookup,
                        &exclusions[index],
                        &records.stamp,
                        &judgement.faces,
                    )
                {
                    control.advance_cached(probe_units(scene.tile));
                    slots.push(Slot::Served(Box::new(served), ProbeWork::HitJudged));
                    continue;
                }
                let stamp = records.set.stamp;
                let rewrite = matches!(records.stamp, Stamp::Since(_)) && !judgement.retrace.is_empty();
                (
                    Source::Records {
                        records,
                        retrace: judgement.retrace,
                        rewrite,
                    },
                    rewrite.then_some(stamp),
                )
            }
        };
        slots.push(Slot::Shaded);
        works.push(Work {
            index,
            source,
            superseded,
        });
    }
    Ok((slots, works, elapsed))
}

/// Row `row` of `probe`, its outcomes from `source`.
fn row_with(
    scene: &CaptureScene<'_>,
    probe: &PlacedProbe,
    exclusion: &ProbeExclusion<'_>,
    row: u32,
    references: &[[f32; 3]],
    source: &mut impl OutcomeSource,
) -> anyhow::Result<RowCapture> {
    capture_row_with(
        scene,
        probe.capture_point_vec3(),
        ShareHemisphere::of(&probe.facing),
        exclusion,
        row,
        references,
        source,
    )
}

/// The window's `works`, captured row-parallel, then each prefiltered and
/// encoded; returns them encoded, in order, their float rows and records
/// dropped.
#[allow(clippy::too_many_arguments)]
fn capture_window(
    scene: &CaptureScene<'_>,
    probes: &[PlacedProbe],
    exclusions: &[ProbeExclusion<'_>],
    works: &[Work],
    references: &[[f32; 3]],
    control: &BakeControl,
    mip_count: u32,
    cache: Option<&ProbeCache<'_>>,
) -> anyhow::Result<Vec<EncodedProbe>> {
    let interior = scene.tile.interior();
    let per_row = rays_per_row(interior);
    let resolvers: Vec<Option<ProbeResolver<'_>>> = works
        .iter()
        .map(|work| match (&work.source, cache) {
            (Source::Records { records, .. }, Some(cache)) => Some(ProbeResolver::new(
                &cache.current,
                records.stamp.clone(),
                &exclusions[work.index],
            )),
            _ => None,
        })
        .collect();
    let items: Vec<(usize, u32)> = (0..works.len())
        .flat_map(|slot| (0..interior).map(move |row| (slot, row)))
        .collect();
    let rows = items
        .par_iter()
        .map(|&(slot, row)| {
            let work = &works[slot];
            let probe = &probes[work.index];
            let exclusion = &exclusions[work.index];
            let _permit = control.governor().enter();
            let started = Instant::now();
            let (captured, row_work) = match &work.source {
                Source::Trace { record: false, .. } => (row_with(scene, probe, exclusion, row, references, &mut Traced)?, RowWork::default()),
                Source::Trace { record: true, .. } => {
                    let mut source = Recording {
                        records: RowRecords::default(),
                    };
                    let captured = row_with(scene, probe, exclusion, row, references, &mut source)?;
                    let row_work = RowWork {
                        traced: Vec::new(),
                        records: Some(source.records),
                    };
                    (captured, row_work)
                }
                Source::Records {
                    records,
                    retrace,
                    rewrite,
                } => {
                    let resolver = resolvers[slot].as_ref().expect("built for every records source");
                    let mut source = Recorded::new(
                        resolver,
                        records.set.row(row),
                        row * per_row,
                        retrace,
                        *rewrite,
                    );
                    let captured = row_with(scene, probe, exclusion, row, references, &mut source)?;
                    (captured, source.finish())
                }
            };
            control.advance_fresh(1);
            Ok((captured, row_work, started.elapsed()))
        })
        .collect::<anyhow::Result<Vec<(RowCapture, RowWork, Duration)>>>()?;
    let stamp = cache.map(|cache| cache.current.stamp());
    let encoded = rows
        .into_par_iter()
        .chunks(interior.max(1) as usize)
        .zip(works.par_iter())
        .map(|(rows, work)| {
            let probe = &probes[work.index];
            let _permit = control.governor().enter();
            let texels: Vec<&[glam::Vec3]> =
                rows.iter().map(|(row, ..)| row.texels.as_slice()).collect();
            let (colour, chain) =
                encode_colour_chain_timed(&texels, mip_count, ShareHemisphere::of(&probe.facing));
            let started = Instant::now();
            let distance_rows: Vec<&[f32]> =
                rows.iter().map(|(row, ..)| row.distances.as_slice()).collect();
            let distance = encode_distance_tile(&distance_rows);
            let mut share = ShareSums::default();
            let mut faces = Vec::new();
            let mut clipped = 0;
            for (row, ..) in &rows {
                share.merge(&row.shares);
                faces.extend_from_slice(&row.faces);
                clipped += row.clipped;
            }
            #[cfg(test)]
            let notes = rows
                .iter()
                .flat_map(|(row, ..)| row.notes.iter().copied())
                .collect();
            faces.sort_unstable();
            faces.dedup();
            let shading: Duration = rows.iter().map(|(.., elapsed)| *elapsed).sum();
            #[cfg(test)]
            let primary_rays = rows.iter().map(|(row, ..)| row.primary_rays).sum();
            let mut retraced = Vec::new();
            let mut row_records = Vec::new();
            for (_, row_work, _) in rows {
                retraced.extend(row_work.traced);
                row_records.extend(row_work.records);
            }
            let records = match (stamp, row_records.len() == interior as usize) {
                (Some(stamp), true) => ProbeRecordSet::of_rows(stamp, interior, row_records),
                _ => None,
            };
            let (work_done, capture, reshade) = match &work.source {
                Source::Trace { why, .. } => (ProbeWork::CapturedWhole(*why), shading, Duration::ZERO),
                Source::Records { .. } if retraced.is_empty() => {
                    (ProbeWork::Reshaded, Duration::ZERO, shading)
                }
                Source::Records { .. } => (
                    ProbeWork::PartlyRetraced {
                        rays: retraced.len() as u64,
                    },
                    Duration::ZERO,
                    shading,
                ),
            };
            // The colour-mip prefilter and encode: one unit per probe.
            control.advance_fresh(1);
            EncodedProbe {
                colour,
                distance,
                share: share.finish(references),
                faces,
                records,
                work: work_done,
                clip: ClipNote {
                    clipped,
                    rays: u64::from(per_row) * u64::from(interior),
                    time: shading,
                },
                #[cfg(test)]
                notes,
                #[cfg(test)]
                retraced,
                times: CapturePhaseTimes {
                    capture,
                    reshade,
                    judge: Duration::ZERO,
                    prefilter: chain.prefilter,
                    encode: chain.encode + started.elapsed(),
                },
                #[cfg(test)]
                primary_rays,
            }
        })
        .collect();
    Ok(encoded)
}
