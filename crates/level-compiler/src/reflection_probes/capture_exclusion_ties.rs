// Reflection-probe capture exclusion at a tied first hit: every excluded hull the ray meets at
// the skipped hit, within the tracer's tolerance, is crossed, and their crossings merge.
// See: context/lib/resource_management.md §5.2 (Exclusion: Exit, Tolerance hits)

use glam::{DVec3, Vec3};

use super::ProbeExclusion;
use super::crossing::{Crossing, Exit};
use crate::ray_traversal::TRACER_TOLERANCE_METERS;
use crate::reflection_probes::capture_bounds::{HeldDepth, outside_by};
use crate::reflection_probes::capture_fill::Fill;
use crate::reflection_probes::hit::{FaceMask, MaskedHit, SceneTracer, SurfaceHit};

impl ProbeExclusion<'_> {
    /// Every excluded hull the ray meets at `skipped`, its first skipped hit
    /// on the hull in `slot`, with each one's hit distance, in stable brush
    /// order. The tracer breaks a tie between faces at one distance by
    /// stable triangle id, so two coplanar excluded fronts meeting at an edge
    /// the ray grazes within τ name either hull; exclusion must not trust
    /// that winner. A
    /// hull is tied when, with the hulls already found ignored, the next
    /// skipped hit names it within τ (`TRACER_TOLERANCE_METERS`) along the
    /// ray of `skipped`. The tracer runs again only when another excluded
    /// hull lies within τ of the hit point.
    pub(super) fn tied_slots(
        &self,
        tracer: &SceneTracer<'_>,
        (origin, direction): (Vec3, Vec3),
        (min_distance, max_distance): (f32, f32),
        ignored: &FaceMask,
        (slot, skipped): (usize, SurfaceHit),
    ) -> Vec<(usize, f32)> {
        let mut tied = vec![(slot, skipped.distance)];
        let volumes = self.brushes.volumes;
        let point = origin.as_dvec3() + direction.as_dvec3() * f64::from(skipped.distance);
        let tolerance = f64::from(TRACER_TOLERANCE_METERS);
        let near = (0..self.excluded.len()).any(|other| {
            other != slot && outside_by(&volumes[self.excluded[other] as usize], point) <= tolerance
        });
        if !near {
            return tied;
        }
        let faces_of = |slot: usize| self.brushes.faces.of(self.excluded[slot]).iter().copied();
        let mut passed = ignored.union(&tracer.face_mask(faces_of(slot)));
        loop {
            let MaskedHit { skipped: next, .. } = tracer.closest_hit_masked(
                origin,
                direction,
                min_distance,
                max_distance,
                &self.mask,
                &passed,
            );
            let Some(next) = next else { break };
            if f64::from((next.distance - skipped.distance).abs()) > tolerance {
                break;
            }
            let Some(other) = self.slot_of_face(next.face) else {
                break;
            };
            debug_assert!(
                tied.iter().all(|&(found, _)| found != other),
                "a found hull's faces are ignored"
            );
            tied.push((other, next.distance));
            passed = passed.union(&tracer.face_mask(faces_of(other)));
        }
        // Stable brush order, so the merge reads the same whatever the
        // file's brush order.
        tied.sort_unstable_by_key(|&(slot, _)| {
            (self.brushes.ids[self.excluded[slot] as usize], slot)
        });
        tied
    }

    /// [`Self::cross`] from every hull in `tied`, merged so the result is the
    /// same whichever of them the tracer named. One hull crosses as before.
    /// Of several, every kept depth any crossing passed over is carried in
    /// `held`, and the exit reads, in order: the leak guard if any crossing
    /// takes it; else the nearest reflector-plane read; else the nearest
    /// fill; else open space at the farthest exit, past every tied hull;
    /// else, when every crossing passes beside its hull with nothing to
    /// classify, a pass beside all of them. The result passes beside only
    /// when every crossing does.
    pub(super) fn cross_tied(
        &self,
        tracer: &SceneTracer<'_>,
        tied: &[(usize, f32)],
        origin: DVec3,
        direction: DVec3,
        held: &mut HeldDepth,
    ) -> Crossing {
        if let [(slot, entry)] = tied {
            return self.cross(tracer, *slot, origin, direction, f64::from(*entry), held);
        }
        let mut merged = *held;
        let mut all_beside = true;
        let (mut guard, mut behind, mut fill, mut open) = (false, None, None, None);
        for &(slot, entry) in tied {
            let mut own = *held;
            let crossing = self.cross(tracer, slot, origin, direction, f64::from(entry), &mut own);
            merged.merge(own);
            let exit = match crossing {
                Crossing::Through(exit) => {
                    all_beside = false;
                    exit
                }
                Crossing::Beside(Some(exit)) => exit,
                Crossing::Beside(None) => continue,
            };
            match exit {
                Exit::LeakGuard => guard = true,
                Exit::Behind(at) => behind = Some(behind.map_or(at, |b: f64| b.min(at))),
                Exit::Fill(found) => {
                    if fill
                        .as_ref()
                        .is_none_or(|nearest: &Fill| found.distance < nearest.distance)
                    {
                        fill = Some(found);
                    }
                }
                Exit::Open(at) => open = Some(open.map_or(at, |o: f64| o.max(at))),
            }
        }
        *held = merged;
        let exit = if guard {
            Exit::LeakGuard
        } else if let Some(at) = behind {
            Exit::Behind(at)
        } else if let Some(found) = fill {
            Exit::Fill(found)
        } else if let Some(at) = open {
            Exit::Open(at)
        } else {
            return Crossing::Beside(None);
        };
        if all_beside {
            Crossing::Beside(Some(exit))
        } else {
            Crossing::Through(exit)
        }
    }
}

#[cfg(test)]
#[path = "capture_exclusion_ties_tests.rs"]
mod tests;
