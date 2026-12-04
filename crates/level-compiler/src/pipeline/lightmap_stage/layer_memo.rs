// The per-layer lightmap encode memo: one bake layer's encoded blocks, their block-memo
// keys and texel-step scans, keyed on that layer's placements, size, live lights'
// partitions and photometric fields, and the encode parameters.
// See: context/lib/build_pipeline.md §Build Cache (Lightmap — encoded layers)

use glam::Vec3;
use postretro_level_format::coded_plane::CodecIdentity;

use super::block_memo::{BlockKeyInput, BlockMemo};
use super::inert_verdicts::InertVerdicts;
use super::light_entries::StageKeys;
use super::texel_steps::LayerSteps;
use crate::cache::{CacheKey, StageCache};
use crate::light_namespaces::StaticBakedEntry;
use crate::lightmap_bake::{BlockSectionBuilder, CutParent, LightmapConfig};
use crate::lightmap_layer::{self, SharedAtlas};
use crate::texel_step_detector::ChartSteps;

/// Stage id of one bake layer's encode memo.
pub(crate) const LAYER_ENCODE_STAGE: &str = "lightmap_layer_encode";

/// Bump when the entry's layout changes, or the fold, dilate, encode or
/// texel-step scan of one layer can change without its key changing. The
/// key also folds [`lightmap_layer::LIGHTMAP_SECTION_VERSION`] and
/// [`lightmap_layer::LAYER_FORMAT_VERSION`], which cover the same pipeline,
/// and [`crate::bc6h::BC6H_CODEC_VERSION`] for the irradiance encode.
///
/// v1: blocks' stored planes and the layer's chart-step scans.
/// v2: the key folds live lights only, each with its exact reach.
/// v3: the entry lists each block's block-memo key input, so a hit keeps
/// the block entries.
pub(crate) const LAYER_ENCODE_VERSION: u32 = 3;

/// One bake layer's memo key and the orders its entry names things in.
pub(super) struct LayerEncodeKey {
    /// The key the probe reads, over the lights live before any partition
    /// loads.
    key: CacheKey,
    /// Everything the key folds but its lights.
    base: blake3::Hasher,
    /// The layer's charts by stable id and placement, and the layer size,
    /// alone: what the debug log compares across builds to tell a placement
    /// shift from any other miss.
    placements: u64,
    /// The layer's charts, by face index, in stable-id order: a stored step
    /// names its chart by position here.
    charts: Vec<usize>,
    /// The layer's blocks, by block id, in (y, x) order: the entry's block
    /// order.
    blocks: Vec<usize>,
    /// Layer-light positions with a partition on the layer, in fold order:
    /// a hit stands in for every one, inert or live.
    partitioned: Vec<usize>,
    /// The probe's live lights, in fold order: a stored step names its
    /// light by position here.
    lights: Vec<usize>,
}

/// What a hit holds: the layer's blocks' stored planes, by block id, its
/// steps by current light position and face index, and the block-memo key
/// inputs its blocks were encoded under, in the entry's block order.
struct LayerEncodeHit {
    blocks: Vec<(usize, Vec<u8>, Vec<u8>)>,
    steps: LayerSteps,
    block_inputs: Vec<BlockKeyInput>,
}

/// Every bake layer's memo key, and what re-keys a layer with the verdicts
/// this build settles before the layer closes.
pub(super) struct LayerMemo<'a> {
    layers: Vec<LayerEncodeKey>,
    keys: &'a StageKeys,
    layer_lights: &'a [&'a StaticBakedEntry<'a>],
    verdicts: &'a InertVerdicts,
}

