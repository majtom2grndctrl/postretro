// The lightmap block memo: one cell block's encoded planes, keyed on its folded, undilated rect and the encode.
// See: context/lib/build_pipeline.md §Build Cache (Lightmap — encoded layers)

use std::time::{Duration, Instant};

use postretro_level_format::coded_plane::CodecIdentity;

use crate::cache::{CacheKey, StageCache};
use crate::governor::Governor;
use crate::lightmap_bake::{BlockSectionBuilder, CompositedAtlas, LightmapConfig};
use crate::lightmap_layer;

/// Stage id of one cell block's encode memo.
pub(crate) const BLOCK_MEMO_STAGE: &str = "lightmap_block";

/// Bump when the entry's layout changes, or a block's dilate or encode can
/// change without its key changing. The key also folds
/// [`lightmap_layer::LIGHTMAP_SECTION_VERSION`] (the id-22 block planes)
/// and [`crate::bc6h::BC6H_CODEC_VERSION`]. No tracer epoch or partition
/// version: the rect is the fold's output, so they reach a block only
/// through its texels.
///
/// v1: the block's stored irradiance and direction planes.
pub(crate) const BLOCK_MEMO_VERSION: u32 = 1;

/// A block entry's key input: blake3 over the encode prefix and the rect.
pub(crate) type BlockKeyInput = [u8; 32];

/// The entry a block's key input names.
pub(crate) fn block_cache_key(input: &BlockKeyInput) -> CacheKey {
    CacheKey::new(BLOCK_MEMO_STAGE, BLOCK_MEMO_VERSION, input)
}

/// What fixes a block's encoded bytes besides its rect: the irradiance
/// format, the direction texel scale and the plane codec's identity.
pub(crate) fn block_key_prefix(
    uncompressed_irradiance: bool,
    direction_texel_scale: u32,
    codec: CodecIdentity,
) -> blake3::Hasher {
    let mut prefix = blake3::Hasher::new();
    prefix.update(b"postretro lightmap block v1\0");
    for word in [
        lightmap_layer::LIGHTMAP_SECTION_VERSION,
        crate::bc6h::BC6H_CODEC_VERSION,
        direction_texel_scale,
    ] {
        prefix.update(&word.to_le_bytes());
    }
    prefix.update(&[u8::from(uncompressed_irradiance)]);
    codec.fold_into(&mut prefix);
    prefix
}

/// The key input of a folded, undilated block rect: its extent, then every
/// texel's irradiance, direction, coverage and transposed flag, each float
/// by its little-endian bits. Every value the block's dilate and encode
/// read, so a change to any one of them misses. Serial on purpose: it runs
/// under one governor permit, and a parallel hash would take cores `-j`
/// does not grant (as `crate::digest`).
pub(crate) fn block_key_input(prefix: &blake3::Hasher, rect: &CompositedAtlas) -> BlockKeyInput {
    debug_assert_eq!(rect.layer_count, 1);
    let mut hasher = prefix.clone();
    hasher.update(&rect.atlas_width.to_le_bytes());
    hasher.update(&rect.atlas_height.to_le_bytes());
    feed_floats(&mut hasher, &rect.irradiance);
    feed_floats(&mut hasher, bytemuck::cast_slice(&rect.direction));
    hasher.update(bytemuck::cast_slice(&rect.coverage));
    hasher.update(bytemuck::cast_slice(&rect.transposed));
    *hasher.finalize().as_bytes()
}

/// Floats by their little-endian bits: on a little-endian target their
/// memory as it lies, with no conversion pass.
#[cfg(target_endian = "little")]
fn feed_floats(hasher: &mut blake3::Hasher, floats: &[f32]) {
    hasher.update(bytemuck::cast_slice(floats));
}

