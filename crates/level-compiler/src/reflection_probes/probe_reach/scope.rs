// Reflection-probe geometry scopes: the static triangles a probe's primary rays and shadow segments can meet, digested for its keys.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality: Reflection-probe locality, Bake fidelity)
//
// A probe at full reach keys on the whole triangle set. A clipped probe's
// primary rays read a world cut at its reach, so its identity keys on the
// triangles meeting its reach box, and its entry adds those meeting the
// boxes its shadow segments span. An edit outside both moves no key of it.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use bvh::aabb::{Aabb, Bounded};
use bvh::bounding_hierarchy::BHShape;
use bvh::bvh::Bvh;
use glam::Vec3;
use nalgebra::Point3;

use super::ProbeReach;
use crate::reach_geometry::{ChangedShare, TriangleBox, reach_digest};
use crate::reflection_probes::placement::PlacedProbe;
use crate::reflection_probes::probe_cache::{DerivedScene, Fold, HitFaceSummary};

/// How far past its reach a probe's boxes reach: the tracer's tolerance
/// (a tolerance hit lies up to τ off its triangle, and a box query keeps
/// τ more) with a wide margin. A triangle inside the pad but past the reach
/// keys a probe it cannot change, which costs locality, never bytes.
const SCOPE_PAD_M: f32 = 0.05;

/// A world box as `(min, max)`.
pub(in crate::reflection_probes) type WorldBox = ([f32; 3], [f32; 3]);

/// What a probe's keys read of the static triangles.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(in crate::reflection_probes) enum GeometryScope {
    /// Every triangle: a probe at full reach.
    Map,
    /// The triangles meeting its reach box, the capture point ± its reach
    /// and the pad, which holds every segment its primary rays trace.
    Reach(WorldBox),
}

impl GeometryScope {
    pub(in crate::reflection_probes) fn of(probe: &PlacedProbe, reach: ProbeReach) -> Self {
        match reach {
            ProbeReach::Full => Self::Map,
            ProbeReach::Clipped(metres) => {
                let half = metres + SCOPE_PAD_M;
                let point = probe.capture_point;
                Self::Reach((point.map(|c| c - half), point.map(|c| c + half)))
            }
        }
    }
}

/// One build's static triangles, sorted by stable id, with their digest
/// and, on first use, a box tree that cuts scopes from them: this build's,
/// or a snapshot's that a record set was traced against.
pub(in crate::reflection_probes) struct TriangleSet {
    boxes: Vec<TriangleBox>,
    stamp: [u8; 32],
    index: OnceLock<Option<Index>>,
}

impl TriangleSet {
    /// The set of `sorted` (ascending stable id) triangles.
    pub(in crate::reflection_probes) fn of_sorted(sorted: Vec<TriangleBox>) -> Self {
        let stamp = reach_digest(&sorted);
        Self {
            boxes: sorted,
            stamp,
            index: OnceLock::new(),
        }
    }

    /// The whole set's digest: `G`, a full-reach probe's geometry and a
    /// record set's stamp.
    pub(in crate::reflection_probes) fn stamp(&self) -> [u8; 32] {
        self.stamp
    }

    pub(in crate::reflection_probes) fn boxes(&self) -> &[TriangleBox] {
        &self.boxes
    }

    /// The digest a probe's identity key folds for `scope`: the stamp for
    /// the map, else the triangles meeting the reach box.
    pub(in crate::reflection_probes) fn scope_digest(&self, scope: &GeometryScope) -> [u8; 32] {
        match scope {
            GeometryScope::Map => self.stamp,
            GeometryScope::Reach(reach) => self.digest_within(std::slice::from_ref(reach)),
        }
    }

    /// The digest of the triangles whose exact box meets any of `boxes`.
    pub(in crate::reflection_probes) fn digest_within(&self, boxes: &[WorldBox]) -> [u8; 32] {
        let within: Vec<TriangleBox> = self
            .within(boxes)
            .into_iter()
            .map(|at| self.boxes[at])
            .collect();
        reach_digest(&within)
    }

