// The per-layer ShadowmaskAtlas memo: one bake layer's owners, mask offsets, encoded
// mask blocks and drop report, keyed on its placements, its cut faces and their estimates,
// its live eligible lights, and the live eligible lights across its cut group.
// See: context/lib/build_pipeline.md §Build Cache (ShadowmaskAtlas — per-layer output)

use postretro_level_format::coded_plane::{BlockCodec, CodecIdentity};
use postretro_level_format::shadowmask_atlas::{
    FaceOwners, MaskExtents, MaskOffset, NO_FACE_OWNERS, SHADOWMASK_OWNER_CHANNELS,
    ShadowmaskAtlasSection,
};

use super::SHADOWMASK_ATLAS_STAGE_VERSION;
use super::cut_groups::{CutGroups, cut_layers};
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
/// v2: the key folds live lights only, its own with their exact reach, and
/// its whole cut group's live lights' indices.
/// v3: the cut-group digest also folds every live light's colour, intensity
/// and exact reach.
pub(crate) const SHADOWMASK_LAYER_VERSION: u32 = 3;

/// What the per-layer keys read from the lightmap stage's keys.
pub(crate) struct LayerKeyInputs<'k> {
    pub(crate) context: &'k LayerKeyContext,
    /// A light's partition key input on a bake layer, by source index;
    /// `None` where its range reaches no chart of that layer.
    pub(crate) partition: &'k dyn Fn(usize, u32) -> Option<[u8; 32]>,
    /// Whether a light, by source index, is live on a bake layer under the
    /// inert verdicts read so far: a stored record visible there, or no
    /// stored verdict.
    pub(crate) live: &'k dyn Fn(usize, u32) -> bool,
}

/// An eligible light's partition on one layer, with what a layer key folds
/// of the light.
struct KeyedLight {
    source_index: usize,
    spec_index: u16,
    promoted: bool,
    input: [u8; 32],
    color: [f32; 3],
    intensity: f32,
    reach: f32,
}

/// One bake layer's memo key and the orders its entry names things in.
pub(super) struct ShadowmaskLayerKey {
    /// Everything the key folds but its lights.
    base: blake3::Hasher,
    /// The layer's faces, ascending: the order its mask blocks pack them.
    faces: Vec<usize>,
    /// The layer's blocks, by block id, in (y, x) order.
    blocks: Vec<usize>,
    /// Every cut face with a sub-face on the layer, by cut index, in
    /// content order: a stored cut-face drop names its cut by position here.
    cuts: Vec<usize>,
}

/// Every bake layer's memo key, and what re-keys them with the verdicts
/// this build settles before the fill writes them.
pub(super) struct ShadowmaskLayerKeys {
    pub(super) layers: Vec<ShadowmaskLayerKey>,
    /// Each layer's key as the probe reads it, over the lights live before
    /// any partition loads.
    pub(super) probe: Vec<CacheKey>,
    /// Each layer's eligible lights with a partition there, inert or live,
    /// in eligible order.
    eligible_on: Vec<Vec<KeyedLight>>,
    groups: CutGroups,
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

/// Key every bake layer. A layer's key folds its own live eligible lights
/// with their photometric fields, and the spec index, partition and
/// photometric fields of every live eligible light across its cut group:
/// owners name lights by file-order spec index, and a miss anywhere in the
/// group re-bakes the group whole, so every member's key moves with it. A
/// light inert across a layer's whole cut group, with no live light's index
/// shifting, leaves the key alone.
#[allow(clippy::too_many_arguments)]
pub(super) fn shadowmask_layer_keys(
    eligible: &[EligibleLight<'_>],
    inputs: &LayerKeyInputs<'_>,
    shared: &SharedAtlas<'_>,
    cut_parents: &[CutParent],
    cut_owners: &[FaceChannels],
    groups: CutGroups,
    layer_count: u32,
    codec: BlockCodec,
) -> ShadowmaskLayerKeys {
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
    for (c, cut) in cut_parents.iter().enumerate() {
        for layer in cut_layers(cut, shared) {
            layer_cuts[layer as usize].push(c);
        }
    }
    // Each layer's eligible partitions, in eligible order.
    let eligible_on: Vec<Vec<KeyedLight>> = (0..layer_count)
        .map(|layer| {
            eligible
                .iter()
                .filter_map(|light| {
                    Some(KeyedLight {
                        source_index: light.source_index,
                        spec_index: light.spec_index,
                        promoted: light.promoted,
                        input: (inputs.partition)(light.source_index, layer)?,
                        color: light.light.color,
                        intensity: light.light.intensity,
                        reach: light.light.falloff_range,
                    })
                })
                .collect()
        })
        .collect();

    let layers = (0..layer_count)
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
            let mut cuts = std::mem::take(&mut layer_cuts[layer as usize]);
            cuts.sort_unstable_by_key(|&c| context.chart_id(cut_parents[c].faces.start as u32));
            hasher.update(&(cuts.len() as u32).to_le_bytes());
            for &c in &cuts {
                context.fold_cut(&mut hasher, &cut_parents[c]);
                let owners = cut_owners[c].to_bytes();
                hasher.update(&(owners.len() as u32).to_le_bytes());
                hasher.update(&owners);
            }
            ShadowmaskLayerKey {
                base: hasher,
                faces,
                blocks,
                cuts,
            }
        })
        .collect();
    let mut keys = ShadowmaskLayerKeys {
        layers,
        probe: Vec::new(),
        eligible_on,
        groups,
    };
    keys.probe = keys.keys_with(inputs.live);
    keys
}