#[cfg(target_endian = "big")]
fn feed_floats(hasher: &mut blake3::Hasher, floats: &[f32]) {
    let mut bytes = [0u8; 16 * 1024];
    for chunk in floats.chunks(bytes.len() / 4) {
        let out = &mut bytes[..4 * chunk.len()];
        for (word, value) in out.chunks_exact_mut(4).zip(chunk) {
            word.copy_from_slice(&value.to_bits().to_le_bytes());
        }
        hasher.update(out);
    }
}

/// Count every listed block entry as used without reading it: a layer or
/// section hit stands in for the blocks it was encoded from, so the next
/// prune keeps them for the next edit's close.
pub(super) fn mark_listed(cache: &StageCache, inputs: &[BlockKeyInput]) {
    for input in inputs {
        cache.mark_used(&block_cache_key(input));
    }
}

/// A test observer of each block the memo closes: (block id, hit).
#[cfg(test)]
#[derive(Clone, Default)]
pub(crate) struct BlockProbe {
    outcomes: std::sync::Arc<std::sync::Mutex<Vec<(usize, bool)>>>,
}

#[cfg(test)]
impl BlockProbe {
    fn record(&self, id: usize, hit: bool) {
        self.outcomes
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .push((id, hit));
    }

    /// Every outcome recorded, in close order.
    pub(crate) fn outcomes(&self) -> Vec<(usize, bool)> {
        self.outcomes
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }
}

/// A test hold after a block entry is filed: (block id).
#[cfg(test)]
pub(crate) type BlockHook = std::sync::Arc<dyn Fn(usize) + Send + Sync>;

/// One stage's block memo: the key prefix, and each block's key input as
/// the stage closed it or a layer hit listed it.
pub(super) struct BlockMemo<'c> {
    cache: &'c StageCache,
    prefix: blake3::Hasher,
    /// Per block id.
    inputs: Vec<Option<BlockKeyInput>>,
    probed: usize,
    hits: usize,
    /// Time spent keying blocks, summed.
    keyed: Duration,
    #[cfg(test)]
    probe: Option<BlockProbe>,
    #[cfg(test)]
    after_write: Option<BlockHook>,
}

impl<'c> BlockMemo<'c> {
    pub(super) fn new(
        cache: &'c StageCache,
        config: &LightmapConfig,
        direction_texel_scale: u32,
        block_count: usize,
    ) -> Self {
        Self {
            cache,
            prefix: block_key_prefix(
                config.uncompressed_irradiance,
                direction_texel_scale,
                CodecIdentity::current(config.section_codec),
            ),
            inputs: vec![None; block_count],
            probed: 0,
            hits: 0,
            keyed: Duration::ZERO,
            #[cfg(test)]
            probe: None,
            #[cfg(test)]
            after_write: None,
        }
    }

    #[cfg(test)]
    pub(super) fn with_test_holds(
        mut self,
        probe: Option<BlockProbe>,
        after_write: Option<BlockHook>,
    ) -> Self {
        self.probe = probe;
        self.after_write = after_write;
        self
    }

    /// Close every block of a folded layer plane through the memo, in
    /// block-id order, then end the layer.
    pub(super) fn close_layer(
        &mut self,
        builder: &mut BlockSectionBuilder<'_>,
        layer: u32,
        plane: &CompositedAtlas,
        governor: &Governor,
    ) {
        for id in builder.layer_blocks(layer) {
            self.close_block(builder, id, plane, governor);
        }
        builder.end_layer();
    }

