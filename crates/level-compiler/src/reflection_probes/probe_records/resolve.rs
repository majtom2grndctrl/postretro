// Reflection-probe record resolution: a record's triangle and sides named in this build, and the ray's outcome rebuilt from them without a trace.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality: Reflection-probe locality)

use std::collections::HashMap;

use glam::Vec3;

use super::record::{FillSides, RecordKind, RecordWord, side_fold};
use super::snapshot::{CurrentGeometry, Stamp};
use crate::brush_identity::StableSideId;
use crate::reflection_probes::capture_exclusion::{ProbeExclusion, RayOutcome};
use crate::reflection_probes::capture_fill::FILL_TOLERANCE_M;
use crate::reflection_probes::shading::CaptureScene;

/// What one probe's records resolve through: this build's triangles, the
/// stamp the records were traced under, and the probe's kept covering sides
/// by fold. The ray key fixes those sides, so a fill record's sides resolve
/// unless two fold alike.
pub(in crate::reflection_probes) struct ProbeResolver<'a> {
    current: &'a CurrentGeometry,
    stamp: Stamp,
    /// Side fold → (brush, side index); `None` where two sides fold alike.
    sides: HashMap<u32, Option<(u32, u32)>>,
}

impl<'a> ProbeResolver<'a> {
    pub(in crate::reflection_probes) fn new(
        current: &'a CurrentGeometry,
        stamp: Stamp,
        exclusion: &ProbeExclusion<'_>,
    ) -> Self {
        let mut sides: HashMap<u32, Option<(u32, u32)>> = HashMap::new();
        for (brush, index, side) in exclusion.kept_sides() {
            sides
                .entry(side_fold(StableSideId::of(side)))
                .and_modify(|owner| *owner = None)
                .or_insert(Some((brush, index)));
        }
        Self {
            current,
            stamp,
            sides,
        }
    }

    pub(in crate::reflection_probes) fn stamp(&self) -> &Stamp {
        &self.stamp
    }

    fn side(&self, fold: u32) -> Option<(u32, u32)> {
        self.sides.get(&fold).copied().flatten()
    }

    /// The outcome the record `word` (with a fill's `sides`) names for the
    /// primary ray from `origin` along unit `direction`, rebuilt as the trace
    /// reported it: a hit or leak guard re-intersects its triangle, a fill
    /// rebuilds from its sides and lit triangle. `None` when the record names
    /// a triangle or side this build does not resolve, or no longer accepts
    /// the ray: the ray traces again.
    pub(in crate::reflection_probes) fn rebuild(
        &self,
        scene: &CaptureScene<'_>,
        exclusion: &ProbeExclusion<'_>,
        (word, sides): (RecordWord, Option<FillSides>),
        origin: Vec3,
        direction: Vec3,
    ) -> Option<RayOutcome> {
        let kind = word.kind();
        // A miss names no triangle to resolve, so it answers before the lookup.
        if kind == RecordKind::Miss {
            return Some(RayOutcome::Miss);
        }
        let triangle = self.stamp.resolve(self.current, word.triangle())?;
        match kind {
            RecordKind::Miss => unreachable!("a miss returned before the triangle lookup"),
            RecordKind::Hit => scene
                .tracer
                .rehit(origin, direction, triangle)
                .map(RayOutcome::Hit),
            RecordKind::LeakGuard => scene
                .tracer
                .rehit(origin, direction, triangle)
                .map(RayOutcome::LeakGuard),
            RecordKind::Fill => {
                let sides = sides?;
                exclusion
                    .fill_from_record(
                        &scene.tracer,
                        (origin, direction),
                        self.side(sides.distance)?,
                        self.side(sides.shading)?,
                        triangle,
                    )
                    .map(RayOutcome::Fill)
            }
        }
    }
}

/// How far along its ray an outcome's answer depended on the world: a hit
/// to its distance, a fill to the fill's plus the fill tolerance; a miss to
/// infinity, and a leak guard too, since its record does not name what
/// decided it. An edit whose changed triangle's padded box this segment
/// meets re-traces the ray.
pub(in crate::reflection_probes) fn primary_bound(outcome: &RayOutcome) -> f32 {
    match outcome {
        RayOutcome::Hit(hit) => hit.distance,
        // Padded: a covering side counts up to the fill tolerance before the
        // hull entry, so a triangle added in that gap could change the outcome.
        RayOutcome::Fill(fill) => fill.distance + FILL_TOLERANCE_M as f32,
        RayOutcome::Miss | RayOutcome::LeakGuard(_) => f32::INFINITY,
    }
}
