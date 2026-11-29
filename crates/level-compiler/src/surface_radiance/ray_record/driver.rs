// POSTRETRO_RAY_RECORD_PROBE: record a cold bake's SH ray records, or verify an edited build against them.
// See: context/lib/development_guide.md §6.4 · context/plans/in-progress/local-edit-warm-builds/plan.md (Task 1)
//
// Off by default and read once per process. It traces beside the bake, never
// inside it, so no output byte depends on it, and a build without the
// variable pays one environment read.

use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use rayon::prelude::*;

use super::super::patches::PatchSet;
use super::baseline::{Baseline, FaceRecord, ProbeEntry};
use super::record::{
    PatchRays, PatchSampleKey, ProbeRays, ProbeSampleKey, RayRecord, TriangleBox, extent,
    geometry_digest, triangle_boxes,
};
use crate::bake_control::BakeControl;
use crate::geometry::GeometryResult;
use crate::sh_bake::{
    Hit, RaytracingCtx, ShBakeCtx, ShConfig, bounce_hit, gather_hit, probe_grid_layout,
};

mod edit_report;
mod verify;

const PROBE_ENV: &str = "POSTRETRO_RAY_RECORD_PROBE";
const BASELINE_FILE: &str = "baseline.rec";

/// Patches one governed work item traces, as the later bounces chunk them.
const PATCHES_PER_CHUNK: usize = 256;
/// Probes one governed work item traces.
const PROBES_PER_CHUNK: usize = 64;

#[derive(Clone, Debug, PartialEq, Eq)]
enum Request {
    Record(PathBuf),
    Verify(PathBuf),
}

/// The request in `value`: `record:<dir>` or `verify:<dir>`.
fn parse_request(value: &str) -> Option<Request> {
    let (mode, dir) = value.trim().split_once(':')?;
    let dir = PathBuf::from(dir);
    if dir.as_os_str().is_empty() {
        return None;
    }
    match mode {
        "record" => Some(Request::Record(dir)),
        "verify" => Some(Request::Verify(dir)),
        _ => None,
    }
}

fn requested() -> Option<Request> {
    let value = std::env::var(PROBE_ENV).ok()?;
    let request = parse_request(&value);
    if request.is_none() {
        log::warn!(
            "[RayRecord] {PROBE_ENV}={value:?} is neither record:<dir> nor verify:<dir>; \
             the ray-record probe stays off"
        );
    }
    request
}

/// Run the ray-record measurement probe when [`PROBE_ENV`] asks for it:
/// before the SH base bake, over the same patches, probe layout and tree.
/// `record:<dir>` traces every fixed later-bounce and gather ray once and
/// writes the records with the triangle and face sets to `<dir>`;
/// `verify:<dir>` judges every ray of this build against that baseline and
/// writes a report beside it. `face_brushes` names each pre-cut face's
/// source brush. A failure warns and leaves the build as it was.
pub(crate) fn run_ray_record_probe(
    ctx: &ShBakeCtx<'_>,
    config: &ShConfig,
    patches: &PatchSet,
    face_brushes: &[Option<u32>],
    control: &BakeControl,
) {
    let Some(request) = requested() else {
        return;
    };
    let started = Instant::now();
    let inputs = ProbeInputs {
        ctx,
        config,
        patches,
        face_brushes,
        control,
    };
    let outcome = match &request {
        Request::Record(dir) => record(&inputs, dir),
        Request::Verify(dir) => verify::verify(&inputs, dir),
    };
    match outcome {
        Ok(report) => log::warn!(
            "[RayRecord] {:?} done in {:.1} s: {}",
            request,
            started.elapsed().as_secs_f64(),
            report.display()
        ),
        Err(error) => log::warn!("[RayRecord] {request:?} failed: {error}"),
    }
}