    /// Close block `id` of a folded layer plane: the close's unit. Its rect
    /// is cut and keyed; a hit places the stored planes (still dilating for
    /// a chart dump's capture, which precedes the short-circuit), a miss
    /// dilates and encodes and files the entry. Called holding no permit:
    /// cutting and keying are one CPU phase under a `governor` permit, as is
    /// each phase of the encode; the entry's get and put hold none and
    /// checkpoint first, so a pause parks them. Returns whether it hit.
    pub(super) fn close_block(
        &mut self,
        builder: &mut BlockSectionBuilder<'_>,
        id: usize,
        plane: &CompositedAtlas,
        governor: &Governor,
    ) -> bool {
        let (rect, input) = {
            let _permit = governor.enter();
            let rect = builder.cut_block(id, Some(plane));
            let started = Instant::now();
            let input = block_key_input(&self.prefix, &rect);
            self.keyed += started.elapsed();
            (rect, input)
        };
        let key = block_cache_key(&input);
        self.probed += 1;
        self.inputs[id] = Some(input);
        governor.checkpoint();
        let hit = match self.cache.get(&key).and_then(decode_entry) {
            Some((irradiance, direction)) => {
                builder.serve_block_with(id, rect, irradiance, direction, governor);
                self.hits += 1;
                true
            }
            None => {
                builder.encode_block_with(id, rect, governor);
                governor.checkpoint();
                write_entry(self.cache, &key, builder, id);
                #[cfg(test)]
                if let Some(hook) = &self.after_write {
                    hook(id);
                }
                false
            }
        };
        #[cfg(test)]
        if let Some(probe) = &self.probe {
            probe.record(id, hit);
        }
        hit
    }

    /// A layer hit's blocks, by id, with the key inputs its entry lists:
    /// counted as used, and recorded for the section entry.
    pub(super) fn serve_listed(&mut self, ids: &[usize], inputs: &[BlockKeyInput]) {
        mark_listed(self.cache, inputs);
        for (&id, input) in ids.iter().zip(inputs) {
            self.inputs[id] = Some(*input);
        }
    }

    /// The key inputs of `ids`, in that order, once every one is known.
    pub(super) fn inputs_of(&self, ids: &[usize]) -> Option<Vec<BlockKeyInput>> {
        ids.iter().map(|&id| self.inputs[id]).collect()
    }

    /// Every block's key input known this build, in block-id order: what
    /// the section entry lists.
    pub(super) fn known_inputs(&self) -> Vec<BlockKeyInput> {
        self.inputs.iter().flatten().copied().collect()
    }

    /// One line per stage: blocks probed and hit, and the keying time.
    pub(super) fn log(&self) {
        if self.probed == 0 {
            return;
        }
        log::info!(
            "[cache] lightmap block memo: {} of {} block(s) hit, keyed in {:.1} ms",
            self.hits,
            self.probed,
            self.keyed.as_secs_f64() * 1000.0
        );
    }
}

/// The stored planes an entry holds: two length-prefixed planes, nothing
/// after.
fn decode_entry(mut payload: Vec<u8>) -> Option<(Vec<u8>, Vec<u8>)> {
    let word = |at: usize| -> Option<usize> {
        usize::try_from(u64::from_le_bytes(
            payload.get(at..at + 8)?.try_into().ok()?,
        ))
        .ok()
    };
    let (irradiance_len, direction_len) = (word(0)?, word(8)?);
    let body = 16usize.checked_add(irradiance_len)?;
    if body.checked_add(direction_len)? != payload.len() {
        log::warn!("[Compiler] corrupt lightmap block entry, re-encoding the block");
        return None;
    }
    let direction = payload.split_off(body);
    payload.drain(..16);
    Some((payload, direction))
}

/// File block `id`'s stored planes, streamed from the builder: the close
/// holds no second copy.
fn write_entry(cache: &StageCache, key: &CacheKey, builder: &BlockSectionBuilder<'_>, id: usize) {
    let block = builder.block(id).expect("the block was just encoded");
    let (irradiance, direction) = (&block.irradiance, &block.direction);
    let payload_len = 16 + irradiance.len() as u64 + direction.len() as u64;
    cache.put_streamed(key, payload_len, |out| {
        out.write_all(&(irradiance.len() as u64).to_le_bytes())?;
        out.write_all(&(direction.len() as u64).to_le_bytes())?;
        out.write_all(irradiance)?;
        out.write_all(direction)
    });
}
