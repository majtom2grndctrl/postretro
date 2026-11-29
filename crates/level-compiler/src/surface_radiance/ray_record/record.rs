// The 4 B ray record, what it is filed under, and the fixed rays it answers for.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality)

use glam::Vec3;

use super::super::bounce::{
    BOUNCE_RAYS_PER_PATCH, cosine_directions, patch_frame, patch_ray_direction,
};
use super::super::patches::Patch;
use crate::geometry::{GeometryResult, StableTriangleId};
use crate::sh_bake::{ProbeGridLayout, ProbeLatticeCoord, probe_gather_directions, vec3_from};

/// One fixed ray's answer: the hit triangle's [`StableTriangleId`] folded to
/// 32 bits, or [`RayRecord::MISS`]. No distance, no sample and no light: the
/// distance is re-intersected from the triangle ([`crate::sh_bake::rehit`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct RayRecord(pub(crate) u32);

impl RayRecord {
    /// The ray met nothing. No triangle folds to it ([`truncated_triangle_id`]).
    pub(crate) const MISS: Self = Self(0);

    /// The record of a ray whose nearest hit is `hit`, or a miss.
    pub(crate) fn of(hit: Option<StableTriangleId>) -> Self {
        hit.map_or(Self::MISS, |id| Self(truncated_triangle_id(id)))
    }

    pub(crate) fn is_miss(self) -> bool {
        self == Self::MISS
    }
}

/// `id` folded to 32 bits, never [`RayRecord::MISS`]. The face's geometry
/// part is already a blake3 digest, so a SplitMix finish over all four words
/// spreads ids evenly. Two triangles may fold alike: resolve refuses an
/// ambiguous value and the ray re-traces (`resolve::TriangleResolver`).
pub(crate) fn truncated_triangle_id(id: StableTriangleId) -> u32 {
    let geometry = id.face.geometry;
    let mut z = (geometry as u64)
        ^ ((geometry >> 64) as u64).rotate_left(29)
        ^ id.face.variant.wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ u64::from(id.ordinal).wrapping_mul(0xD6E8_FEB8_6659_FD93);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    match (z >> 32) as u32 {
        0 => 1,
        folded => folded,
    }
}

/// What a patch's records are filed under: its face's geometry identity
/// and its cell, never its rank in the patch set or the face's index. A
/// patch's rays read only its centroid, normal and seed, which follow from
/// these alone, so coincident faces of different textures share records.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct PatchSampleKey {
    pub(crate) face_geometry: u128,
    pub(crate) cell: [i32; 2],
}

impl PatchSampleKey {
    pub(crate) fn of(geometry: &GeometryResult, patch: &Patch) -> Self {
        Self {
            face_geometry: geometry.face_id(patch.face as usize).geometry,
            cell: patch.cell,
        }
    }
}

/// What a probe's records are filed under: its world-lattice coordinate,
/// never its index in the grid, which a bounds change renumbers. At one
/// probe spacing the coordinate fixes the probe's position, and so every
/// ray it gathers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct ProbeSampleKey(pub(crate) ProbeLatticeCoord);

impl ProbeSampleKey {
    pub(crate) fn of(layout: &ProbeGridLayout, probe: usize) -> Self {
        Self(layout.lattice_coord(probe))
    }
}

/// The fixed later-bounce rays every patch traces, the same at every later
/// bounce: one record per ray covers all four.
pub(crate) struct PatchRays {
    directions: Vec<Vec3>,
}

impl PatchRays {
    pub(crate) fn new() -> Self {
        Self {
            directions: cosine_directions(BOUNCE_RAYS_PER_PATCH),
        }
    }

    pub(crate) fn per_patch(&self) -> usize {
        self.directions.len()
    }

    /// `patch`'s rays in the cold gather's order, as `(origin, direction)`
    /// before the `RAY_EPSILON` lift `bounce_hit` applies.
    pub(crate) fn of<'a>(&'a self, patch: &'a Patch) -> impl Iterator<Item = (Vec3, Vec3)> + 'a {
        let frame = patch_frame(patch.normal, patch.seed_id());
        self.directions
            .iter()
            .map(move |&local| (patch.centroid, patch_ray_direction(frame, local)))
    }
}

/// The fixed gather rays every valid probe traces.
pub(crate) struct ProbeRays {
    directions: Vec<Vec3>,
}

impl ProbeRays {
    pub(crate) fn new() -> Self {
        Self {
            directions: probe_gather_directions(),
        }
    }

    pub(crate) fn per_probe(&self) -> usize {
        self.directions.len()
    }

    /// Probe `probe`'s ray origin: the position its gather traces from.
    pub(crate) fn origin(layout: &ProbeGridLayout, probe: usize) -> Vec3 {
        vec3_from(layout.probe_positions[probe])
    }

    /// The probe's rays in the cold gather's order, as `(origin, direction)`
    /// before the `RAY_EPSILON` lift `gather_hit` applies.
    pub(crate) fn of(&self, origin: Vec3) -> impl Iterator<Item = (Vec3, Vec3)> + '_ {
        self.directions.iter().map(move |&dir| (origin, dir))
    }
}

/// The digest of a geometry's triangle set, the baseline a record set is
/// filed against: blake3 over every [`StableTriangleId`], sorted, so traversal
/// order never reaches it.
pub(crate) fn geometry_digest(triangles: &[StableTriangleId]) -> [u8; 32] {
    let mut sorted = triangles.to_vec();
    sorted.sort_unstable();
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"postretro ray record baseline geometry v1\0");
    for id in sorted {
        hasher.update(&id.face.geometry.to_le_bytes());
        hasher.update(&id.face.variant.to_le_bytes());
        hasher.update(&id.ordinal.to_le_bytes());
    }
    *hasher.finalize().as_bytes()
}

/// Every triangle of `geometry` with its stable identity and its exact
/// `f32` box, in index-buffer order.
pub(crate) fn triangle_boxes(geometry: &GeometryResult) -> Vec<TriangleBox> {
    let section = &geometry.geometry;
    let mut out = Vec::with_capacity(section.indices.len() / 3);
    for (face, range) in geometry.face_index_ranges.iter().enumerate() {
        let id = geometry.face_id(face);
        for (ordinal, tri) in (range.index_offset..range.index_offset + range.index_count)
            .step_by(3)
            .enumerate()
        {
            let corners = crate::ray_traversal::triangle_points(geometry, tri as usize);
            let min = corners[0].min(corners[1]).min(corners[2]).to_array();
            let max = corners[0].max(corners[1]).max(corners[2]).to_array();
            out.push(TriangleBox {
                id: StableTriangleId {
                    face: id,
                    ordinal: ordinal as u32,
                },
                offset: tri,
                min,
                max,
            });
        }
    }
    out
}

/// One triangle's identity, index-buffer offset and exact box.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct TriangleBox {
    pub(crate) id: StableTriangleId,
    pub(crate) offset: u32,
    pub(crate) min: [f32; 3],
    pub(crate) max: [f32; 3],
}

/// The largest coordinate magnitude over `boxes`: the extent the bake
/// tree's box pad reads (`ray_traversal::box_pad`).
pub(crate) fn extent(boxes: &[TriangleBox]) -> f32 {
    boxes
        .iter()
        .flat_map(|b| b.min.iter().chain(&b.max))
        .fold(0.0f32, |extent, &c| extent.max(c.abs()))
}
