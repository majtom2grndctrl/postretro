// The SH ray-record manifest's own body: the geometry and probes its records answer for, and its buckets.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality)
//
// What the next build diffs against: the triangle set (stable id and exact
// box per triangle), the probe spacing, the probes valid at it, whether the
// later bounces traced, and which bucket each referenced chunk holds. It
// names no hit sample and no light. A zstd frame behind its raw length.

use postretro_level_format::coded_plane::{BlockCodec, decode_plane_from, encode_plane};

use crate::geometry::{StableFaceId, StableTriangleId};
use crate::reach_geometry::TriangleBox;
use crate::sh_bake::ProbeLatticeCoord;

/// Raw body format marker; a new layout takes a new marker.
const BODY_MAGIC: &[u8; 8] = b"PRRMB001";
const FLAG_PATCH_RECORDS: u8 = 1;
/// Past the ray-record ceiling: the body holds nothing, and the manifest
/// references no chunk.
const FLAG_PAST_CEILING: u8 = 2;

/// Bytes per face in the raw body: stable id and triangle count.
pub(crate) const FACE_BYTES: u64 = 16 + 8 + 4;
/// Bytes per triangle in the raw body: its exact box.
pub(crate) const TRIANGLE_BYTES: u64 = 24;
/// Bytes per valid probe or bucket coordinate in the raw body.
pub(crate) const COORD_BYTES: u64 = 12;
/// The raw body's fixed fields.
const FIXED_BYTES: u64 = 8 + 1 + 32 + 4 + 24 + 5 * 8;

/// A manifest body, decoded.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct ManifestBody {
    /// Past the ceiling: no record and no geometry.
    pub(crate) past_ceiling: bool,
    /// Whether the build traced later bounces, so its patch buckets hold
    /// records.
    pub(crate) patch_records: bool,
    /// The digest of the triangle set the records answer for.
    pub(crate) geometry: [u8; 32],
    pub(crate) probe_spacing: f32,
    /// The probe grid's lattice box, `(min, dims)`: a valid probe outside it
    /// is new, one inside it whose baseline was invalid changed validity.
    pub(crate) probe_box: ([i32; 3], [u32; 3]),
    /// Every triangle, sorted by stable id, `offset` zero.
    pub(crate) triangles: Vec<TriangleBox>,
    /// Probes valid at `probe_spacing`, ascending.
    pub(crate) valid_probes: Vec<ProbeLatticeCoord>,
    /// The bucket of each patch chunk the manifest lists first, in order.
    pub(crate) patch_buckets: Vec<[i32; 3]>,
    /// The brick of each probe chunk the manifest lists after them.
    pub(crate) probe_bricks: Vec<[i32; 3]>,
}

impl ManifestBody {
    /// The body of a build priced past its ceiling: it holds nothing, so the
    /// next build under the ceiling finds no record and traces whole.
    pub(crate) fn past_ceiling() -> Self {
        Self {
            past_ceiling: true,
            ..Self::default()
        }
    }

    /// The raw body's length for these counts.
    pub(crate) fn raw_bytes(faces: u64, triangles: u64, probes: u64, buckets: u64) -> Option<u64> {
        FIXED_BYTES
            .checked_add(faces.checked_mul(FACE_BYTES)?)?
            .checked_add(triangles.checked_mul(TRIANGLE_BYTES)?)?
            .checked_add(probes.checked_add(buckets)?.checked_mul(COORD_BYTES)?)
    }

    /// The stored body: the raw length, then one zstd frame of it.
    pub(crate) fn encode(&self) -> Vec<u8> {
        let mut raw = Vec::new();
        raw.extend_from_slice(BODY_MAGIC);
        let flags = if self.past_ceiling {
            FLAG_PAST_CEILING
        } else if self.patch_records {
            FLAG_PATCH_RECORDS
        } else {
            0
        };
        raw.push(flags);
        raw.extend_from_slice(&self.geometry);
        raw.extend_from_slice(&self.probe_spacing.to_le_bytes());
        for c in self.probe_box.0 {
            raw.extend_from_slice(&c.to_le_bytes());
        }
        for d in self.probe_box.1 {
            raw.extend_from_slice(&d.to_le_bytes());
        }
        // Faces in stable order, each with its triangle count, then every
        // triangle's box face by face, ordinal by ordinal.
        let mut faces: Vec<(StableFaceId, u32)> = Vec::new();
        for triangle in &self.triangles {
            match faces.last_mut() {
                Some((face, count)) if *face == triangle.id.face => *count += 1,
                _ => faces.push((triangle.id.face, 1)),
            }
        }
        raw.extend_from_slice(&(faces.len() as u64).to_le_bytes());
        for (face, count) in &faces {
            raw.extend_from_slice(&face.geometry.to_le_bytes());
            raw.extend_from_slice(&face.variant.to_le_bytes());
            raw.extend_from_slice(&count.to_le_bytes());
        }
        raw.extend_from_slice(&(self.triangles.len() as u64).to_le_bytes());
        for triangle in &self.triangles {
            for c in triangle.min.iter().chain(&triangle.max) {
                raw.extend_from_slice(&c.to_le_bytes());
            }
        }
        write_coords(&mut raw, self.valid_probes.iter().map(|coord| coord.0));
        write_coords(&mut raw, self.patch_buckets.iter().copied());
        write_coords(&mut raw, self.probe_bricks.iter().copied());
        let mut stored = Vec::with_capacity(8 + raw.len() / 2);
        stored.extend_from_slice(&(raw.len() as u64).to_le_bytes());
        stored.extend_from_slice(&encode_plane(BlockCodec::Zstd, &raw));
        stored
    }

