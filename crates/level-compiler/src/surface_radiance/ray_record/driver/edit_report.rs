// Verify mode's edit report: faces an edit changed, by source brush, and the lights reaching them.
// See: context/plans/in-progress/local-edit-warm-builds/plan.md (Task 1)

use std::collections::{BTreeMap, HashSet};
use std::fmt::Write as _;

use super::super::baseline::FaceRecord;
use super::ProbeInputs;
use crate::map_data::LightType;

/// Faces in one geometry and not the other, grouped by source brush: a
/// re-cut far from the edited brush is a moved BSP split.
pub(super) fn write_face_diff(out: &mut String, baseline: &[FaceRecord], current: &[FaceRecord]) {
    let old: HashSet<_> = baseline.iter().map(|f| f.id).collect();
    let new: HashSet<_> = current.iter().map(|f| f.id).collect();
    // Per source brush: faces removed, faces added, and their joint box.
    type BrushChange = (usize, usize, [f32; 3], [f32; 3]);
    let mut by_brush: BTreeMap<Option<u32>, BrushChange> = BTreeMap::new();
    let mut add = |face: &FaceRecord, removed: bool| {
        let entry = by_brush.entry(face.brush).or_insert((
            0,
            0,
            [f32::INFINITY; 3],
            [f32::NEG_INFINITY; 3],
        ));
        if removed {
            entry.0 += 1;
        } else {
            entry.1 += 1;
        }
        for axis in 0..3 {
            entry.2[axis] = entry.2[axis].min(face.min[axis]);
            entry.3[axis] = entry.3[axis].max(face.max[axis]);
        }
    };
    for face in baseline.iter().filter(|f| !new.contains(&f.id)) {
        add(face, true);
    }
    for face in current.iter().filter(|f| !old.contains(&f.id)) {
        add(face, false);
    }
    let _ = writeln!(
        out,
        "faces {} -> {}; changed faces by source brush (removed / added, engine-space box, \
         Quake-unit box):",
        baseline.len(),
        current.len()
    );
    for (brush, (removed, added, min, max)) in &by_brush {
        let (qmin, qmax) = quake_box(*min, *max);
        let _ = writeln!(
            out,
            "  brush {brush:?}: {removed} / {added}, {min:?}..{max:?}, quake {qmin:?}..{qmax:?}"
        );
    }
}

/// Static and animated lights whose reach sphere meets each changed
/// brush's changed faces, old and new together.
pub(super) fn write_light_reach(
    out: &mut String,
    inputs: &ProbeInputs<'_, '_>,
    baseline: &[FaceRecord],
    current: &[FaceRecord],
) {
    let old: HashSet<_> = baseline.iter().map(|f| f.id).collect();
    let new: HashSet<_> = current.iter().map(|f| f.id).collect();
    let mut boxes: BTreeMap<Option<u32>, ([f32; 3], [f32; 3])> = BTreeMap::new();
    for face in baseline
        .iter()
        .filter(|f| !new.contains(&f.id))
        .chain(current.iter().filter(|f| !old.contains(&f.id)))
    {
        let entry = boxes
            .entry(face.brush)
            .or_insert(([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]));
        for axis in 0..3 {
            entry.0[axis] = entry.0[axis].min(face.min[axis]);
            entry.1[axis] = entry.1[axis].max(face.max[axis]);
        }
    }
    let lights: Vec<(&str, usize, &crate::map_data::MapLight)> = inputs
        .ctx
        .static_lights
        .entries()
        .iter()
        .map(|e| ("static", e.source_index, e.light))
        .chain(
            inputs
                .ctx
                .animated_lights
                .entries()
                .iter()
                .map(|e| ("animated", e.source_index, e.light)),
        )
        .collect();
    let _ = writeln!(
        out,
        "lights whose reach meets each changed brush's changed faces ({} lights; reach = \
         falloff_range, and + 0.5 m as the lightmap influence bound pads it; directional \
         lights reach everything):",
        lights.len()
    );
    for (brush, (min, max)) in &boxes {
        let reaching = |pad: f64| -> Vec<String> {
            lights
                .iter()
                .filter(|(_, _, light)| {
                    light.light_type == LightType::Directional
                        || sphere_meets_box(
                            light.origin,
                            f64::from(light.falloff_range) + pad,
                            *min,
                            *max,
                        )
                })
                .map(|(kind, source, light)| {
                    format!(
                        "{kind} #{source} at quake {:?} range {:.0} u",
                        quake_point(light.origin),
                        f64::from(light.falloff_range) / QUAKE_UNIT_M
                    )
                })
                .collect()
        };
        let bare = reaching(0.0);
        let padded = reaching(0.5);
        let _ = writeln!(
            out,
            "  brush {brush:?}: {} by falloff_range, {} with the 0.5 m pad",
            bare.len(),
            padded.len()
        );
        for light in padded {
            let _ = writeln!(out, "    {light}");
        }
    }
}

const QUAKE_UNIT_M: f64 = 0.0254;

fn sphere_meets_box(centre: glam::DVec3, radius: f64, min: [f32; 3], max: [f32; 3]) -> bool {
    let mut distance_sq = 0.0;
    for axis in 0..3 {
        let c = centre[axis];
        let (lo, hi) = (f64::from(min[axis]), f64::from(max[axis]));
        let d = if c < lo {
            lo - c
        } else if c > hi {
            c - hi
        } else {
            0.0
        };
        distance_sq += d * d;
    }
    distance_sq <= radius * radius
}

/// An engine-space point (metres, Y up) in Quake units (Z up): the inverse
/// of the parser's axis swap.
fn quake_point(v: glam::DVec3) -> [f64; 3] {
    [-v.z, -v.x, v.y].map(|c| (c / QUAKE_UNIT_M * 100.0).round() / 100.0)
}

fn quake_box(min: [f32; 3], max: [f32; 3]) -> ([f64; 3], [f64; 3]) {
    let a = quake_point(glam::DVec3::new(
        f64::from(min[0]),
        f64::from(min[1]),
        f64::from(min[2]),
    ));
    let b = quake_point(glam::DVec3::new(
        f64::from(max[0]),
        f64::from(max[1]),
        f64::from(max[2]),
    ));
    (
        [0, 1, 2].map(|k| a[k].min(b[k])),
        [0, 1, 2].map(|k| a[k].max(b[k])),
    )
}
