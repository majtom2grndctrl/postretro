// Resolve a ray record to the current triangles it may name, and re-evaluate it there.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality)

use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};

use glam::Vec3;

use super::record::{RayRecord, truncated_triangle_id};
use crate::reach_geometry::TriangleBox;
use crate::sh_bake::{Hit, RaytracingCtx, kept_over, rehit};

/// Every current triangle by its truncated id. Lookups only: no map
/// iteration reaches any answer.
pub(crate) struct TriangleResolver {
    by_id: HashMap<u32, Slot, BuildHasherDefault<SpreadHasher>>,
    /// Offsets of the triangles that share a truncated id, ascending per id.
    shared: Vec<u32>,
}

/// A truncated id is already a mixed hash, so the table needs only its bits
/// spread across the word (Fibonacci hashing), not SipHash's cost per ray.
#[derive(Default)]
struct SpreadHasher(u64);

impl Hasher for SpreadHasher {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.0 = (self.0.rotate_left(8) ^ u64::from(byte)).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        }
    }

    fn write_u32(&mut self, value: u32) {
        self.0 = u64::from(value).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    }
}

#[derive(Clone, Copy)]
enum Slot {
    One(u32),
    /// Two or more current triangles fold to this value: `shared[start..end]`.
    Many {
        start: u32,
        end: u32,
    },
}

/// Host bytes a resolver over `triangles` holds at most: the table at its
/// growth bound (one key and slot per bucket, buckets up to twice the
/// entries) and the shared list.
pub(crate) fn resolver_bytes(triangles: u64) -> Option<u64> {
    let entry = (size_of::<u32>() + size_of::<Slot>() + 1) as u64;
    triangles
        .checked_mul(2 * entry)?
        .checked_add(triangles.checked_mul(size_of::<u32>() as u64)?)
}

/// Why a record named no current triangle that accepts its ray. Only a
/// recorded triangle the edit removed can leave a record so: an unchanged
/// triangle keeps its corners, so it accepts the ray it accepted before.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Unresolved;

impl TriangleResolver {
    pub(crate) fn new(current: &[TriangleBox]) -> Self {
        let mut by_id: HashMap<u32, Slot, BuildHasherDefault<SpreadHasher>> =
            HashMap::with_capacity_and_hasher(current.len(), BuildHasherDefault::default());
        let mut collisions: Vec<(u32, u32)> = Vec::new();
        for triangle in current {
            let id = truncated_triangle_id(triangle.id);
            match by_id.get(&id) {
                None => {
                    by_id.insert(id, Slot::One(triangle.offset));
                }
                Some(&Slot::One(first)) => {
                    collisions.push((id, first));
                    collisions.push((id, triangle.offset));
                    by_id.insert(id, Slot::Many { start: 0, end: 0 });
                }
                Some(Slot::Many { .. }) => collisions.push((id, triangle.offset)),
            }
        }
        collisions.sort_unstable();
        let mut shared = Vec::with_capacity(collisions.len());
        let mut at = 0;
        while at < collisions.len() {
            let id = collisions[at].0;
            let start = shared.len() as u32;
            while at < collisions.len() && collisions[at].0 == id {
                shared.push(collisions[at].1);
                at += 1;
            }
            by_id.insert(
                id,
                Slot::Many {
                    start,
                    end: shared.len() as u32,
                },
            );
        }
        Self { by_id, shared }
    }

    /// The current triangles `record` may name, by index-buffer offset:
    /// none for a miss or a record no current triangle folds to.
    pub(crate) fn candidates(&self, record: RayRecord) -> &[u32] {
        if record.is_miss() {
            return &[];
        }
        match self.by_id.get(&record.0) {
            None => &[],
            Some(Slot::One(offset)) => std::slice::from_ref(offset),
            Some(&Slot::Many { start, end }) => &self.shared[start as usize..end as usize],
        }
    }

    /// Truncated ids two or more current triangles share.
    #[cfg(test)]
    pub(crate) fn shared_ids(&self) -> usize {
        self.by_id
            .values()
            .filter(|slot| matches!(slot, Slot::Many { .. }))
            .count()
    }
}

/// A recorded ray's answer re-evaluated in the current geometry: a miss for
/// a miss record, else the nearest of the candidate triangles that accepts
/// the ray, re-intersected and kept as the closest-hit loop keeps a hit
/// ([`kept_over`]). `origin` and `dir` are the ray as enumerated, before
/// the lift.
///
/// Exact whenever the recorded triangle is current: it is then one of the
/// candidates, and no candidate can be kept over the scene's own closest
/// hit. A recorded triangle that is gone leaves either [`Unresolved`] or
/// another candidate farther along the ray than it lay, so the crossing
/// test against the removed triangle names the ray in both cases.
pub(crate) fn reevaluate(
    ctx: &RaytracingCtx<'_>,
    resolver: &TriangleResolver,
    record: RayRecord,
    origin: Vec3,
    dir: Vec3,
) -> Result<Option<Hit>, Unresolved> {
    #[cfg(test)]
    crate::bake_counters::bump(|counts| counts.record_resolves += 1);
    if record.is_miss() {
        return Ok(None);
    }
    let mut best: Option<Hit> = None;
    for &triangle in resolver.candidates(record) {
        if let Some(hit) = rehit(ctx, origin, dir, triangle)
            && best.as_ref().is_none_or(|held| kept_over(ctx, &hit, held))
        {
            best = Some(hit);
        }
    }
    best.map(Some).ok_or(Unresolved)
}
