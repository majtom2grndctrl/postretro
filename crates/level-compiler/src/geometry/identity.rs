// Stable geometry identity: content digests that name world faces and their
// triangles whatever the file, brush, side, leaf or face order.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality)

use std::cmp::Ordering;
use std::collections::HashMap;

use glam::DVec3;

/// A brush side's polygon as identity reads it: its corners at the PRL's
/// `f32` output precision, in canonical order ([`canonical_rotation`]).
/// Carried on every face the side emits, so a fragment names its side
/// without any brush or side index.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct SourceSideDigest(pub u128);

impl SourceSideDigest {
    /// The digest of a side whose polygon is `vertices`, in winding order.
    pub fn of_polygon(vertices: &[DVec3]) -> Self {
        let corners: Vec<[f32; 3]> = vertices.iter().copied().map(narrow).collect();
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"postretro stable identity: source side v1\0");
        fold_canonical_corners(&mut hasher, &corners);
        Self(truncate(&hasher))
    }
}

/// A world face's stable identity, in two parts:
///
/// - `geometry`: a 128-bit digest of its source side's polygon and its own
///   polygon, both at `f32` in canonical corner order. Seeds read only this,
///   so a retexture moves no noise.
/// - `variant`: a 64-bit digest of its texture name and its occurrence among
///   faces of equal geometry and texture. It tells apart coincident faces,
///   which share `geometry` (RW-5).
///
/// Ordered by `geometry`, then `variant`, so a closest-hit tie reads the
/// texture only between coincident faces. 128 bits of geometry, not 64: a
/// warm build will find its baseline by this id across builds and maps,
/// where a collision silently serves the wrong entry. At a few million faces
/// a 64-bit digest collides with odds near 10⁻⁷ per build; at 128 bits near
/// 10⁻²⁶. The variant only separates faces already equal in geometry, a
/// handful at most, so 64 bits leave it no plausible collision. The table is
/// compile-time only, 32 B per face.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
pub struct StableFaceId {
    pub geometry: u128,
    pub variant: u64,
}

impl StableFaceId {
    /// The id of a sub-face the oversize-face cut emitted from this face,
    /// whose corners are `corners` in emission (fan) order. Its geometry
    /// part names the parent and the piece's own corners, so a re-cut that
    /// moves a piece gives it a new id and an id names its triangles'
    /// corners, as a whole face's does; −0.0 folds as 0.0, as [`narrow`]
    /// writes it. Its variant stays the parent's.
    pub fn sub_face(self, corners: &[[f32; 3]]) -> Self {
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"postretro stable identity: cut sub-face v2\0");
        hasher.update(&self.geometry.to_le_bytes());
        let corners: Vec<[f32; 3]> = corners
            .iter()
            .map(|corner| corner.map(|axis| if axis == 0.0 { 0.0 } else { axis }))
            .collect();
        fold_corners(&mut hasher, &corners);
        Self {
            geometry: truncate(&hasher),
            variant: self.variant,
        }
    }

    /// The id a face of hand-built geometry takes when the geometry carries
    /// no identity table: a digest of its triangles' corners, with its face
    /// index as the variant. A corner edit is then a change, as it is to a
    /// stable id, and faces of equal corners tie-break by index.
    /// Extraction, the cut and every production geometry fill the table, so
    /// no bake output reads this.
    fn of_hand_built_face(geometry: &super::GeometryResult, face: usize) -> Self {
        let range = geometry.face_index_ranges[face];
        let section = &geometry.geometry;
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"postretro hand-built face content\0");
        let first = range.index_offset as usize;
        for &index in &section.indices[first..first + range.index_count as usize] {
            for axis in section.vertices[index as usize].position {
                hasher.update(&axis.to_le_bytes());
            }
        }
        Self {
            geometry: truncate(&hasher),
            variant: face as u64,
        }
    }

    /// The geometry part folded to 64 bits, for seeds that mix a `u64`.
    pub fn seed_word(self) -> u64 {
        (self.geometry as u64) ^ ((self.geometry >> 64) as u64)
    }
}

/// A triangle's stable identity: its face's id and its ordinal in that
/// face's fan, which canonical corner order fixes. Ordered by face, then
/// ordinal: the order a closest-hit tie breaks by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct StableTriangleId {
    pub face: StableFaceId,
    pub ordinal: u32,
}

/// A face's content before occurrence numbering: [`StableFaceId`]'s
/// geometry part and the digest of its texture name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct FaceContent {
    geometry: u128,
    texture: u64,
}

/// The content of a face cut from the side `side`, whose corners are
/// `corners` already in canonical order, textured `texture`.
pub(crate) fn face_content_digest(
    side: SourceSideDigest,
    corners: &[[f32; 3]],
    texture: &str,
) -> FaceContent {
    let mut geometry = blake3::Hasher::new();
    geometry.update(b"postretro stable identity: face geometry v1\0");
    geometry.update(&side.0.to_le_bytes());
    fold_corners(&mut geometry, corners);
    let mut name = blake3::Hasher::new();
    name.update(b"postretro stable identity: face texture v1\0");
    name.update(texture.as_bytes());
    FaceContent {
        geometry: truncate(&geometry),
        texture: truncate(&name) as u64,
    }
}

