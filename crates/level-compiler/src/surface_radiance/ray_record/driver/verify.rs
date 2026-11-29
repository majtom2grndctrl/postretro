// Verify mode: judge every ray of an edited build against a baseline's records, and time it.
// See: context/plans/in-progress/local-edit-warm-builds/plan.md (Task 1)

use std::collections::HashMap;
use std::fmt::Write as _;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use glam::Vec3;
use rayon::prelude::*;

use super::super::baseline::Baseline;
use super::super::record::{
    PatchRays, PatchSampleKey, ProbeRays, ProbeSampleKey, RayRecord, extent, geometry_digest,
    triangle_boxes,
};
use super::super::resolve::TriangleResolver;
use super::super::retrace::{ChangedTriangles, RetraceReason, crosses_changed, reevaluate};
use super::{BASELINE_FILE, PATCHES_PER_CHUNK, PROBES_PER_CHUNK, ProbeInputs, face_records, hex};
use crate::sh_bake::{
    Hit, RaytracingCtx, bounce_hit, gather_hit, lifted_origin, probe_grid_layout, validity_diff,
};

/// Ways a re-evaluated answer can differ from a fresh trace of the same ray.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mismatch {
    TriangleDiffers,
    DistanceNotExact,
    MissHitFlip,
    /// Same triangle and distance, but the point, normal or texture differs.
    OtherField,
}

const MISMATCH_KINDS: [Mismatch; 4] = [
    Mismatch::TriangleDiffers,
    Mismatch::DistanceNotExact,
    Mismatch::MissHitFlip,
    Mismatch::OtherField,
];

const EXAMPLES_PER_KIND: usize = 12;

/// One kind of sample's verify counts and busy times.
#[derive(Default)]
struct Tally {
    samples: u64,
    rays: u64,
    samples_retracing: u64,
    samples_crossing: u64,
    /// Samples with a ray whose segment to its current hit (or whose whole
    /// ray, for `line`) meets the box around every changed triangle:
    /// research's coarser crossing count.
    samples_region_segment: u64,
    samples_region_line: u64,
    retrace: [u64; RetraceReason::ALL.len()],
    reused: u64,
    reused_misses: u64,
    mismatches: [u64; MISMATCH_KINDS.len()],
    examples: Vec<(Mismatch, String)>,
    /// Re-traced rays with a record, by whether the fresh answer kept it.
    retraced_kept: u64,
    retraced_moved: u64,
    reevaluate: Duration,
    predicate: Duration,
    fresh: Duration,
    retrace_time: Duration,
}

impl Tally {
    fn merge(mut self, other: Self) -> Self {
        self.samples += other.samples;
        self.rays += other.rays;
        self.samples_retracing += other.samples_retracing;
        self.samples_crossing += other.samples_crossing;
        self.samples_region_segment += other.samples_region_segment;
        self.samples_region_line += other.samples_region_line;
        for (a, b) in self.retrace.iter_mut().zip(other.retrace) {
            *a += b;
        }
        self.reused += other.reused;
        self.reused_misses += other.reused_misses;
        for (a, b) in self.mismatches.iter_mut().zip(other.mismatches) {
            *a += b;
        }
        for example in other.examples {
            let kept = self
                .examples
                .iter()
                .filter(|(k, _)| *k == example.0)
                .count();
            if kept < EXAMPLES_PER_KIND {
                self.examples.push(example);
            }
        }
        self.retraced_kept += other.retraced_kept;
        self.retraced_moved += other.retraced_moved;
        self.reevaluate += other.reevaluate;
        self.predicate += other.predicate;
        self.fresh += other.fresh;
        self.retrace_time += other.retrace_time;
        self
    }
}

/// One sample's rays and what the baseline holds for it.
struct Sample<'b> {
    label: String,
    rays: Vec<(Vec3, Vec3)>,
    records: Result<&'b [RayRecord], RetraceReason>,
}

