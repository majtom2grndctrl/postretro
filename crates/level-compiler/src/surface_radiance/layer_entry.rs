// One light's patch-direct layer as its build-cache entry: the radiance each patch in
// its reach takes, by patch digest in stable order, and the reach geometry it was shaded
// against, so a later miss can diff against it.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality)
//
// The entry stores radiance, the light's colour and intensity baked in; never
// unit transport, visibility or a per-light coefficient (the surface radiance
// cache's IP guard). It lives only in the build cache and never reaches PRL.

use std::io::{self, Write};

use super::layer::{LayerEntry, LightDigest, SparseLayer};
use super::light_reach::{LightReach, PatchKeys};
use super::patches::Side;
use crate::geometry::{StableFaceId, StableTriangleId};
use crate::reach_geometry::TriangleBox;

// Payload layout, little-endian: magic, the light's content digest, its
// embedded-emitter flag and the patch count; then per patch in stable order
// its 16 B digest, a side mask (bit 0 front, bit 1 back) and 12 B of RGB
// radiance per set bit, front first; then the reach-triangle count and per
// triangle its stable id (16 B geometry, 8 B variant, 4 B ordinal) and exact
// box (6 × 4 B). A layout change needs an `SH_PATCH_LAYER_STAGE_VERSION`
// bump.
const MAGIC: [u8; 4] = *b"SRL2";
const HEADER_BYTES: usize = 4 + 32 + 1 + 4;
const PATCH_BYTES: usize = 16 + 1;
const SIDE_BYTES: usize = 12;
const COUNT_BYTES: usize = 4;
const TRIANGLE_BYTES: usize = 16 + 8 + 4 + 24;

/// The most an entry over `patches` patches and `triangles` reach triangles
/// holds: every side of every patch lit. `None` on overflow.
pub(super) fn entry_bytes_bound(patches: u64, triangles: u64) -> Option<u64> {
    patches
        .checked_mul((PATCH_BYTES + Side::BOTH.len() * SIDE_BYTES) as u64)?
        .checked_add(triangles.checked_mul(TRIANGLE_BYTES as u64)?)?
        .checked_add((HEADER_BYTES + COUNT_BYTES) as u64)
}

/// The exact length of the entry [`write_entry`] writes.
pub(super) fn entry_len(reach: &LightReach, layer: &SparseLayer) -> usize {
    HEADER_BYTES
        + PATCH_BYTES * reach.stable.len()
        + SIDE_BYTES * layer.entries.len()
        + COUNT_BYTES
        + TRIANGLE_BYTES * reach.triangles.len()
}

/// Write `layer` (ascending by patch, each entry's patch in `reach`) as an
/// entry, patch by patch in stable order, holding no second copy.
pub(super) fn write_entry(
    out: &mut dyn Write,
    digest: LightDigest,
    embedded: bool,
    reach: &LightReach,
    keys: &PatchKeys,
    layer: &SparseLayer,
) -> io::Result<()> {
    let count = |n: usize, what: &str| {
        u32::try_from(n)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, format!("{what} exceeds u32")))
    };
    out.write_all(&MAGIC)?;
    out.write_all(digest.as_bytes())?;
    out.write_all(&[u8::from(embedded)])?;
    out.write_all(&count(reach.stable.len(), "patch count")?.to_le_bytes())?;
    for &patch in &reach.stable {
        let at = layer.entries.partition_point(|entry| entry.patch < patch);
        let sides = layer.entries[at..]
            .iter()
            .take_while(|entry| entry.patch == patch);
        let mask = sides
            .clone()
            .fold(0u8, |mask, entry| mask | 1 << entry.side as u8);
        out.write_all(&keys.digest(patch).to_le_bytes())?;
        out.write_all(&[mask])?;
        for entry in sides {
            let mut bytes = [0u8; SIDE_BYTES];
            for (chunk, v) in bytes.as_chunks_mut::<4>().0.iter_mut().zip(entry.radiance) {
                *chunk = v.to_le_bytes();
            }
            out.write_all(&bytes)?;
        }
    }
    out.write_all(&count(reach.triangles.len(), "reach triangle count")?.to_le_bytes())?;
    for triangle in &reach.triangles {
        let mut bytes = [0u8; TRIANGLE_BYTES];
        bytes[..16].copy_from_slice(&triangle.id.face.geometry.to_le_bytes());
        bytes[16..24].copy_from_slice(&triangle.id.face.variant.to_le_bytes());
        bytes[24..28].copy_from_slice(&triangle.id.ordinal.to_le_bytes());
        for (chunk, c) in bytes[28..]
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(triangle.min.into_iter().chain(triangle.max))
        {
            *chunk = c.to_le_bytes();
        }
        out.write_all(&bytes)?;
    }
    Ok(())
}