/// Numbers faces of equal content by occurrence, in the order they are
/// passed. Lookups only: no map iteration reaches any output.
///
/// Faces of equal content cover identical corners in identical order with
/// the same texture and come from identical sides, so every answer a bake
/// draws from one of them it would draw from another: they are
/// interchangeable. Numbering them by emission order is therefore safe even
/// though that order is traversal order: swapping which of two equals takes
/// which number changes no output byte.
#[derive(Default)]
pub(crate) struct FaceIdAssigner {
    seen: HashMap<FaceContent, u32>,
}

impl FaceIdAssigner {
    pub(crate) fn assign(&mut self, content: FaceContent) -> StableFaceId {
        let count = self.seen.entry(content).or_insert(0);
        let variant = if *count == 0 {
            content.texture
        } else {
            let mut hasher = blake3::Hasher::new();
            hasher.update(b"postretro stable identity: face occurrence v1\0");
            hasher.update(&content.texture.to_le_bytes());
            hasher.update(&count.to_le_bytes());
            truncate(&hasher) as u64
        };
        *count += 1;
        StableFaceId {
            geometry: content.geometry,
            variant,
        }
    }
}

/// The rotation that starts a closed polygon at its lexicographically least
/// corner, comparing `x`, then `y`, then `z` by `f32::total_cmp`. Corners
/// equal in `f32` are told apart by the corners that follow, so the start is
/// the least rotation of the whole sequence and is unique up to a polygon
/// that repeats itself. Winding is kept.
pub(crate) fn canonical_rotation(corners: &[[f32; 3]]) -> usize {
    let n = corners.len();
    let mut best = 0;
    for start in 1..n {
        let ordering = (0..n)
            .map(|k| corner_cmp(&corners[(start + k) % n], &corners[(best + k) % n]))
            .find(|ordering| ordering.is_ne())
            .unwrap_or(Ordering::Equal);
        if ordering.is_lt() {
            best = start;
        }
    }
    best
}

/// A corner at the PRL's output precision: the `f32` vertex position the
/// geometry section writes, with −0.0 written as 0.0. Clipping a polygon on
/// a plane through the origin can land a coordinate on either zero, so
/// without this an unchanged surface could change its bytes and its id.
pub(crate) fn narrow(v: DVec3) -> [f32; 3] {
    [v.x, v.y, v.z].map(|axis| {
        let narrowed = axis as f32;
        if narrowed == 0.0 { 0.0 } else { narrowed }
    })
}

fn corner_cmp(a: &[f32; 3], b: &[f32; 3]) -> Ordering {
    a[0].total_cmp(&b[0])
        .then(a[1].total_cmp(&b[1]))
        .then(a[2].total_cmp(&b[2]))
}

fn fold_canonical_corners(hasher: &mut blake3::Hasher, corners: &[[f32; 3]]) {
    let start = canonical_rotation(corners);
    let rotated: Vec<[f32; 3]> = (0..corners.len())
        .map(|k| corners[(start + k) % corners.len()])
        .collect();
    fold_corners(hasher, &rotated);
}

fn fold_corners(hasher: &mut blake3::Hasher, corners: &[[f32; 3]]) {
    hasher.update(&(corners.len() as u32).to_le_bytes());
    for corner in corners {
        for axis in corner {
            hasher.update(&axis.to_le_bytes());
        }
    }
}

fn truncate(hasher: &blake3::Hasher) -> u128 {
    let bytes = hasher.finalize();
    u128::from_le_bytes(bytes.as_bytes()[..16].try_into().expect("16 of 32 bytes"))
}

impl super::GeometryResult {
    /// Face `face`'s stable identity. Geometry built without an identity
    /// table (hand-built test geometry) answers a digest of its corners
    /// ([`StableFaceId::of_hand_built_face`]).
    pub fn face_id(&self, face: usize) -> StableFaceId {
        if self.face_ids.is_empty() {
            StableFaceId::of_hand_built_face(self, face)
        } else {
            self.face_ids[face]
        }
    }

    /// The stable identity of the triangle whose first index sits at
    /// index-buffer offset `triangle`, the offset every tracer reports
    /// (`sh_bake::Hit::triangle`): its face's id and its ordinal in that
    /// face's fan.
    pub fn triangle_id(&self, triangle: u32) -> StableTriangleId {
        let face = self.face_of_triangle(triangle);
        let range = self.face_index_ranges[face];
        StableTriangleId {
            face: self.face_id(face),
            ordinal: (triangle - range.index_offset) / 3,
        }
    }

    /// The face owning index-buffer offset `triangle`. Faces own ascending,
    /// contiguous ranges in every geometry extraction and the cut produce,
    /// so a binary search finds it; a hand-built geometry out of that order
    /// falls back to a scan.
    pub(crate) fn face_of_triangle(&self, triangle: u32) -> usize {
        let ranges = &self.face_index_ranges;
        let owns = |range: &super::FaceIndexRange| {
            (range.index_offset..range.index_offset + range.index_count).contains(&triangle)
        };
        let found =
            ranges.partition_point(|range| range.index_offset + range.index_count <= triangle);
        if ranges.get(found).is_some_and(owns) {
            return found;
        }
        ranges
            .iter()
            .position(owns)
            .expect("a traced triangle lies in some face's index range")
    }
}
