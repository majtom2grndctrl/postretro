// The mover-absent later bounces' memo: id 34's later bounces per static
// patch, keyed on the mover memos' whole-world key, so a build whose id 34
// comes from the cache re-bakes a mover without re-tracing them.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality)

use std::io::Write;

use super::absent_bounces::AbsentLaterBounces;
use crate::cache::{CacheKey, StageCache};
use crate::geometry::GeometryResult;
use crate::surface_radiance::{LATER_BOUNCE_COUNT, PatchSet, patch_identity_order};

/// The memo's cache stage. Bump the version when the payload changes. What
/// the layers are computed from (the patch set, bounce one's layers, the
/// bounce materials, the later bounces' count, rays and patch lookup, the
/// fill and the tracer epoch) all fold through the whole-world key.
const STAGE_ID: &str = "mover_absent_bounces";
/// 1: id 34's later bounces, each a front side per static patch.
/// 2: keyed on the whole-world key by stable content, never id 34's volume
/// key; the patches run in identity order (face stable id, then cell), so
/// a renumbering that keeps every patch reads the same entry.
const STAGE_VERSION: u32 = 2;

/// The memo under one whole-world key.
pub(crate) struct AbsentBounceMemo<'c> {
    cache: &'c StageCache,
    key: CacheKey,
}

impl<'c> AbsentBounceMemo<'c> {
    /// `world` is the whole-world key
    /// (`surface_radiance::world_key::mover_world_key`): the layers are a
    /// function of exactly what it folds.
    pub(crate) fn new(cache: &'c StageCache, world: &[u8; 32]) -> Self {
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"mover absent later bounces\0");
        hasher.update(world);
        Self {
            cache,
            key: CacheKey::new(STAGE_ID, STAGE_VERSION, hasher.finalize().as_bytes()),
        }
    }

    /// The layers over `patches`, in patch order, or `None` on a miss. A
    /// payload over another patch count, with more layers than id 34
    /// gathers, or torn, is corrupt: a miss that re-traces. Logs one
    /// `[cache]` line. Runs outside any governor permit.
    pub(crate) fn get(
        &self,
        patches: &PatchSet,
        geometry: &GeometryResult,
    ) -> Option<AbsentLaterBounces> {
        let found = self.cache.get(&self.key).and_then(|bytes| {
            #[cfg(test)]
            let _payload = crate::live_bytes::hold_vec("mover absent bounce memo", &bytes);
            let decoded = decode(&bytes, &patch_identity_order(patches, geometry));
            if decoded.is_none() {
                log::warn!("[cache] corrupt {STAGE_ID} entry, re-tracing");
            }
            decoded
        });
        log::info!(
            "[cache] {STAGE_ID} {}",
            if found.is_some() { "hit" } else { "miss" }
        );
        found
    }

    /// Keep the entry in this build's record without reading it, so a warm
    /// build that needs no layers still holds them for the next mover edit.
    pub(crate) fn mark_used(&self) {
        self.cache.mark_used(&self.key);
    }

    /// Store `bounces` over `patches`, streamed in identity order. Runs
    /// outside any governor permit.
    pub(crate) fn put(
        &self,
        bounces: &AbsentLaterBounces,
        patches: &PatchSet,
        geometry: &GeometryResult,
    ) {
        let order = patch_identity_order(patches, geometry);
        let len = 4 + 8 + (bounces.layers.len() * order.len() * size_of::<[f32; 3]>()) as u64;
        self.cache
            .put_streamed(&self.key, len, |writer| encode(writer, bounces, &order));
    }
}

/// `u32` layer count, `u64` patch count, then each layer's front sides in
/// identity order as little-endian `f32` RGB. `order` is
/// [`patch_identity_order`]: the patch at each identity rank.
fn encode(
    writer: &mut dyn Write,
    bounces: &AbsentLaterBounces,
    order: &[u32],
) -> std::io::Result<()> {
    writer.write_all(&(bounces.layers.len() as u32).to_le_bytes())?;
    writer.write_all(&(order.len() as u64).to_le_bytes())?;
    for layer in &bounces.layers {
        debug_assert_eq!(layer.len(), order.len(), "one front side per patch");
        for &patch in order {
            for component in layer[patch as usize] {
                writer.write_all(&component.to_le_bytes())?;
            }
        }
    }
    Ok(())
}

