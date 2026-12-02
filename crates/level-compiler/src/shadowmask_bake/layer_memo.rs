// The per-layer ShadowmaskAtlas memo: one bake layer's owners, mask offsets, encoded
// mask blocks and drop report, keyed on that layer's placements, its eligible
// partitions and their lights' photometric fields, spec indices and id-40 membership,
// and every cut face on it with its estimate and the partitions of every layer it spans.
// See: context/lib/build_pipeline.md §Build Cache (ShadowmaskAtlas — per-layer output)

use postretro_level_format::coded_plane::{BlockCodec, CodecIdentity};
use postretro_level_format::shadowmask_atlas::{
    FaceOwners, MaskExtents, MaskOffset, NO_FACE_OWNERS, SHADOWMASK_OWNER_CHANNELS,
    ShadowmaskAtlasSection,
};

use super::SHADOWMASK_ATLAS_STAGE_VERSION;
use super::eligibility::EligibleLight;
use super::ownership::{DropSite, FaceChannels, LIT_TEXEL_FLOOR, OwnerDrop};
use crate::cache::{CacheKey, StageCache};
use crate::lightmap_bake::CutParent;
use crate::lightmap_layer::{self, LayerKeyContext, SharedAtlas, partition_cache_key};

/// Stage id of one bake layer's ShadowmaskAtlas memo.
pub(crate) const SHADOWMASK_LAYER_STAGE: &str = "shadowmask_layer";

/// Bump when the entry's layout changes, or one layer's ownership, mask
/// fill or encode can change without its key changing. The key also folds
/// [`SHADOWMASK_ATLAS_STAGE_VERSION`], which covers the same pipeline.
///
/// v1: owners, mask offsets, mask blocks, drops and demand of one layer.
pub(crate) const SHADOWMASK_LAYER_VERSION: u32 = 1;

/// What the per-layer keys read from the lightmap stage's keys.
pub(crate) struct LayerKeyInputs<'k> {
    pub(crate) context: &'k LayerKeyContext,
    /// A light's partition key input on a bake layer, by source index;
    /// `None` where its range reaches no chart of that layer.
    pub(crate) partition: &'k dyn Fn(usize, u32) -> Option<[u8; 32]>,
}

/// One bake layer's memo key and the orders its entry names things in.
pub(super) struct ShadowmaskLayerKey {
    pub(super) key: CacheKey,
    /// The layer's faces, ascending: the order its mask blocks pack them.
    faces: Vec<usize>,
    /// The layer's blocks, by block id, in (y, x) order.
    blocks: Vec<usize>,
    /// Every cut face with a sub-face on the layer, by cut index, in
    /// content order: a stored cut-face drop names its cut by position here.
    cuts: Vec<usize>,
    /// Every partition entry the key folds: a hit stands in for them.
    partitions: Vec<[u8; 32]>,
}

/// One layer's stored outcome.
pub(super) struct ShadowmaskLayerHit {
    pub(super) any_owner: bool,
    pub(super) identity_blocks: u32,
    pub(super) demand: u32,
    pub(super) faces: Vec<(usize, FaceOwners, MaskOffset)>,
    pub(super) blocks: Vec<(usize, MaskExtents, [Vec<u8>; 2])>,
    pub(super) drops: Vec<OwnerDrop>,
}

/// One baked layer's outcome as the fill finished it, for its entry.
pub(super) struct LayerOutcome<'s> {
    pub(super) section: &'s ShadowmaskAtlasSection,
    pub(super) identity_blocks: u32,
    pub(super) demand: u32,
    pub(super) drops: Vec<OwnerDrop>,
}

/// The bake layers each cut face's sub-faces sit on, ascending.
pub(super) fn cut_layers(cut: &CutParent, shared: &SharedAtlas<'_>) -> Vec<u32> {
    let mut layers: Vec<u32> = cut
        .faces
        .clone()
        .map(|face| shared.placements[face].layer)
        .collect();
    layers.sort_unstable();
    layers.dedup();
    layers
}