/// Key every bake layer. The key never reads the whole-atlas layout: a
/// layer whose own charts, placements and size are unchanged keys the same
/// whatever moved on another layer. It folds only the lights live on the
/// layer, so a light inert there can be re-tinted, deleted or reordered and
/// the layer still hits.
#[allow(clippy::too_many_arguments)]
pub(super) fn layer_encode_keys<'a>(
    keys: &'a StageKeys,
    shared: &SharedAtlas<'_>,
    cut_parents: &[CutParent],
    layer_lights: &'a [&'a StaticBakedEntry<'a>],
    config: &LightmapConfig,
    step_threshold: f32,
    layer_count: u32,
    verdicts: &'a InertVerdicts,
) -> LayerMemo<'a> {
    let context = &keys.context;
    let mut prefix = blake3::Hasher::new();
    prefix.update(b"postretro lightmap layer encode v1\0");
    for version in [
        LAYER_ENCODE_VERSION,
        lightmap_layer::LAYER_FORMAT_VERSION,
        lightmap_layer::LIGHTMAP_SECTION_VERSION,
        crate::ray_traversal::TRACER_EPOCH,
        crate::bc6h::BC6H_CODEC_VERSION,
        shared.atlas_width,
        shared.atlas_height,
        shared.layout.direction_texel_scale,
    ] {
        prefix.update(&version.to_le_bytes());
    }
    prefix.update(&config.lightmap_density.to_le_bytes());
    prefix.update(&[u8::from(config.uncompressed_irradiance)]);
    prefix.update(&step_threshold.to_bits().to_le_bytes());
    CodecIdentity::current(config.section_codec).fold_into(&mut prefix);

    let mut layer_charts: Vec<Vec<usize>> = vec![Vec::new(); layer_count as usize];
    for (face, placement) in shared.placements.iter().enumerate() {
        layer_charts[placement.layer as usize].push(face);
    }
    let mut layer_blocks: Vec<Vec<usize>> = vec![Vec::new(); layer_count as usize];
    for (id, block) in shared.layout.blocks.iter().enumerate() {
        layer_blocks[block.layer as usize].push(id);
    }
    // Which cut, if any, holds each chart.
    let mut cut_of = vec![None; shared.charts.len()];
    for (c, cut) in cut_parents.iter().enumerate() {
        for face in cut.faces.clone() {
            cut_of[face] = Some(c);
        }
    }

    let mut memo = LayerMemo {
        layers: Vec::with_capacity(layer_count as usize),
        keys,
        layer_lights,
        verdicts,
    };
    for (layer, (mut charts, mut blocks)) in layer_charts.into_iter().zip(layer_blocks).enumerate()
    {
        let mut hasher = prefix.clone();
        let mut placed = blake3::Hasher::new();
        placed.update(&shared.atlas_width.to_le_bytes());
        placed.update(&shared.atlas_height.to_le_bytes());
        charts.sort_by_key(|&face| context.chart_id(face as u32));
        hasher.update(&(charts.len() as u32).to_le_bytes());
        for &face in &charts {
            context.fold_placed_chart(&mut hasher, face, &shared.placements[face]);
            context.fold_placed_chart(&mut placed, face, &shared.placements[face]);
        }
        // The step scan reads each cut's own segments and its sub-faces'
        // windows, on whatever layer they sit.
        let mut cuts: Vec<usize> = charts.iter().filter_map(|&face| cut_of[face]).collect();
        cuts.sort_unstable_by_key(|&c| context.chart_id(cut_parents[c].faces.start as u32));
        cuts.dedup();
        hasher.update(&(cuts.len() as u32).to_le_bytes());
        for &c in &cuts {
            context.fold_cut(&mut hasher, &cut_parents[c]);
        }
        blocks.sort_by_key(|&id| {
            let block = &shared.layout.blocks[id];
            (block.y, block.x)
        });
        hasher.update(&(blocks.len() as u32).to_le_bytes());
        for &id in &blocks {
            let block = &shared.layout.blocks[id];
            for word in [block.x, block.y, block.width, block.height] {
                hasher.update(&word.to_le_bytes());
            }
        }
        let partitioned: Vec<usize> = (0..layer_lights.len())
            .filter(|&light| keys.lights[light].partitions[layer].is_some())
            .collect();
        let (key, lights) = memo.fold_live(&hasher, layer as u32, &partitioned);
        memo.layers.push(LayerEncodeKey {
            key,
            base: hasher,
            placements: u64::from_le_bytes(
                placed.finalize().as_bytes()[..8]
                    .try_into()
                    .expect("8 bytes"),
            ),
            charts,
            blocks,
            partitioned,
            lights,
        });
    }
    memo
}

/// A live light's fields the fold reads beyond its partition: colour,
/// intensity and the exact reach its remap applies.
fn fold_photometric(hasher: &mut blake3::Hasher, light: &crate::map_data::MapLight) {
    for c in light.color {
        hasher.update(&c.to_bits().to_le_bytes());
    }
    hasher.update(&light.intensity.to_bits().to_le_bytes());
    hasher.update(&light.falloff_range.to_bits().to_le_bytes());
}