/// The layers in patch order, each value placed at the patch `order` names
/// for its rank.
fn decode(bytes: &[u8], order: &[u32]) -> Option<AbsentLaterBounces> {
    let patch_count = order.len();
    let layers = u32::from_le_bytes(bytes.get(0..4)?.try_into().ok()?);
    let patches = u64::from_le_bytes(bytes.get(4..12)?.try_into().ok()?);
    if layers > LATER_BOUNCE_COUNT || patches != patch_count as u64 {
        return None;
    }
    let body = &bytes[12..];
    let layer_bytes = patch_count.checked_mul(size_of::<[f32; 3]>())?;
    if body.len() != layer_bytes.checked_mul(layers as usize)? {
        return None;
    }
    let layers = (0..layers as usize)
        .map(|index| {
            let mut layer = vec![[0.0; 3]; patch_count];
            let values = body[index * layer_bytes..(index + 1) * layer_bytes]
                .as_chunks::<12>()
                .0;
            for (&patch, value) in order.iter().zip(values) {
                layer[patch as usize] = [0, 1, 2].map(|c| {
                    f32::from_le_bytes(value[4 * c..4 * c + 4].try_into().expect("four bytes"))
                });
            }
            layer
        })
        .collect();
    Some(AbsentLaterBounces { layers })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bounces() -> AbsentLaterBounces {
        AbsentLaterBounces {
            layers: (0..3)
                .map(|layer| {
                    (0..5)
                        .map(|patch| [layer as f32, patch as f32 * 0.5, -1.25e-7])
                        .collect()
                })
                .collect(),
        }
    }

    fn encoded(bounces: &AbsentLaterBounces, order: &[u32]) -> Vec<u8> {
        let mut bytes = Vec::new();
        encode(&mut bytes, bounces, order).expect("encodes");
        bytes
    }

    // The memo hands back the layers bit for bit, and refuses another patch
    // count, more layers than id 34 gathers and a torn payload.
    #[test]
    fn the_absent_bounce_payload_round_trips_and_refuses_malformed_ones() {
        let bounces = bounces();
        let order = [0, 1, 2, 3, 4];
        let bytes = encoded(&bounces, &order);
        assert_eq!(decode(&bytes, &order), Some(bounces.clone()));
        assert_eq!(decode(&bytes, &order[..4]), None, "another patch count");
        let mut many = bytes.clone();
        many[0..4].copy_from_slice(&(LATER_BOUNCE_COUNT + 1).to_le_bytes());
        assert_eq!(
            decode(&many, &order),
            None,
            "more layers than id 34 gathers"
        );
        let mut torn = bytes;
        torn.pop();
        assert_eq!(decode(&torn, &order), None, "a torn layer");
        let none = AbsentLaterBounces::default();
        assert_eq!(
            decode(&encoded(&none, &order), &order),
            Some(none),
            "no layer"
        );
    }

    // A renumbering that keeps every patch reads the entry the other
    // numbering wrote: the payload runs in identity order, and each value
    // lands back on the patch that holds that identity.
    #[test]
    fn a_renumbered_patch_set_reads_its_values_back_by_identity() {
        let bounces = bounces();
        // Identity ranks 0..5 are patches 3, 0, 4, 1, 2 in the writer's
        // numbering; the reader numbers patch p of the writer as 4 - p.
        let writer = [3, 0, 4, 1, 2];
        let reader: Vec<u32> = writer.iter().map(|&patch| 4 - patch).collect();
        let read = decode(&encoded(&bounces, &writer), &reader).expect("decodes");
        for (layer, read) in bounces.layers.iter().zip(&read.layers) {
            for patch in 0..5 {
                assert_eq!(read[4 - patch], layer[patch]);
            }
        }
    }
}