type Trace = fn(&RaytracingCtx<'_>, Vec3, Vec3) -> Option<Hit>;

struct Judge<'a, 'c> {
    ctx: &'a RaytracingCtx<'c>,
    resolver: &'a TriangleResolver,
    changed: &'a ChangedTriangles,
    trace: Trace,
}

impl Judge<'_, '_> {
    /// Judge one work item's samples. Each phase runs over the whole item
    /// and is timed alone: re-evaluation (resolve and re-intersect), the
    /// crossing test, a fresh trace of the rays it keeps, and a fresh trace
    /// of the rays it re-traces.
    fn chunk(&self, samples: &[Sample<'_>]) -> Tally {
        let mut tally = Tally::default();
        let rays: Vec<(usize, u32, Vec3, Vec3, Option<RayRecord>)> = samples
            .iter()
            .enumerate()
            .flat_map(|(s, sample)| {
                sample.rays.iter().enumerate().map(move |(r, &(o, d))| {
                    let record = sample.records.ok().map(|records| records[r]);
                    (s, r as u32, o, d, record)
                })
            })
            .collect();
        tally.samples = samples.len() as u64;
        tally.rays = rays.len() as u64;

        let started = Instant::now();
        let mut verdicts: Vec<Result<Option<Hit>, RetraceReason>> = rays
            .iter()
            .map(|&(s, _, origin, dir, record)| match record {
                Some(record) => {
                    reevaluate(self.ctx, self.resolver, self.changed, record, origin, dir)
                }
                None => Err(samples[s].records.expect_err("a sample without records")),
            })
            .collect();
        tally.reevaluate = started.elapsed();

        let started = Instant::now();
        for (verdict, &(_, _, origin, dir, _)) in verdicts.iter_mut().zip(&rays) {
            if let Ok(answer) = verdict
                && crosses_changed(self.changed, answer.as_ref(), origin, dir)
            {
                *verdict = Err(RetraceReason::Crossing);
            }
        }
        tally.predicate = started.elapsed();

        let started = Instant::now();
        let fresh: Vec<Option<Option<Hit>>> = verdicts
            .iter()
            .zip(&rays)
            .map(|(verdict, &(_, _, origin, dir, _))| {
                verdict.is_ok().then(|| (self.trace)(self.ctx, origin, dir))
            })
            .collect();
        tally.fresh = started.elapsed();

        let started = Instant::now();
        let retraced: Vec<Option<Option<Hit>>> = verdicts
            .iter()
            .zip(&rays)
            .map(|(verdict, &(_, _, origin, dir, _))| {
                verdict
                    .is_err()
                    .then(|| (self.trace)(self.ctx, origin, dir))
            })
            .collect();
        tally.retrace_time = started.elapsed();

        let mut retracing = vec![false; samples.len()];
        let mut crossing = vec![false; samples.len()];
        for (k, verdict) in verdicts.iter().enumerate() {
            let (s, ray, _, _, record) = rays[k];
            match verdict {
                Ok(answer) => {
                    tally.reused += 1;
                    tally.reused_misses += u64::from(answer.is_none());
                    let fresh = fresh[k].as_ref().expect("a kept ray is traced fresh");
                    if let Some(kind) = compare(answer.as_ref(), fresh.as_ref()) {
                        tally.mismatches[kind as usize] += 1;
                        if tally
                            .examples
                            .iter()
                            .filter(|(seen, _)| *seen == kind)
                            .count()
                            < EXAMPLES_PER_KIND
                        {
                            tally.examples.push((
                                kind,
                                describe(self.ctx, &samples[s].label, ray, answer, fresh),
                            ));
                        }
                    }
                }
                Err(reason) => {
                    tally.retrace[*reason as usize] += 1;
                    retracing[s] = true;
                    crossing[s] |= *reason == RetraceReason::Crossing;
                    if let Some(record) = record {
                        let fresh = retraced[k].as_ref().expect("a re-traced ray is traced");
                        let now = RayRecord::of(
                            fresh
                                .as_ref()
                                .map(|h| self.ctx.geometry.triangle_id(h.triangle)),
                        );
                        if now == record {
                            tally.retraced_kept += 1;
                        } else {
                            tally.retraced_moved += 1;
                        }
                    }
                }
            }
        }
        let mut region_segment = vec![false; samples.len()];
        let mut region_line = vec![false; samples.len()];
        for (k, &(s, _, origin, dir, _)) in rays.iter().enumerate() {
            let answer = fresh[k]
                .as_ref()
                .or(retraced[k].as_ref())
                .expect("every ray traced");
            let lifted = lifted_origin(origin, dir);
            let bound = answer.as_ref().map_or(f32::INFINITY, |hit| hit.distance);
            region_segment[s] |= self.changed.crosses_region(lifted, dir, bound);
            region_line[s] |= self.changed.crosses_region(lifted, dir, f32::INFINITY);
        }
        tally.samples_region_segment = region_segment.iter().filter(|&&r| r).count() as u64;
        tally.samples_region_line = region_line.iter().filter(|&&r| r).count() as u64;
        tally.samples_retracing = retracing.iter().filter(|&&r| r).count() as u64;
        tally.samples_crossing = crossing.iter().filter(|&&c| c).count() as u64;
        tally
    }
}

/// How a re-evaluated answer differs from the fresh one, if it does.
fn compare(record: Option<&Hit>, fresh: Option<&Hit>) -> Option<Mismatch> {
    match (record, fresh) {
        (None, None) => None,
        (Some(_), None) | (None, Some(_)) => Some(Mismatch::MissHitFlip),
        (Some(a), Some(b)) => {
            if a.triangle != b.triangle {
                Some(Mismatch::TriangleDiffers)
            } else if a.distance.to_bits() != b.distance.to_bits() {
                Some(Mismatch::DistanceNotExact)
            } else if a.texture_index != b.texture_index
                || a.point.to_array().map(f32::to_bits) != b.point.to_array().map(f32::to_bits)
                || a.normal.to_array().map(f32::to_bits) != b.normal.to_array().map(f32::to_bits)
            {
                Some(Mismatch::OtherField)
            } else {
                None
            }
        }
    }
}

fn describe(
    ctx: &RaytracingCtx<'_>,
    sample: &str,
    ray: u32,
    record: &Option<Hit>,
    fresh: &Option<Hit>,
) -> String {
    let hit = |hit: &Option<Hit>| match hit {
        None => "miss".to_owned(),
        Some(h) => format!(
            "tri@{} {:?} d={:e} ({:#010x})",
            h.triangle,
            ctx.geometry.triangle_id(h.triangle),
            h.distance,
            h.distance.to_bits()
        ),
    };
    format!(
        "{sample} ray {ray}: record {} | fresh {}",
        hit(record),
        hit(fresh)
    )
}

pub(super) fn verify(inputs: &ProbeInputs<'_, '_>, dir: &Path) -> io::Result<PathBuf> {
    let started = Instant::now();
    let baseline = Baseline::read(&dir.join(BASELINE_FILE))?;
    let read_time = started.elapsed();
    let ray_ctx = inputs.ctx.ray_ctx();
    let geometry = inputs.ctx.geometry;
    let current = triangle_boxes(geometry);
    let current_ids: Vec<_> = current.iter().map(|t| t.id).collect();
    let digest = geometry_digest(&current_ids);
    let changed = ChangedTriangles::between(
        &baseline.triangles,
        &current,
        extent(&baseline.triangles).max(extent(&current)),
    );
    let resolver = TriangleResolver::new(&current);
    let judge = Judge {
        ctx: &ray_ctx,
        resolver: &resolver,
        changed: &changed,
        trace: bounce_hit,
    };

    // Patches: the baseline's records by sample key, the first of equal keys.
    let mut patch_index: HashMap<PatchSampleKey, usize> = HashMap::new();
    for (k, key) in baseline.patch_keys.iter().enumerate() {
        patch_index.entry(*key).or_insert(k);
    }
    let patch_rays = PatchRays::new();
    let per_patch = baseline.patch_rays as usize;
    let patch_started = Instant::now();
    let patch_tally = inputs
        .patches
        .patches()
        .par_chunks(PATCHES_PER_CHUNK)
        .map(|chunk| {
            let _permit = inputs.control.governor().enter();
            let samples: Vec<Sample<'_>> = chunk
                .iter()
                .map(|patch| {
                    let key = PatchSampleKey::of(geometry, patch);
                    Sample {
                        label: format!("patch {key:?}"),
                        rays: patch_rays.of(patch).collect(),
                        records: patch_index
                            .get(&key)
                            .map(|&k| &baseline.patch_records[k * per_patch..(k + 1) * per_patch])
                            .ok_or(RetraceReason::NewSample),
                    }
                })
                .collect();
            judge.chunk(&samples)
        })
        .collect::<Vec<_>>()
        .into_iter()
        .fold(Tally::default(), Tally::merge);
    let patch_wall = patch_started.elapsed();

    // Probes: the baseline's valid probes' record offsets by lattice
    // coordinate, which names one position only at the baseline's spacing.
    if baseline.probe_spacing.to_bits() != inputs.config.probe_spacing.to_bits() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "baseline probe spacing {} differs from this build's {}",
                baseline.probe_spacing, inputs.config.probe_spacing
            ),
        ));
    }
    let layout = probe_grid_layout(inputs.ctx, inputs.config);
    let per_probe = baseline.probe_rays as usize;
    let mut probe_index: HashMap<ProbeSampleKey, Option<usize>> = HashMap::new();
    let mut next = 0;
    for probe in &baseline.probes {
        let offset = probe.valid.then(|| {
            next += 1;
            next - 1
        });
        probe_index.entry(probe.key).or_insert(offset);
    }
    let valid: Vec<usize> = (0..layout.probe_positions.len())
        .filter(|&p| layout.validity[p] != 0)
        .collect();
    let lost_validity = validity_diff(
        baseline.probes.iter().map(|p| (p.key.0, p.valid)),
        layout.probe_set(),
    )
    .lost
    .len();
    let probe_rays = ProbeRays::new();
    let probe_judge = Judge {
        trace: gather_hit,
        ..judge
    };
    let probe_started = Instant::now();
    let probe_tally = valid
        .par_chunks(PROBES_PER_CHUNK)
        .map(|chunk| {
            let _permit = inputs.control.governor().enter();
            let samples: Vec<Sample<'_>> = chunk
                .iter()
                .map(|&probe| {
                    let origin = ProbeRays::origin(&layout, probe);
                    let key = ProbeSampleKey::of(&layout, probe);
                    let records = match probe_index.get(&key) {
                        None => Err(RetraceReason::NewSample),
                        Some(None) => Err(RetraceReason::ValidityChanged),
                        Some(Some(k)) => {
                            Ok(&baseline.probe_records[k * per_probe..(k + 1) * per_probe])
                        }
                    };
                    Sample {
                        label: format!("probe at {origin}"),
                        rays: probe_rays.of(origin).collect(),
                        records,
                    }
                })
                .collect();
            probe_judge.chunk(&samples)
        })
        .collect::<Vec<_>>()
        .into_iter()
        .fold(Tally::default(), Tally::merge);
    let probe_wall = probe_started.elapsed();

    let faces = face_records(geometry, &current, inputs.face_brushes);
    let mut out = String::new();
    let _ = writeln!(
        out,
        "baseline digest {} -> current {}{}",
        hex(&baseline.digest),
        hex(&digest),
        if baseline.digest == digest {
            " (same)"
        } else {
            ""
        }
    );
    let _ = writeln!(
        out,
        "triangles {} -> {}; changed: {} removed + {} added; box pad {:e} m; \
         ambiguous truncated ids among current triangles {}",
        baseline.triangles.len(),
        current.len(),
        changed.removed(),
        changed.added(),
        changed.pad(),
        resolver.ambiguous_ids()
    );
    let _ = writeln!(
        out,
        "record bytes raw at 4 B per ray (baseline): {} ({:.1} MiB); read in {:.2} s",
        baseline.record_bytes(),
        baseline.record_bytes() as f64 / (1u64 << 20) as f64,
        read_time.as_secs_f64()
    );
    write_tally(
        &mut out,
        "patch later-bounce rays",
        &patch_tally,
        patch_wall,
    );
    let _ = writeln!(
        out,
        "  probes valid in the baseline, invalid now (trace nothing): {lost_validity}"
    );
    write_tally(&mut out, "probe gather rays", &probe_tally, probe_wall);
    super::edit_report::write_face_diff(&mut out, &baseline.faces, &faces);
    super::edit_report::write_light_reach(&mut out, inputs, &baseline.faces, &faces);

    let report = dir.join("verify-report.txt");
    std::fs::write(&report, out)?;
    Ok(report)
}