/// A little-endian reader over an entry that fails on truncation.
struct Reader<'a> {
    at: &'a [u8],
}

impl<'a> Reader<'a> {
    fn take(&mut self, len: usize) -> Option<&'a [u8]> {
        if self.at.len() < len {
            return None;
        }
        let (head, rest) = self.at.split_at(len);
        self.at = rest;
        Some(head)
    }

    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }

    fn u128(&mut self) -> Option<u128> {
        Some(u128::from_le_bytes(self.take(16)?.try_into().ok()?))
    }

    /// The header's light digest, flag and patch count, or `None` on a
    /// wrong magic or flag byte.
    fn header(&mut self) -> Option<([u8; 32], bool, usize)> {
        if self.take(4)? != MAGIC {
            return None;
        }
        let digest: [u8; 32] = self.take(32)?.try_into().ok()?;
        let embedded = match self.take(1)?[0] {
            0 => false,
            1 => true,
            _ => return None,
        };
        Some((digest, embedded, self.u32()? as usize))
    }

    /// One patch record: its digest and the radiance of each lit side.
    fn patch(&mut self) -> Option<(u128, [Option<[f32; 3]>; 2])> {
        let digest = self.u128()?;
        let mask = self.take(1)?[0];
        if mask > 0b11 {
            return None;
        }
        let mut sides = [None; 2];
        for side in Side::BOTH {
            if mask & (1 << side as u8) != 0 {
                let bytes = self.take(SIDE_BYTES)?;
                let mut radiance = [0.0f32; 3];
                for (v, chunk) in radiance.iter_mut().zip(bytes.as_chunks::<4>().0) {
                    *v = f32::from_le_bytes(*chunk);
                }
                sides[side as usize] = Some(radiance);
            }
        }
        Some((digest, sides))
    }
}

/// Decode a hit: the entry's layer over this build's patch indices. `None`
/// when the bytes are not this light's layer over `reach`: another light or
/// flag, another patch count or digest at any stable position, another
/// triangle count, or a length that does not match. The reach triangles
/// are checked by count alone; the key that hit names them.
pub(super) fn decode_hit(
    bytes: &[u8],
    digest: LightDigest,
    embedded: bool,
    reach: &LightReach,
    keys: &PatchKeys,
) -> Option<SparseLayer> {
    let mut reader = Reader { at: bytes };
    let (stored, flag, patches) = reader.header()?;
    if stored != *digest.as_bytes() || flag != embedded || patches != reach.stable.len() {
        return None;
    }
    // The lit sides the body holds, from its length: exact, so the layer
    // holds no growth slack.
    let fixed =
        HEADER_BYTES + PATCH_BYTES * patches + COUNT_BYTES + TRIANGLE_BYTES * reach.triangles.len();
    let sides = bytes.len().checked_sub(fixed)?;
    if sides % SIDE_BYTES != 0 {
        return None;
    }
    let lit = sides / SIDE_BYTES;
    let mut entries = Vec::with_capacity(lit);
    #[cfg(test)]
    let held = crate::live_bytes::hold_vec("patch layers", &entries);
    for &patch in &reach.stable {
        let (stored, radiance) = reader.patch()?;
        if stored != keys.digest(patch) {
            return None;
        }
        for side in Side::BOTH {
            if let Some(radiance) = radiance[side as usize] {
                if entries.len() == lit {
                    return None;
                }
                entries.push(LayerEntry {
                    patch,
                    side,
                    radiance,
                });
            }
        }
    }
    if entries.len() != lit
        || reader.u32()? as usize != reach.triangles.len()
        || reader.at.len() != TRIANGLE_BYTES * reach.triangles.len()
    {
        return None;
    }
    entries.sort_unstable_by_key(|entry| (entry.patch, entry.side));
    Some(SparseLayer {
        entries,
        #[cfg(test)]
        held,
    })
}