impl KeyedLight {
    /// Colour, intensity and the exact reach the remap applies.
    fn fold_photometric(&self, hasher: &mut blake3::Hasher) {
        for c in self.color {
            hasher.update(&c.to_bits().to_le_bytes());
        }
        hasher.update(&self.intensity.to_bits().to_le_bytes());
        hasher.update(&self.reach.to_bits().to_le_bytes());
    }
}

impl ShadowmaskLayerKeys {
    /// Every layer's key over the lights `live` holds live now.
    pub(super) fn keys_with(&self, live: &dyn Fn(usize, u32) -> bool) -> Vec<CacheKey> {
        // One digest per cut group over each member layer's live eligible
        // lights, by spec index, partition and photometrics: what a cut
        // face's counts and the owners' file-order indices read across the
        // group. A cut's exact counts sum past the remap's colour- and
        // intensity-dependent floor on every member, and the group re-bakes
        // whole but files per member: a member key blind to another
        // member's photometrics would let an edit then its revert serve the
        // group from two builds.
        let group_digests: Vec<[u8; 32]> = self
            .groups
            .groups()
            .iter()
            .map(|members| {
                let mut hasher = blake3::Hasher::new();
                hasher.update(&(members.len() as u32).to_le_bytes());
                for &layer in members {
                    let lights: Vec<&KeyedLight> = self.eligible_on[layer as usize]
                        .iter()
                        .filter(|light| live(light.source_index, layer))
                        .collect();
                    hasher.update(&(lights.len() as u32).to_le_bytes());
                    for light in lights {
                        hasher.update(&light.spec_index.to_le_bytes());
                        hasher.update(&light.input);
                        light.fold_photometric(&mut hasher);
                    }
                }
                *hasher.finalize().as_bytes()
            })
            .collect();
        self.layers
            .iter()
            .enumerate()
            .map(|(layer, key)| {
                let layer = layer as u32;
                let mut hasher = key.base.clone();
                let own: Vec<&KeyedLight> = self.eligible_on[layer as usize]
                    .iter()
                    .filter(|light| live(light.source_index, layer))
                    .collect();
                hasher.update(&(own.len() as u32).to_le_bytes());
                for light in own {
                    hasher.update(&light.spec_index.to_le_bytes());
                    hasher.update(&[u8::from(light.promoted)]);
                    hasher.update(&light.input);
                    light.fold_photometric(&mut hasher);
                }
                hasher.update(&group_digests[self.groups.group(layer)]);
                CacheKey::new(
                    SHADOWMASK_LAYER_STAGE,
                    SHADOWMASK_LAYER_VERSION,
                    hasher.finalize().as_bytes(),
                )
            })
            .collect()
    }

    /// The cut groups the keys fold, which the fill serves whole or not at
    /// all.
    pub(super) fn groups(&self) -> &CutGroups {
        &self.groups
    }

    /// Every eligible partition on `layer`, inert or live, which a hit
    /// stands in for. A served layer's whole cut group is served, so the
    /// group's layers mark every partition its cut faces read.
    pub(super) fn mark_partitions_used(&self, cache: &StageCache, layer: u32) {
        for light in &self.eligible_on[layer as usize] {
            cache.mark_used(&partition_cache_key(&light.input));
        }
    }
}

impl ShadowmaskLayerKey {
    /// The layer's outcome under `key`, or `None` when the entry is absent
    /// or does not fit this layer.
    pub(super) fn read(
        &self,
        key: &CacheKey,
        cache: &StageCache,
        cut_parents: &[CutParent],
    ) -> Option<ShadowmaskLayerHit> {
        let bytes = cache.get(key)?;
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

    /// Write the layer's outcome under `key`.
    pub(super) fn write(
        &self,
        key: &CacheKey,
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
        cache.put(key, &out);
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