struct ProbeInputs<'a, 'c> {
    ctx: &'a ShBakeCtx<'c>,
    config: &'a ShConfig,
    patches: &'a PatchSet,
    face_brushes: &'a [Option<u32>],
    control: &'a BakeControl,
}

/// Trace every fixed ray once and write the baseline: the cold trace whose
/// time the re-evaluation is measured against.
fn record(inputs: &ProbeInputs<'_, '_>, dir: &Path) -> io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let ray_ctx = inputs.ctx.ray_ctx();
    let geometry = inputs.ctx.geometry;
    let layout = probe_grid_layout(inputs.ctx, inputs.config);
    let triangles = triangle_boxes(geometry);
    let faces = face_records(geometry, &triangles, inputs.face_brushes);

    let patch_rays = PatchRays::new();
    let started = Instant::now();
    let (patch_records, patch_busy) =
        trace_patch_records(&ray_ctx, inputs.patches, &patch_rays, inputs.control);
    let patch_wall = started.elapsed();

    let probe_rays = ProbeRays::new();
    let probes: Vec<ProbeEntry> = (0..layout.probe_positions.len())
        .map(|probe| ProbeEntry {
            key: ProbeSampleKey::of(&layout, probe),
            valid: layout.validity[probe] != 0,
        })
        .collect();
    let valid: Vec<usize> = (0..probes.len()).filter(|&p| probes[p].valid).collect();
    let started = Instant::now();
    let (probe_records, probe_busy) = trace_probe_records(
        &ray_ctx,
        &valid,
        |probe| ProbeRays::origin(&layout, probe),
        &probe_rays,
        inputs.control,
    );
    let probe_wall = started.elapsed();

    let ids: Vec<_> = triangles.iter().map(|t| t.id).collect();
    let baseline = Baseline {
        digest: geometry_digest(&ids),
        extent: extent(&triangles),
        probe_spacing: inputs.config.probe_spacing,
        triangles,
        faces,
        patch_rays: patch_rays.per_patch() as u32,
        patch_keys: inputs
            .patches
            .patches()
            .iter()
            .map(|patch| PatchSampleKey::of(geometry, patch))
            .collect(),
        patch_records,
        probe_rays: probe_rays.per_probe() as u32,
        probes,
        probe_records,
    };
    baseline.write(&dir.join(BASELINE_FILE))?;

    let report = dir.join("record-report.txt");
    let misses = |records: &[RayRecord]| records.iter().filter(|r| r.is_miss()).count();
    let lines = [
        format!("baseline digest {}", hex(&baseline.digest)),
        format!(
            "triangles {}, faces {}",
            baseline.triangles.len(),
            baseline.faces.len()
        ),
        format!(
            "patches {} x {} rays = {} rays ({} misses)",
            baseline.patch_keys.len(),
            baseline.patch_rays,
            baseline.patch_records.len(),
            misses(&baseline.patch_records)
        ),
        format!(
            "probes {} laid out, {} valid x {} rays = {} rays ({} misses)",
            baseline.probes.len(),
            valid.len(),
            baseline.probe_rays,
            baseline.probe_records.len(),
            misses(&baseline.probe_records)
        ),
        format!(
            "record bytes raw at 4 B per ray: {} ({:.1} MiB); patch {} B, probe {} B",
            baseline.record_bytes(),
            baseline.record_bytes() as f64 / (1u64 << 20) as f64,
            baseline.patch_records.len() * 4,
            baseline.probe_records.len() * 4
        ),
        format!(
            "cold trace, one pass over every fixed ray: patch {} wall / {} busy, \
             probe {} wall / {} busy",
            seconds(patch_wall),
            seconds(patch_busy),
            seconds(probe_wall),
            seconds(probe_busy)
        ),
    ];
    std::fs::write(&report, lines.join("\n") + "\n")?;
    Ok(report)
}