/// Key every bake layer.
#[allow(clippy::too_many_arguments)]
pub(super) fn shadowmask_layer_keys(
    eligible: &[EligibleLight<'_>],
    inputs: &LayerKeyInputs<'_>,
    shared: &SharedAtlas<'_>,
    cut_parents: &[CutParent],
    cut_owners: &[FaceChannels],
    layer_count: u32,
    codec: BlockCodec,
) -> Vec<ShadowmaskLayerKey> {
    let context = inputs.context;
    let mut prefix = blake3::Hasher::new();
    prefix.update(b"postretro shadowmask layer v1\0");
    for word in [
        SHADOWMASK_LAYER_VERSION,
        SHADOWMASK_ATLAS_STAGE_VERSION,
        lightmap_layer::LAYER_FORMAT_VERSION,
        LIT_TEXEL_FLOOR,
        crate::ray_traversal::TRACER_EPOCH,
        shared.atlas_width,
        shared.atlas_height,
    ] {
        prefix.update(&word.to_le_bytes());
    }
    CodecIdentity::current(codec).fold_into(&mut prefix);

    let mut layer_faces: Vec<Vec<usize>> = vec![Vec::new(); layer_count as usize];
    for (face, placement) in shared.placements.iter().enumerate() {
        layer_faces[placement.layer as usize].push(face);
    }
    let mut layer_blocks: Vec<Vec<usize>> = vec![Vec::new(); layer_count as usize];
    for (id, block) in shared.layout.blocks.iter().enumerate() {
        layer_blocks[block.layer as usize].push(id);
    }
    let mut layer_cuts: Vec<Vec<usize>> = vec![Vec::new(); layer_count as usize];
    let spans: Vec<Vec<u32>> = cut_parents
        .iter()
        .map(|cut| cut_layers(cut, shared))
        .collect();
    for (c, span) in spans.iter().enumerate() {
        for &layer in span {
            layer_cuts[layer as usize].push(c);
        }
    }
    // Each light's eligible partition on each layer, in eligible order.
    let eligible_on = |layer: u32| -> Vec<(&EligibleLight<'_>, [u8; 32])> {
        eligible
            .iter()
            .filter_map(|light| Some((light, (inputs.partition)(light.source_index, layer)?)))
            .collect()
    };

    (0..layer_count)
        .map(|layer| {
            let faces = std::mem::take(&mut layer_faces[layer as usize]);
            let mut blocks = std::mem::take(&mut layer_blocks[layer as usize]);
            blocks.sort_by_key(|&id| {
                let block = &shared.layout.blocks[id];
                (block.y, block.x)
            });
            let mut hasher = prefix.clone();
            hasher.update(&(blocks.len() as u32).to_le_bytes());
            for &id in &blocks {
                let block = &shared.layout.blocks[id];
                for word in [block.x, block.y, block.width, block.height] {
                    hasher.update(&word.to_le_bytes());
                }
            }
            hasher.update(&(faces.len() as u32).to_le_bytes());
            for &face in &faces {
                context.fold_placed_chart(&mut hasher, face, &shared.placements[face]);
                let block = shared.layout.chart_blocks[face] as usize;
                let slot = blocks
                    .iter()
                    .position(|&id| id == block)
                    .unwrap_or(usize::MAX);
                hasher.update(&(slot as u64).to_le_bytes());
            }
            let mut partitions = Vec::new();
            let own = eligible_on(layer);
            hasher.update(&(own.len() as u32).to_le_bytes());
            for (light, input) in &own {
                hasher.update(&light.spec_index.to_le_bytes());
                hasher.update(&[u8::from(light.promoted)]);
                hasher.update(input);
                for c in light.light.color {
                    hasher.update(&c.to_bits().to_le_bytes());
                }
                hasher.update(&light.light.intensity.to_bits().to_le_bytes());
                partitions.push(*input);
            }
            let mut cuts = std::mem::take(&mut layer_cuts[layer as usize]);
            cuts.sort_unstable_by_key(|&c| context.chart_id(cut_parents[c].faces.start as u32));
            hasher.update(&(cuts.len() as u32).to_le_bytes());
            for &c in &cuts {
                context.fold_cut(&mut hasher, &cut_parents[c]);
                let owners = cut_owners[c].to_bytes();
                hasher.update(&(owners.len() as u32).to_le_bytes());
                hasher.update(&owners);
                // A cut face's exact counts sum over every layer it spans.
                hasher.update(&(spans[c].len() as u32).to_le_bytes());
                for &spanned in &spans[c] {
                    let lights = eligible_on(spanned);
                    hasher.update(&(lights.len() as u32).to_le_bytes());
                    for (light, input) in lights {
                        hasher.update(&light.spec_index.to_le_bytes());
                        hasher.update(&input);
                        partitions.push(input);
                    }
                }
            }
            partitions.sort_unstable();
            partitions.dedup();
            ShadowmaskLayerKey {
                key: CacheKey::new(
                    SHADOWMASK_LAYER_STAGE,
                    SHADOWMASK_LAYER_VERSION,
                    hasher.finalize().as_bytes(),
                ),
                faces,
                blocks,
                cuts,
                partitions,
            }
        })
        .collect()
}

impl ShadowmaskLayerKey {
    /// Every partition entry the key folds, which a hit stands in for.
    pub(super) fn mark_partitions_used(&self, cache: &StageCache) {
        for input in &self.partitions {
            cache.mark_used(&partition_cache_key(input));
        }
    }

    /// The layer's outcome, or `None` when the entry is absent or does not
    /// fit this layer.
    pub(super) fn read(
        &self,
        cache: &StageCache,
        cut_parents: &[CutParent],
    ) -> Option<ShadowmaskLayerHit> {
        let bytes = cache.get(&self.key)?;
        let hit = self.decode(&bytes, cut_parents);
        if hit.is_none() {
            log::warn!("[Compiler] corrupt ShadowmaskAtlas layer entry, re-baking the layer");
        }
        hit
    }

    fn decode(&self, bytes: &[u8], cut_parents: &[CutParent]) -> Option<ShadowmaskLayerHit> {
        let mut reader = Reader { bytes };
        let any_owner = match reader.take(1)?[0] {
            0 => false,
            1 => true,
            _ => return None,
        };
        let identity_blocks = reader.u32()?;
        let demand = reader.u32()?;
        if reader.u32()? as usize != self.faces.len() {
            return None;
        }
        let mut faces = Vec::with_capacity(self.faces.len());
        for &face in &self.faces {
            let mut owners = NO_FACE_OWNERS;
            for owner in &mut owners {
                *owner = reader.u16()?;
            }
            let offset = [reader.u16()? as i16, reader.u16()? as i16];
            faces.push((face, owners, offset));
        }
        if reader.u32()? as usize != self.blocks.len() {
            return None;
        }
        let mut blocks = Vec::with_capacity(self.blocks.len());
        for &id in &self.blocks {
            let extents = MaskExtents {
                mask: (reader.u16()?, reader.u16()?),
                plane_b: (reader.u16()?, reader.u16()?),
            };
            let planes = [reader.plane()?, reader.plane()?];
            blocks.push((id, extents, planes));
        }
        let drop_count = reader.u32()? as usize;
        let mut drops = Vec::with_capacity(drop_count.min(bytes.len() / 16));
        for _ in 0..drop_count {
            let kind = reader.u32()?;
            let ordinal = reader.u32()? as usize;
            let site = match kind {
                0 => DropSite::Face(*self.faces.get(ordinal)? as u32),
                1 => {
                    let cut = &cut_parents[*self.cuts.get(ordinal)?];
                    DropSite::CutFace {
                        parent: cut.parent,
                        first_face: cut.faces.start as u32,
                        last_face: cut.faces.end as u32 - 1,
                    }
                }
                _ => return None,
            };
            drops.push(OwnerDrop {
                site,
                spec_index: u16::try_from(reader.u32()?).ok()?,
                lit_texels: reader.u32()?,
            });
        }
        reader.bytes.is_empty().then_some(ShadowmaskLayerHit {
            any_owner,
            identity_blocks,
            demand,
            faces,
            blocks,
            drops,
        })
    }

    /// Write the layer's outcome.
    pub(super) fn write(
        &self,
        cache: &StageCache,
        outcome: &LayerOutcome<'_>,
        cut_parents: &[CutParent],
    ) {
        let section = outcome.section;
        let any_owner = self
            .faces
            .iter()
            .any(|&face| section.owners[face] != NO_FACE_OWNERS);
        let mut out = Vec::new();
        out.push(u8::from(any_owner));
        out.extend_from_slice(&outcome.identity_blocks.to_le_bytes());
        out.extend_from_slice(&outcome.demand.to_le_bytes());
        out.extend_from_slice(&(self.faces.len() as u32).to_le_bytes());
        for &face in &self.faces {
            for owner in section.owners[face] {
                out.extend_from_slice(&owner.to_le_bytes());
            }
            for offset in section.mask_offsets[face] {
                out.extend_from_slice(&(offset as u16).to_le_bytes());
            }
        }
        out.extend_from_slice(&(self.blocks.len() as u32).to_le_bytes());
        for &id in &self.blocks {
            let extents = section.extents[id];
            for edge in [
                extents.mask.0,
                extents.mask.1,
                extents.plane_b.0,
                extents.plane_b.1,
            ] {
                out.extend_from_slice(&edge.to_le_bytes());
            }
            for plane in &section.blocks[id] {
                out.extend_from_slice(&(plane.len() as u64).to_le_bytes());
                out.extend_from_slice(plane);
            }
        }
        out.extend_from_slice(&(outcome.drops.len() as u32).to_le_bytes());
        for drop in &outcome.drops {
            let (kind, ordinal) = match drop.site {
                DropSite::Face(face) => (0u32, self.faces.iter().position(|&f| f == face as usize)),
                DropSite::CutFace { first_face, .. } => (
                    1u32,
                    self.cuts
                        .iter()
                        .position(|&c| cut_parents[c].faces.start == first_face as usize),
                ),
            };
            // A drop is only ever reported on a face or cut of its layer;
            // anything else would not replay, so keep no entry.
            let Some(ordinal) = ordinal else {
                return;
            };
            for word in [
                kind,
                ordinal as u32,
                u32::from(drop.spec_index),
                drop.lit_texels,
            ] {
                out.extend_from_slice(&word.to_le_bytes());
            }
        }
        cache.put(&self.key, &out);
    }
}

const _: () = assert!(SHADOWMASK_OWNER_CHANNELS == 4);

/// A little cursor over an entry; every read fails soft on truncation.
struct Reader<'a> {
    bytes: &'a [u8],
}

impl<'a> Reader<'a> {
    fn take(&mut self, len: usize) -> Option<&'a [u8]> {
        if self.bytes.len() < len {
            return None;
        }
        let (head, rest) = self.bytes.split_at(len);
        self.bytes = rest;
        Some(head)
    }

    fn u16(&mut self) -> Option<u16> {
        Some(u16::from_le_bytes(self.take(2)?.try_into().ok()?))
    }

    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }

    fn plane(&mut self) -> Option<Vec<u8>> {
        let len = usize::try_from(u64::from_le_bytes(self.take(8)?.try_into().ok()?)).ok()?;
        Some(self.take(len)?.to_vec())
    }
}
