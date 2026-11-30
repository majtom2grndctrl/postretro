// The 4 B ray record, the sample keys it is filed under, and the fixed rays it answers for.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality)

use glam::Vec3;

use super::super::bounce::{
    BOUNCE_RAYS_PER_PATCH, cosine_directions, patch_frame, patch_ray_direction,
};
use super::super::patches::Patch;
use crate::geometry::{GeometryResult, StableTriangleId};
use crate::reach_geometry::{stable_face_id, stable_triangle_id};
use crate::sh_bake::{Hit, ProbeGridLayout, ProbeLatticeCoord, probe_gather_directions, vec3_from};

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

    /// The record of a traced answer over `geometry`.
    pub(crate) fn of_hit(geometry: &GeometryResult, hit: Option<&Hit>) -> Self {
        Self::of(hit.map(|hit| stable_triangle_id(geometry, hit.triangle)))
    }

    pub(crate) fn is_miss(self) -> bool {
        self == Self::MISS
    }
}

/// `id` folded to 32 bits, never [`RayRecord::MISS`]. The face's geometry
/// part is already a blake3 digest, so a SplitMix finish over all four words
/// spreads ids evenly. Two triangles may fold alike: a record then resolves
/// to every current triangle of its value, and re-evaluation keeps the
/// nearest of them (`resolve::reevaluate`).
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

/// What a patch's records are filed under: everything its rays read. Its
/// face's geometry identity and its cell fix its centroid and normal; its
/// seed turns its ray frame. In a compiled map the seed follows from the
/// other two (`patches::patch_seed_id`); hand-built test geometry seeds by
/// face index, so the key carries it. Never the patch's rank in the set or
/// its face's index, so coincident faces of different textures share
/// records.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct PatchSampleKey {
    pub(crate) face_geometry: u128,
    pub(crate) cell: [i32; 2],
    pub(crate) seed: u64,
}

/// A [`PatchSampleKey`]'s bytes in a chunk.
pub(crate) const PATCH_KEY_BYTES: usize = 16 + 8 + 8;

impl PatchSampleKey {
    pub(crate) fn of(geometry: &GeometryResult, patch: &Patch) -> Self {
        Self {
            face_geometry: stable_face_id(geometry, patch.face as usize).geometry,
            cell: patch.cell,
            seed: patch.seed_id(),
        }
    }

    /// Big-endian, so byte order is key order.
    pub(crate) fn to_bytes(self) -> [u8; PATCH_KEY_BYTES] {
        let mut bytes = [0u8; PATCH_KEY_BYTES];
        bytes[..16].copy_from_slice(&self.face_geometry.to_be_bytes());
        bytes[16..20].copy_from_slice(&order_bits(self.cell[0]).to_be_bytes());
        bytes[20..24].copy_from_slice(&order_bits(self.cell[1]).to_be_bytes());
        bytes[24..].copy_from_slice(&self.seed.to_be_bytes());
        bytes
    }
}

/// What a probe's records are filed under: its world-lattice coordinate,
/// never its index in the grid, which a bounds change renumbers. At one
/// probe spacing the coordinate fixes the probe's position, and so every
/// ray it gathers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct ProbeSampleKey(pub(crate) ProbeLatticeCoord);

/// A [`ProbeSampleKey`]'s bytes in a chunk.
pub(crate) const PROBE_KEY_BYTES: usize = 12;

impl ProbeSampleKey {
    pub(crate) fn of(layout: &ProbeGridLayout, probe: usize) -> Self {
        Self(layout.lattice_coord(probe))
    }

    /// Big-endian, sign-flipped, z then y then x: byte order is the
    /// lattice's own order.
    pub(crate) fn to_bytes(self) -> [u8; PROBE_KEY_BYTES] {
        let [x, y, z] = self.0.0;
        let mut bytes = [0u8; PROBE_KEY_BYTES];
        for (at, c) in [z, y, x].into_iter().enumerate() {
            bytes[4 * at..4 * at + 4].copy_from_slice(&order_bits(c).to_be_bytes());
        }
        bytes
    }
}

/// `value`'s bits with the sign flipped, so unsigned order is signed order.
fn order_bits(value: i32) -> u32 {
    (value as u32) ^ 0x8000_0000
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