/// One patch of a baseline: its digest and what each side stored.
#[derive(Clone, Copy, Debug)]
pub(super) struct BaselinePatch {
    pub(super) digest: u128,
    pub(super) sides: [Option<[f32; 3]>; 2],
}

/// A baseline layer a warm miss diffs against: decoded whole, read-only.
pub(super) struct BaselineLayer {
    pub(super) embedded: bool,
    /// Sorted by digest.
    patches: Vec<BaselinePatch>,
    /// Sorted by stable id; each box exact, unpadded.
    pub(super) triangles: Vec<TriangleBox>,
    #[cfg(test)]
    _held: crate::live_bytes::Held,
}

impl BaselineLayer {
    /// The baseline's record of a patch of digest `digest`.
    pub(super) fn patch(&self, digest: u128) -> Option<&BaselinePatch> {
        self.patches
            .binary_search_by_key(&digest, |patch| patch.digest)
            .ok()
            .map(|at| &self.patches[at])
    }
}

/// Host bytes a decoded baseline of at most `patches` patches and
/// `triangles` triangles holds.
pub(super) fn baseline_bytes(patches: u64, triangles: u64) -> Option<u64> {
    patches
        .checked_mul(size_of::<BaselinePatch>() as u64)?
        .checked_add(triangles.checked_mul(size_of::<TriangleBox>() as u64)?)
}

/// Decode a baseline entry of the light with content `digest`, refusing one
/// holding more than `max_patches` patches or `max_triangles` triangles: the
/// bake prices a baseline that large and no larger. `None` on any
/// truncation, trailing byte, non-finite box or another light's digest.
pub(super) fn decode_baseline(
    bytes: &[u8],
    digest: LightDigest,
    max_patches: usize,
    max_triangles: usize,
) -> Option<BaselineLayer> {
    let mut reader = Reader { at: bytes };
    let (stored, embedded, count) = reader.header()?;
    if stored != *digest.as_bytes() || count > max_patches {
        return None;
    }
    let mut patches = Vec::with_capacity(count);
    for _ in 0..count {
        let (digest, sides) = reader.patch()?;
        patches.push(BaselinePatch { digest, sides });
    }
    patches.sort_unstable_by_key(|patch| patch.digest);
    let count = reader.u32()? as usize;
    if count > max_triangles || reader.at.len() != count.checked_mul(TRIANGLE_BYTES)? {
        return None;
    }
    let mut triangles = Vec::with_capacity(count);
    for _ in 0..count {
        let b = reader.take(TRIANGLE_BYTES)?;
        let f =
            |i: usize| f32::from_le_bytes(b[28 + 4 * i..32 + 4 * i].try_into().expect("4 bytes"));
        let (min, max) = ([f(0), f(1), f(2)], [f(3), f(4), f(5)]);
        if !min.iter().chain(&max).all(|c| c.is_finite()) {
            return None;
        }
        triangles.push(TriangleBox {
            id: StableTriangleId {
                face: StableFaceId {
                    geometry: u128::from_le_bytes(b[..16].try_into().expect("16 bytes")),
                    variant: u64::from_le_bytes(b[16..24].try_into().expect("8 bytes")),
                },
                ordinal: u32::from_le_bytes(b[24..28].try_into().expect("4 bytes")),
            },
            offset: u32::MAX,
            min,
            max,
        });
    }
    Some(BaselineLayer {
        embedded,
        #[cfg(test)]
        _held: crate::live_bytes::hold(
            "patch layer baseline",
            (patches.capacity() * size_of::<BaselinePatch>()
                + triangles.capacity() * size_of::<TriangleBox>()) as u64,
        ),
        patches,
        triangles,
    })
}