impl LayerMemo<'_> {
    /// Finish `layer`'s key from `base` over the lights the verdicts hold
    /// live now, in fold order; returns the key and those lights.
    fn fold_live(
        &self,
        base: &blake3::Hasher,
        layer: u32,
        partitioned: &[usize],
    ) -> (CacheKey, Vec<usize>) {
        let lights: Vec<usize> = partitioned
            .iter()
            .copied()
            .filter(|&light| self.verdicts.is_live(light, layer))
            .collect();
        let mut hasher = base.clone();
        hasher.update(&(lights.len() as u32).to_le_bytes());
        for &light in &lights {
            let partition = self.keys.lights[light].partitions[layer as usize]
                .as_ref()
                .expect("a contributing light has a partition");
            hasher.update(&partition.input);
            fold_photometric(&mut hasher, self.layer_lights[light].light);
        }
        let key = CacheKey::new(
            LAYER_ENCODE_STAGE,
            LAYER_ENCODE_VERSION,
            hasher.finalize().as_bytes(),
        );
        (key, lights)
    }

    /// A section memo hit stands in for every layer memo and every
    /// partition they summarize, inert lights' included: the next prune
    /// keeps them for the next edit's recompose.
    pub(super) fn mark_used(&self, cache: &StageCache) {
        for (layer, memo) in self.layers.iter().enumerate() {
            cache.mark_used(&memo.key);
            memo.mark_partitions_used(cache, self.keys, layer as u32);
        }
    }

    /// Probe every layer's memo. Each hit places its blocks in `builder` and
    /// its steps in `layer_steps`, and stands in for its partitions and its
    /// blocks' entries; the returned flags name the layers served.
    pub(super) fn serve_layers(
        &self,
        cache: &StageCache,
        builder: &mut BlockSectionBuilder<'_>,
        layer_steps: &mut [LayerSteps],
        block_memo: &mut BlockMemo<'_>,
    ) -> Vec<bool> {
        let mut served = vec![false; self.layers.len()];
        for (layer, memo) in self.layers.iter().enumerate() {
            let hit = memo.read(cache);
            log::debug!(
                "[cache] lightmap layer {layer}: placements {:016x}, encode memo {}",
                memo.placements,
                if hit.is_some() { "hit" } else { "miss" }
            );
            let Some(hit) = hit else {
                continue;
            };
            for (id, irradiance, direction) in hit.blocks {
                builder.insert_block(id, irradiance, direction);
            }
            layer_steps[layer] = hit.steps;
            memo.mark_partitions_used(cache, self.keys, layer as u32);
            block_memo.serve_listed(&memo.blocks, &hit.block_inputs);
            served[layer] = true;
        }
        log::info!(
            "[cache] lightmap layer encode: {} of {} layer(s) hit",
            served.iter().filter(|served| **served).count(),
            served.len()
        );
        served
    }

    /// File the layer `builder` just closed, with its steps and its blocks'
    /// key inputs, under the key re-built from the verdicts this build
    /// settled: every partition of the layer has loaded or baked by its
    /// close.
    pub(super) fn write(
        &self,
        layer: u32,
        cache: &StageCache,
        builder: &BlockSectionBuilder<'_>,
        steps: &LayerSteps,
        block_memo: &BlockMemo<'_>,
    ) {
        let memo = &self.layers[layer as usize];
        let Some(block_inputs) = block_memo.inputs_of(&memo.blocks) else {
            return;
        };
        let (key, lights) = self.fold_live(&memo.base, layer, &memo.partitioned);
        memo.write(&key, &lights, cache, builder, steps, &block_inputs);
    }
}

/// One stored step: light and chart positions, pairs, worst difference,
/// first texel, position.
const STEP_WORDS: usize = 9;

impl LayerEncodeKey {
    /// Every contributing partition's entry, which a hit stands in for: the
    /// next build's prune keeps them for the next edit's recompose.
    fn mark_partitions_used(&self, cache: &StageCache, keys: &StageKeys, layer: u32) {
        for &light in &self.partitioned {
            if let Some(partition) = &keys.lights[light].partitions[layer as usize] {
                cache.mark_used(&partition.cache_key());
            }
        }
    }

    /// The layer's blocks and steps, or `None` when the entry is absent or
    /// does not fit this layer.
    fn read(&self, cache: &StageCache) -> Option<LayerEncodeHit> {
        let bytes = cache.get(&self.key)?;
        let hit = self.decode(&bytes);
        if hit.is_none() {
            log::warn!("[Compiler] corrupt lightmap layer encode entry, re-encoding the layer");
        }
        hit
    }