    /// The body `stored` holds, or `None` when it is torn or malformed.
    /// `max_raw` bounds what the decode allocates.
    pub(crate) fn decode(stored: &[u8], max_raw: u64) -> Option<Self> {
        let (raw_len, frame) = stored.split_first_chunk::<8>()?;
        let raw_len = u64::from_le_bytes(*raw_len);
        if raw_len > max_raw {
            return None;
        }
        let raw =
            decode_plane_from(BlockCodec::Zstd, frame, usize::try_from(raw_len).ok()?).ok()?;
        let mut cursor = Cursor { bytes: &raw, at: 0 };
        if cursor.take(8)? != BODY_MAGIC {
            return None;
        }
        let flags = cursor.take(1)?[0];
        let geometry: [u8; 32] = cursor.take(32)?.try_into().ok()?;
        let probe_spacing = f32::from_le_bytes(cursor.take(4)?.try_into().ok()?);
        let mut probe_box = ([0i32; 3], [0u32; 3]);
        for c in &mut probe_box.0 {
            *c = i32::from_le_bytes(cursor.take(4)?.try_into().ok()?);
        }
        for d in &mut probe_box.1 {
            *d = u32::from_le_bytes(cursor.take(4)?.try_into().ok()?);
        }
        let face_count = cursor.count(FACE_BYTES)?;
        let mut faces = Vec::with_capacity(face_count);
        for _ in 0..face_count {
            let geometry = u128::from_le_bytes(cursor.take(16)?.try_into().ok()?);
            let variant = u64::from_le_bytes(cursor.take(8)?.try_into().ok()?);
            let count = u32::from_le_bytes(cursor.take(4)?.try_into().ok()?);
            faces.push((StableFaceId { geometry, variant }, count));
        }
        let triangle_count = cursor.count(TRIANGLE_BYTES)?;
        if faces
            .iter()
            .map(|&(_, count)| count as usize)
            .sum::<usize>()
            != triangle_count
        {
            return None;
        }
        let mut triangles = Vec::with_capacity(triangle_count);
        for &(face, count) in &faces {
            for ordinal in 0..count {
                let mut c = [0f32; 6];
                for value in &mut c {
                    *value = f32::from_le_bytes(cursor.take(4)?.try_into().ok()?);
                }
                triangles.push(TriangleBox {
                    id: StableTriangleId { face, ordinal },
                    offset: 0,
                    min: [c[0], c[1], c[2]],
                    max: [c[3], c[4], c[5]],
                });
            }
        }
        let valid_probes = cursor
            .coords()?
            .into_iter()
            .map(ProbeLatticeCoord)
            .collect();
        let patch_buckets = cursor.coords()?;
        let probe_bricks = cursor.coords()?;
        if cursor.at != raw.len() {
            return None;
        }
        Some(Self {
            past_ceiling: flags & FLAG_PAST_CEILING != 0,
            patch_records: flags & FLAG_PATCH_RECORDS != 0,
            geometry,
            probe_spacing,
            probe_box,
            triangles,
            valid_probes,
            patch_buckets,
            probe_bricks,
        })
    }
}

fn write_coords(raw: &mut Vec<u8>, coords: impl ExactSizeIterator<Item = [i32; 3]>) {
    raw.extend_from_slice(&(coords.len() as u64).to_le_bytes());
    for coord in coords {
        for c in coord {
            raw.extend_from_slice(&c.to_le_bytes());
        }
    }
}

struct Cursor<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Cursor<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let end = self
            .at
            .checked_add(n)
            .filter(|&end| end <= self.bytes.len())?;
        let slice = &self.bytes[self.at..end];
        self.at = end;
        Some(slice)
    }

    /// A `u64` count of items `item_bytes` wide, refused when the rest of
    /// the body cannot hold them.
    fn count(&mut self, item_bytes: u64) -> Option<usize> {
        let count = u64::from_le_bytes(self.take(8)?.try_into().ok()?);
        let rest = (self.bytes.len() - self.at) as u64;
        (count.checked_mul(item_bytes)? <= rest).then_some(usize::try_from(count).ok()?)
    }

    fn coords(&mut self) -> Option<Vec<[i32; 3]>> {
        let count = self.count(COORD_BYTES)?;
        let mut out = Vec::with_capacity(count);
        for _ in 0..count {
            let mut coord = [0i32; 3];
            for c in &mut coord {
                *c = i32::from_le_bytes(self.take(4)?.try_into().ok()?);
            }
            out.push(coord);
        }
        Some(out)
    }
}
