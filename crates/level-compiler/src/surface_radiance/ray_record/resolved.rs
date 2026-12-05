// The resolved form: each recorded patch ray's hit triangle and distance, held from the first later bounce to the last.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality) · §Compiler pipeline (working-set gate)
//
// IP guard (owner): a memoised ray cast held one build. Per ray it holds a
// triangle and a distance, never a patch or sample index, no per-sample
// list of hit samples or lights, and no per-light value. It lives in memory
// for the later bounces only: no cache entry stores it and no PRL writer
// reads it.

use std::sync::OnceLock;

use glam::Vec3;

use crate::sh_bake::{Hit, hit_point, lifted_origin};

/// One patch ray's answer in this build: the hit triangle by its
/// index-buffer offset (its stable identity through
/// `GeometryResult::triangle_id`) and the hit distance from the lifted
/// origin, or a miss (an infinite distance).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ResolvedRay {
    triangle: u32,
    distance: f32,
}

impl ResolvedRay {
    /// The ray met nothing.
    pub(crate) const MISS: Self = Self {
        triangle: 0,
        distance: f32::INFINITY,
    };

    /// The answer `hit` gives, traced or re-evaluated from a record.
    pub(crate) fn of(hit: Option<&Hit>) -> Self {
        hit.map_or(Self::MISS, |hit| Self {
            triangle: hit.triangle,
            distance: hit.distance,
        })
    }

    /// The hit triangle's index-buffer offset, or `None` for a miss. A hit's
    /// distance is always finite: the tracer and [`crate::sh_bake::rehit`]
    /// keep only distances under infinity.
    pub(crate) fn triangle(self) -> Option<u32> {
        (self.distance < f32::INFINITY).then_some(self.triangle)
    }

    /// The hit triangle and point for the ray `origin`, `dir` as enumerated
    /// (before the lift), or `None` for a miss: the point the traced or
    /// re-evaluated [`Hit`] carried, bit for bit ([`hit_point`]).
    pub(crate) fn surface(self, origin: Vec3, dir: Vec3) -> Option<(u32, Vec3)> {
        self.triangle().map(|triangle| {
            (
                triangle,
                hit_point(lifted_origin(origin, dir), dir, self.distance),
            )
        })
    }
}

/// One patch bucket's answers as a pass builds them, members in plan
/// order, each member's rays in ray order; sized for the whole bucket up
/// front, so keeping them moves no ray.
pub(crate) struct ItemAnswers {
    rays: Vec<ResolvedRay>,
    #[cfg(test)]
    _held: crate::live_bytes::Held,
}

impl ItemAnswers {
    /// Room for `rays` answers.
    pub(crate) fn with_capacity(rays: usize) -> Self {
        let rays = Vec::with_capacity(rays);
        Self {
            #[cfg(test)]
            _held: crate::live_bytes::hold_vec(RESOLVED_KIND, &rays),
            rays,
        }
    }

    pub(crate) fn push(&mut self, ray: ResolvedRay) {
        self.rays.push(ray);
    }

    pub(crate) fn len(&self) -> usize {
        self.rays.len()
    }

    /// The answers pushed from `start` on: one member's, when `start` is
    /// where it began.
    pub(crate) fn since(&self, start: usize) -> &[ResolvedRay] {
        &self.rays[start..]
    }
}

/// One patch bucket's kept answers.
struct ItemRays {
    rays: Box<[ResolvedRay]>,
    #[cfg(test)]
    _held: crate::live_bytes::Held,
}

/// The resolved form of one build's recorded patch rays: one slot per patch
/// bucket of the session's plan, in plan order, so a slot is the ray-record
/// chunk the bucket leaves, resolved. The first later bounce fills each
/// slot as it resolves or traces the bucket's rays; every later bounce
/// reads it. A slot the first bounce left empty is resolved once, from the
/// bucket's chunk, by the first later bounce that needs it
/// (`RecordSession::later_patch_pass`).
pub(crate) struct ResolvedPatchRays {
    items: Vec<OnceLock<ItemRays>>,
    #[cfg(test)]
    _held: crate::live_bytes::Held,
}

/// The kind the test ledger counts the resolved form under.
#[cfg(test)]
pub(crate) const RESOLVED_KIND: &str = "resolved patch rays";

impl ResolvedPatchRays {
    /// Empty slots for `items` patch buckets.
    pub(crate) fn new(items: usize) -> Self {
        let items: Vec<OnceLock<ItemRays>> = (0..items).map(|_| OnceLock::new()).collect();
        Self {
            #[cfg(test)]
            _held: crate::live_bytes::hold_vec(RESOLVED_KIND, &items),
            items,
        }
    }

    /// Bucket `item`'s rays, its members in plan order, each member's rays
    /// in ray order; `None` until resolved.
    pub(crate) fn item(&self, item: usize) -> Option<&[ResolvedRay]> {
        self.items[item].get().map(|rays| &rays.rays[..])
    }

    /// Keep `answers` as bucket `item`'s and return what the slot holds: a
    /// slot already filled keeps its answers, which answer the same rays.
    pub(crate) fn fill(&self, item: usize, answers: ItemAnswers) -> &[ResolvedRay] {
        &self.items[item]
            .get_or_init(|| ItemRays {
                rays: answers.rays.into_boxed_slice(),
                #[cfg(test)]
                _held: answers._held,
            })
            .rays
    }
}

/// Host bytes the resolved form holds at most for `patch_rays` rays over
/// `buckets` patch buckets, or `None` on overflow: one [`ResolvedRay`] per
/// ray and one slot per bucket.
pub(crate) fn resolved_patch_bytes(patch_rays: u64, buckets: u64) -> Option<u64> {
    patch_rays
        .checked_mul(size_of::<ResolvedRay>() as u64)?
        .checked_add(buckets.checked_mul(size_of::<OnceLock<ItemRays>>() as u64)?)
}