    fn decode(&self, bytes: &[u8]) -> Option<LayerEncodeHit> {
        let mut reader = Reader { bytes };
        let step_count = reader.u32()? as usize;
        let mut steps = Vec::with_capacity(step_count.min(bytes.len() / (STEP_WORDS * 4)));
        for _ in 0..step_count {
            let light = *self.lights.get(reader.u32()? as usize)?;
            let chart = *self.charts.get(reader.u32()? as usize)?;
            let pairs = reader.u32()? as usize;
            let worst_difference = f32::from_bits(reader.u32()?);
            let first = [reader.u32()?, reader.u32()?];
            let position = Vec3::new(
                f32::from_bits(reader.u32()?),
                f32::from_bits(reader.u32()?),
                f32::from_bits(reader.u32()?),
            );
            steps.push((
                light,
                ChartSteps {
                    chart,
                    pairs,
                    worst_difference,
                    first,
                    position,
                },
            ));
        }
        steps.sort_by_key(|(light, chart)| (*light, chart.chart));
        if reader.u32()? as usize != self.blocks.len() {
            return None;
        }
        let mut blocks = Vec::with_capacity(self.blocks.len());
        for &id in &self.blocks {
            let irradiance = reader.plane()?;
            let direction = reader.plane()?;
            blocks.push((id, irradiance, direction));
        }
        let mut block_inputs = Vec::with_capacity(self.blocks.len());
        for _ in &self.blocks {
            block_inputs.push(reader.take(32)?.try_into().ok()?);
        }
        reader.bytes.is_empty().then_some(LayerEncodeHit {
            blocks,
            steps,
            block_inputs,
        })
    }

    /// Write the layer `builder` just encoded, with its steps and its
    /// blocks' key inputs (in block order), under `key`; a step names its
    /// light by position in `lights`, the key's live lights. The entry
    /// streams to the cache from the builder's stored planes, so the close
    /// holds no second copy of the layer's encoded bytes.
    fn write(
        &self,
        key: &CacheKey,
        lights: &[usize],
        cache: &StageCache,
        builder: &BlockSectionBuilder<'_>,
        steps: &LayerSteps,
        block_inputs: &[BlockKeyInput],
    ) {
        let light_slot = |light: usize| lights.binary_search(&light).ok();
        let chart_slot = |face: usize| self.charts.iter().position(|&chart| chart == face);
        // A step is only ever found on a live light's chart of this layer;
        // anything else would not replay, so keep no entry.
        if !steps
            .iter()
            .all(|(light, step)| light_slot(*light).is_some() && chart_slot(step.chart).is_some())
        {
            return;
        }
        if !self.blocks.iter().all(|&id| builder.block(id).is_some()) {
            return;
        }
        // Checked above; read in place so the write allocates nothing.
        let planes = || {
            self.blocks.iter().flat_map(|&id| {
                let block = builder.block(id).expect("every block is encoded");
                [&block.irradiance, &block.direction]
            })
        };
        let payload_len = 4
            + steps.len() as u64 * 9 * 4
            + 4
            + planes().map(|plane| 8 + plane.len() as u64).sum::<u64>()
            + 32 * block_inputs.len() as u64;
        cache.put_streamed(key, payload_len, |out| {
            out.write_all(&(steps.len() as u32).to_le_bytes())?;
            for (light, step) in steps {
                let light = light_slot(*light).expect("every step's light has a slot");
                let chart = chart_slot(step.chart).expect("every step's chart has a slot");
                for word in [
                    light as u32,
                    chart as u32,
                    u32::try_from(step.pairs).unwrap_or(u32::MAX),
                    step.worst_difference.to_bits(),
                    step.first[0],
                    step.first[1],
                    step.position.x.to_bits(),
                    step.position.y.to_bits(),
                    step.position.z.to_bits(),
                ] {
                    out.write_all(&word.to_le_bytes())?;
                }
            }
            out.write_all(&(self.blocks.len() as u32).to_le_bytes())?;
            for plane in planes() {
                out.write_all(&(plane.len() as u64).to_le_bytes())?;
                out.write_all(plane)?;
            }
            for input in block_inputs {
                out.write_all(input)?;
            }
            Ok(())
        });
    }
}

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

    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }

    fn plane(&mut self) -> Option<Vec<u8>> {
        let len = usize::try_from(u64::from_le_bytes(self.take(8)?.try_into().ok()?)).ok()?;
        Some(self.take(len)?.to_vec())
    }
}