fn write_tally(out: &mut String, label: &str, tally: &Tally, wall: Duration) {
    let retraced: u64 = tally.retrace.iter().sum();
    let _ = writeln!(
        out,
        "{label}: {} samples, {} rays; re-trace set {} rays over {} samples \
         ({} samples with a crossing ray); re-evaluated {} rays ({} misses)",
        tally.samples,
        tally.rays,
        retraced,
        tally.samples_retracing,
        tally.samples_crossing,
        tally.reused,
        tally.reused_misses
    );
    let _ = writeln!(
        out,
        "  samples with a ray meeting the box around every changed triangle: {} by the segment \
         to its hit, {} by the whole ray",
        tally.samples_region_segment, tally.samples_region_line
    );
    for reason in RetraceReason::ALL {
        let count = tally.retrace[reason as usize];
        if count > 0 {
            let _ = writeln!(out, "  re-trace, {}: {count}", reason.label());
        }
    }
    let _ = writeln!(
        out,
        "  re-traced rays with a record: answer kept {}, answer moved {}",
        tally.retraced_kept, tally.retraced_moved
    );
    for kind in MISMATCH_KINDS {
        let _ = writeln!(
            out,
            "  mismatch, {kind:?}: {}",
            tally.mismatches[kind as usize]
        );
    }
    for (_, example) in &tally.examples {
        let _ = writeln!(out, "    {example}");
    }
    let secs = |d: Duration| d.as_secs_f64();
    let _ = writeln!(
        out,
        "  busy time: re-evaluate {:.3} s + crossing test {:.3} s = {:.3} s, against a fresh \
         trace of the same rays {:.3} s ({:.1}x); re-trace set traced {:.3} s; pass wall {:.2} s",
        secs(tally.reevaluate),
        secs(tally.predicate),
        secs(tally.reevaluate + tally.predicate),
        secs(tally.fresh),
        secs(tally.fresh) / secs(tally.reevaluate + tally.predicate).max(1e-9),
        secs(tally.retrace_time),
        secs(wall)
    );
}
