// Reflection-probe record judge: which of a probe's primary rays an edit reaches, and whether one of their shadow segments crosses it.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality: What re-traces, Reflection-probe locality)

use std::cell::Cell;

use glam::Vec3;

use super::record::{ProbeRecordSet, rays_per_row};
use super::resolve::{ProbeResolver, primary_bound};
use crate::ray_traversal::AtSky;
use crate::reflection_probes::capture::{SUPERSAMPLE_OFFSETS, octahedral_direction, sample_uv};
use crate::reflection_probes::capture_exclusion::ProbeExclusion;
use crate::reflection_probes::shading::CaptureScene;

/// One probe's records judged against the triangles changed since they were
/// traced.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(in crate::reflection_probes) struct Judgement {
    /// Rays to trace again, by index in capture order, ascending: those whose
    /// primary segment meets a changed triangle's padded box, and those whose
    /// record no longer resolves.
    pub(in crate::reflection_probes) retrace: Vec<u32>,
    /// Whether a shadow segment a cold capture would trace from a ray kept
    /// meets a changed triangle's padded box.
    pub(in crate::reflection_probes) shadow: bool,
    /// The faces the kept rays shade, sorted and deduplicated: the summary
    /// when no ray re-traces.
    pub(in crate::reflection_probes) faces: Vec<u32>,
}

impl Judgement {
    /// Nothing the edit changed reaches the probe: its tiles stand.
    pub(in crate::reflection_probes) fn is_clean(&self) -> bool {
        self.retrace.is_empty() && !self.shadow
    }

    /// The judgements of a probe's rows, in row order.
    pub(in crate::reflection_probes) fn of_rows(rows: impl IntoIterator<Item = Self>) -> Self {
        let mut out = Self::default();
        for row in rows {
            out.retrace.extend(row.retrace);
            out.shadow |= row.shadow;
            out.faces.extend(row.faces);
        }
        out.faces.sort_unstable();
        out.faces.dedup();
        out
    }
}

/// Judge row `row` of a probe's `records` from `capture_point`. Each
/// recorded ray is rebuilt; it re-traces when its record no longer resolves
/// or its primary segment ([`primary_bound`]) meets a changed triangle's
/// padded box. A kept ray's shadow segments are those its shading would
/// trace, asked through the same sdf selection and culls
/// ([`CaptureScene::sdf_direct`]), so the judge tests exactly a cold
/// capture's segments. Once a ray re-traces, the probe re-shades whole and
/// shadow segments decide nothing more.
pub(in crate::reflection_probes) fn judge_row(
    scene: &CaptureScene<'_>,
    exclusion: &ProbeExclusion<'_>,
    resolver: &ProbeResolver<'_>,
    records: &ProbeRecordSet,
    capture_point: Vec3,
    row: u32,
) -> Judgement {
    let interior = records.interior;
    let base = row * rays_per_row(interior);
    let changed = resolver.stamp().changed();
    let samples = SUPERSAMPLE_OFFSETS.len();
    let mut out = Judgement::default();
    let mut recorded = records.row(row);
    for column in 0..interior {
        for sample in 0..samples {
            let ray = column * samples as u32 + sample as u32;
            let (u, v) = sample_uv(interior, row, column, sample);
            let direction = octahedral_direction(u, v);
            let record = recorded.next(ray);
            let Some(outcome) =
                resolver.rebuild(scene, exclusion, record, capture_point, direction)
            else {
                out.retrace.push(base + ray);
                continue;
            };
            if changed.is_some_and(|changed| {
                changed.crosses(capture_point, direction, primary_bound(&outcome))
            }) {
                out.retrace.push(base + ray);
                continue;
            }
            let Some((surface, _)) = scene.surface_of(&outcome, capture_point, direction) else {
                continue;
            };
            if out.faces.last() != Some(&surface.face) {
                out.faces.push(surface.face);
            }
            if let Some(changed) = changed
                && out.retrace.is_empty()
                && !out.shadow
            {
                let crossed = Cell::new(false);
                scene.sdf_direct(&surface, |from, to| {
                    let crosses = changed.crosses_segment(from, to, AtSky::Blocked);
                    crossed.set(crossed.get() || crosses);
                    true
                });
                out.shadow = crossed.get();
            }
        }
    }
    out.faces.sort_unstable();
    out.faces.dedup();
    out
}