    /// Positions in [`Self::boxes`] of the triangles whose exact box meets
    /// any of `queries`, ascending. Exact box against query box decides, so
    /// the answer is the set's own whatever tree cut it.
    fn within(&self, queries: &[WorldBox]) -> Vec<usize> {
        let Some(index) = self.index.get_or_init(|| Index::of(&self.boxes)) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for &(min, max) in queries {
            let query = Aabb::with_bounds(
                Point3::new(min[0], min[1], min[2]),
                Point3::new(max[0], max[1], max[2]),
            );
            for shape in index.bvh.traverse(&query, &index.shapes) {
                let t = &self.boxes[shape.at];
                if (0..3).all(|axis| t.min[axis] <= max[axis] && t.max[axis] >= min[axis]) {
                    out.push(shape.at);
                }
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }
}

/// The share of the triangles in a clipped probe's reach box that changed
/// between `baseline` and `current`: changed ones, old and new, over the
/// baseline's in the box and the ones the current added, as
/// [`ChangedShare::of`] counts a reach. `None` for a full-reach scope,
/// whose share is the map's.
pub(in crate::reflection_probes) fn reach_share(
    baseline: &TriangleSet,
    current: &TriangleSet,
    scope: &GeometryScope,
) -> Option<ChangedShare> {
    let GeometryScope::Reach(reach) = scope else {
        return None;
    };
    let ids = |set: &TriangleSet| -> Vec<_> {
        set.within(std::slice::from_ref(reach))
            .into_iter()
            .map(|at| set.boxes[at].id)
            .collect()
    };
    let (then, now) = (ids(baseline), ids(current));
    let added = now
        .iter()
        .filter(|id| then.binary_search(id).is_err())
        .count();
    let removed = then
        .iter()
        .filter(|id| now.binary_search(id).is_err())
        .count();
    Some(ChangedShare {
        changed: (added + removed) as u64,
        reach: (then.len() + added) as u64,
    })
}

/// The boxes a clipped probe's shadow segments span: per sdf light that
/// some summary face's chunk cells window, the hull of those faces' bounds
/// and the light, padded. Every segment from a point on a face to its
/// selected light lies in one, as the selection reads only the face's
/// cells. `None` when a summary face is not in this build's geometry.
pub(in crate::reflection_probes) fn shadow_boxes(
    derived: &DerivedScene<'_>,
    summary: &HitFaceSummary,
) -> Option<Vec<WorldBox>> {
    let mut hulls: BTreeMap<u32, (Vec3, Vec3)> = BTreeMap::new();
    for id in summary.faces() {
        let (lo, hi) = derived.face_bounds(derived.face_of(id)?);
        for (light, position) in derived.lights_windowed(lo, hi) {
            let hull = hulls.entry(light).or_insert((position, position));
            *hull = (hull.0.min(lo), hull.1.max(hi));
        }
    }
    Some(
        hulls
            .into_values()
            .map(|(lo, hi)| ((lo - SCOPE_PAD_M).to_array(), (hi + SCOPE_PAD_M).to_array()))
            .collect(),
    )
}

/// A clipped probe's derived-input digest with its shadow scope folded in.
pub(in crate::reflection_probes) fn with_shadow(digest: [u8; 32], shadow: [u8; 32]) -> [u8; 32] {
    let mut fold = Fold::new("derived inputs, shadow scope");
    fold.digest(&digest);
    fold.digest(&shadow);
    fold.finish()
}

/// A box tree over a set's triangles.
struct Index {
    shapes: Vec<Shape>,
    bvh: Bvh<f32, 3>,
}

impl Index {
    /// `None` for an empty set, which no tree holds.
    fn of(boxes: &[TriangleBox]) -> Option<Self> {
        if boxes.is_empty() {
            return None;
        }
        let mut shapes: Vec<Shape> = boxes
            .iter()
            .enumerate()
            .map(|(at, t)| Shape {
                min: t.min,
                max: t.max,
                at,
                node_index: 0,
            })
            .collect();
        let bvh = Bvh::build(&mut shapes);
        Some(Self { shapes, bvh })
    }
}

/// One triangle's exact box and its position in the set.
struct Shape {
    min: [f32; 3],
    max: [f32; 3],
    at: usize,
    node_index: usize,
}

impl Bounded<f32, 3> for Shape {
    fn aabb(&self) -> Aabb<f32, 3> {
        Aabb::with_bounds(
            Point3::new(self.min[0], self.min[1], self.min[2]),
            Point3::new(self.max[0], self.max[1], self.max[2]),
        )
    }
}

impl BHShape<f32, 3> for Shape {
    fn set_bh_node_index(&mut self, index: usize) {
        self.node_index = index;
    }

    fn bh_node_index(&self) -> usize {
        self.node_index
    }
}
