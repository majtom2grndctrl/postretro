// The SH ray-chunk memo's payloads: a patch bucket's summed values for one pass, a probe brick's gathered probes.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality)
//
// IP guard (owner): an entry holds summed outputs only — per patch its
// gathered value, per probe its coefficients, moments and depth-tile
// candidate. No per-light value, no hit list and no digest: digests go into
// the key alone and are recomputed every build.

use postretro_level_format::probe_depth_tiles::PROBE_DEPTH_TILE_TEXELS;

use crate::sh_bake::{BakedProbe, DepthCandidate};

/// Bytes a patch bucket entry of `members` patches holds.
pub(crate) fn patch_entry_bytes(members: u64) -> Option<u64> {
    members.checked_mul(12)?.checked_add(4)
}

/// One pass's gathered value per patch, in the bucket's stored order.
pub(crate) fn encode_patch(values: &[[f32; 3]]) -> Vec<u8> {
    let mut out = Vec::with_capacity(4 + 12 * values.len());
    out.extend_from_slice(&(values.len() as u32).to_le_bytes());
    for value in values {
        for channel in value {
            out.extend_from_slice(&channel.to_bits().to_le_bytes());
        }
    }
    out
}

/// A patch entry's values, or `None` when it does not hold `members`.
pub(crate) fn decode_patch(bytes: &[u8], members: usize) -> Option<Vec<[f32; 3]>> {
    let (count, rest) = bytes.split_first_chunk::<4>()?;
    if u32::from_le_bytes(*count) as usize != members || rest.len() != 12 * members {
        return None;
    }
    Some(
        rest.as_chunks::<12>()
            .0
            .iter()
            .map(|value| std::array::from_fn(|c| f32::from_le_bytes(word(value, c))))
            .collect(),
    )
}

fn word(bytes: &[u8], index: usize) -> [u8; 4] {
    bytes[4 * index..4 * index + 4]
        .try_into()
        .expect("four bytes")
}

/// One member of a probe brick as its gather left it: an invalid probe,
/// or a valid one's coefficients and moments with the depth-tile candidate
/// it offered.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum StoredProbe {
    Invalid,
    Valid {
        probe: StoredMoments,
        candidate: Option<Box<DepthCandidate>>,
    },
}

/// A valid probe's gathered output.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct StoredMoments {
    pub(crate) coefficients: [f32; 27],
    pub(crate) mean_distance: u16,
    pub(crate) mean_sq_distance: u16,
}

impl StoredMoments {
    pub(crate) fn of(probe: &BakedProbe) -> Self {
        Self {
            coefficients: probe.coefficients,
            mean_distance: probe.metadata.mean_distance,
            mean_sq_distance: probe.metadata.mean_sq_distance,
        }
    }

    pub(crate) fn baked(&self) -> BakedProbe {
        BakedProbe::gathered(self.coefficients, self.mean_distance, self.mean_sq_distance)
    }
}

const INVALID: u8 = 0;
const VALID: u8 = 1;
const VALID_WITH_TILE: u8 = 2;

/// Bytes a valid probe takes at most: its flag, coefficients and moments,
/// and a candidate's score and tile.
const PROBE_BYTES_MAX: u64 = 1 + 27 * 4 + 4 + 4 + 4 * PROBE_DEPTH_TILE_TEXELS as u64;

/// Bytes a probe brick entry of `members` probes holds at most.
pub(crate) fn brick_entry_bytes(members: u64) -> Option<u64> {
    members.checked_mul(PROBE_BYTES_MAX)?.checked_add(4)
}

/// A brick's members in brick order.
pub(crate) fn encode_brick(probes: &[StoredProbe]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&(probes.len() as u32).to_le_bytes());
    for stored in probes {
        match stored {
            StoredProbe::Invalid => out.push(INVALID),
            StoredProbe::Valid { probe, candidate } => {
                out.push(if candidate.is_some() {
                    VALID_WITH_TILE
                } else {
                    VALID
                });
                for c in probe.coefficients {
                    out.extend_from_slice(&c.to_bits().to_le_bytes());
                }
                out.extend_from_slice(&probe.mean_distance.to_le_bytes());
                out.extend_from_slice(&probe.mean_sq_distance.to_le_bytes());
                if let Some(candidate) = candidate {
                    out.extend_from_slice(&candidate.score.to_bits().to_le_bytes());
                    for texel in candidate.tile {
                        for half in texel {
                            out.extend_from_slice(&half.to_le_bytes());
                        }
                    }
                }
            }
        }
    }
    out
}

/// A brick entry's members, or `None` when it does not decode to exactly
/// `valid.len()` members whose validity is `valid`'s.
pub(crate) fn decode_brick(bytes: &[u8], valid: &[bool]) -> Option<Vec<StoredProbe>> {
    let mut reader = Reader(bytes);
    if reader.u32()? as usize != valid.len() {
        return None;
    }
    let mut probes = Vec::with_capacity(valid.len());
    for &is_valid in valid {
        let flag = reader.take(1)?[0];
        let stored = match (flag, is_valid) {
            (INVALID, false) => StoredProbe::Invalid,
            (VALID | VALID_WITH_TILE, true) => {
                let mut coefficients = [0.0f32; 27];
                for c in &mut coefficients {
                    *c = f32::from_bits(reader.u32()?);
                }
                let probe = StoredMoments {
                    coefficients,
                    mean_distance: reader.u16()?,
                    mean_sq_distance: reader.u16()?,
                };
                let candidate = if flag == VALID_WITH_TILE {
                    let score = f32::from_bits(reader.u32()?);
                    let mut tile = [[0u16; 2]; PROBE_DEPTH_TILE_TEXELS];
                    for texel in &mut tile {
                        *texel = [reader.u16()?, reader.u16()?];
                    }
                    Some(Box::new(DepthCandidate { score, tile }))
                } else {
                    None
                };
                StoredProbe::Valid { probe, candidate }
            }
            _ => return None,
        };
        probes.push(stored);
    }
    reader.0.is_empty().then_some(probes)
}

struct Reader<'b>(&'b [u8]);

impl<'b> Reader<'b> {
    fn take(&mut self, n: usize) -> Option<&'b [u8]> {
        if self.0.len() < n {
            return None;
        }
        let (head, rest) = self.0.split_at(n);
        self.0 = rest;
        Some(head)
    }

    fn u32(&mut self) -> Option<u32> {
        self.take(4)
            .map(|b| u32::from_le_bytes(b.try_into().expect("four bytes")))
    }

    fn u16(&mut self) -> Option<u16> {
        self.take(2)
            .map(|b| u16::from_le_bytes(b.try_into().expect("two bytes")))
    }
}