/// Every patch's later-bounce records, patch by patch in set order, and
/// the summed busy time of the work items that traced them.
fn trace_patch_records(
    ctx: &RaytracingCtx<'_>,
    patches: &PatchSet,
    rays: &PatchRays,
    control: &BakeControl,
) -> (Vec<RayRecord>, Duration) {
    let per = rays.per_patch();
    let mut records = vec![RayRecord::MISS; patches.len() * per];
    let busy = records
        .par_chunks_mut(per * PATCHES_PER_CHUNK)
        .zip(patches.patches().par_chunks(PATCHES_PER_CHUNK))
        .map(|(out, chunk)| {
            let _permit = control.governor().enter();
            let started = Instant::now();
            let mut slots = out.iter_mut();
            for patch in chunk {
                for (origin, dir) in rays.of(patch) {
                    let slot = slots.next().expect("one slot per ray");
                    *slot = record_of(ctx, bounce_hit(ctx, origin, dir));
                }
            }
            started.elapsed()
        })
        .sum();
    (records, busy)
}

/// Every listed probe's gather records, probe by probe in `probes` order,
/// and the summed busy time of the work items that traced them.
fn trace_probe_records(
    ctx: &RaytracingCtx<'_>,
    probes: &[usize],
    origin_of: impl Fn(usize) -> glam::Vec3 + Sync,
    rays: &ProbeRays,
    control: &BakeControl,
) -> (Vec<RayRecord>, Duration) {
    let per = rays.per_probe();
    let mut records = vec![RayRecord::MISS; probes.len() * per];
    let busy = records
        .par_chunks_mut(per * PROBES_PER_CHUNK)
        .zip(probes.par_chunks(PROBES_PER_CHUNK))
        .map(|(out, chunk)| {
            let _permit = control.governor().enter();
            let started = Instant::now();
            let mut slots = out.iter_mut();
            for &probe in chunk {
                for (origin, dir) in rays.of(origin_of(probe)) {
                    let slot = slots.next().expect("one slot per ray");
                    *slot = record_of(ctx, gather_hit(ctx, origin, dir));
                }
            }
            started.elapsed()
        })
        .sum();
    (records, busy)
}

fn record_of(ctx: &RaytracingCtx<'_>, hit: Option<Hit>) -> RayRecord {
    RayRecord::of(hit.map(|hit| ctx.geometry.triangle_id(hit.triangle)))
}

/// Every face with its identity, source brush and exact box.
fn face_records(
    geometry: &GeometryResult,
    triangles: &[TriangleBox],
    face_brushes: &[Option<u32>],
) -> Vec<FaceRecord> {
    let mut faces: Vec<FaceRecord> = (0..geometry.face_index_ranges.len())
        .map(|face| FaceRecord {
            id: geometry.face_id(face),
            brush: face_brushes.get(face).copied().flatten(),
            min: [f32::INFINITY; 3],
            max: [f32::NEG_INFINITY; 3],
        })
        .collect();
    for triangle in triangles {
        let face = &mut faces[geometry.face_of_triangle(triangle.offset)];
        for axis in 0..3 {
            face.min[axis] = face.min[axis].min(triangle.min[axis]);
            face.max[axis] = face.max[axis].max(triangle.max[axis]);
        }
    }
    faces
}

fn seconds(duration: Duration) -> String {
    format!("{:.2} s", duration.as_secs_f64())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::{Request, parse_request};
    use std::path::PathBuf;

    #[test]
    fn ray_record_probe_request_parses_record_and_verify_and_refuses_the_rest() {
        assert_eq!(
            parse_request("record:/tmp/a"),
            Some(Request::Record(PathBuf::from("/tmp/a")))
        );
        assert_eq!(
            parse_request(" verify:/tmp/b "),
            Some(Request::Verify(PathBuf::from("/tmp/b")))
        );
        for malformed in ["", "record", "record:", "replay:/tmp/a", "/tmp/a"] {
            assert_eq!(parse_request(malformed), None, "{malformed:?}");
        }
    }
}
