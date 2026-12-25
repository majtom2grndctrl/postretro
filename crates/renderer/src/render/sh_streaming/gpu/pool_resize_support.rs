//! A streamed level whose pools a test shrinks and regrows, driven a frame at
//! a time as play drives it: one drain, one compose, then a reading of
//! everything the GPU's own words and row pairs lead to. Every stored tile
//! carries a value of its own, so a word naming the wrong slot, or a slot
//! half filled, reads as another value.
//! See: context/lib/rendering_pipeline.md §4 (Bounded SH pool; Seam windows)

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use super::limit_tests::{finish_retirement, replace_pools};
use super::pool_readback_test_support::read_pool;
use super::shared_storage_tests::{gpu_compose_words, gpu_sampled_words, read_words};
use super::*;
use crate::render::sh_streaming::drain_limits::{DrainCeilings, DrainLimits};
use crate::render::sh_streaming::growth::ledger::GenerationEvent;
use crate::render::sh_streaming::{
    DIRECT_BASE_ID, INDIRECT_BASE_ID, ISOLATED_ATLAS_BLOCK, PROBE_INDIRECTION_SLOT_SHIFT,
    PoolRange, SPARSE_ROWS_BLOCK, ShPoolResizeEnd, ShPoolStep, ShPoolStepKind, ShPoolStepStage,
};
use crate::render::uploads::stream_landing::LandingPolicy;
use postretro_level_format::cluster_sh_payloads::CLUSTER_SH_LOGICAL_TILE_DIMENSION;
use postretro_level_format::delta_sh_volumes::DELTA_TILE_TEXEL_F16_COUNT;
use postretro_level_format::sh_pool_size::{PHYSICAL_TILE_DIMENSION, ShPoolBound};
use postretro_level_loader::{PreparedShCluster, ShDrainOutcome};

/// Slots of one L0 brick, and of one layer of [`brick_layers`].
pub(super) const BRICK: u32 = 64;
/// Batches, sizes and generations come back this many drains after their
/// request.
const COUNT: u32 = 2;
/// Far more drains than any size change here takes.
const LIMIT: usize = 600;

/// `layers` layers of one L0 brick each.
pub(super) fn brick_layers(layers: u32) -> AtlasShape {
    AtlasShape {
        tiles_per_row: 8,
        tiles_per_layer: BRICK,
        layers,
        slots: BRICK * layers,
    }
}

/// `layers` layers of three rows of four tiles, so a run of eight slots leaves
/// its row, and often its layer.
pub(super) fn split_layers(layers: u32) -> AtlasShape {
    AtlasShape {
        tiles_per_row: 4,
        tiles_per_layer: 12,
        layers,
        slots: 12 * layers,
    }
}

/// Play's ceilings and budget, each read of the clock taking `read_ns`: a step
/// stops part way once a few are read.
pub(super) fn play_limits(read_ns: u64) -> DrainLimits {
    let budget = Duration::from_micros(600);
    DrainLimits::on_test_clock(DrainCeilings::PLAY, budget, read_ns).0
}

pub(super) struct Level {
    pub(super) f: UploadOrderSh,
    pub(super) device: GpuDevice,
    pub(super) queue: UploadQueue,
    /// What the controller holds mandatory and optional.
    pub(super) mandatory: BTreeSet<u32>,
    pub(super) optional: BTreeSet<u32>,
    /// Decoded clusters it offers each drain until one places them.
    pub(super) ready: BTreeSet<u32>,
    pub(super) mask: LightTermMask,
    joining: BTreeSet<u32>,
    leaving: BTreeSet<u32>,
    departing: BTreeSet<u32>,
    /// The last outcome's facts the next hand-off answers.
    held: bool,
    victims_wanted: bool,
    /// Every sparse row's tiles carry a value of their own too: the composed
    /// atlases then hold more than the base.
    lit_rows: bool,
}

impl Level {
    /// `map` over pools of exactly `shape`, sparse families whole, nothing
    /// resident or targeted.
    pub(super) fn new(
        device: &GpuDevice,
        raw: &wgpu::Queue,
        map: SyntheticMap,
        shape: AtlasShape,
        lit_rows: bool,
    ) -> Self {
        let mut f = UploadOrderSh::with_map(device, raw, 128, map);
        let whole = f
            .state
            .pool_map
            .as_ref()
            .unwrap()
            .families
            .iter()
            .map(|family| {
                let (entries, tiles) = family.whole;
                (family.section_id, (entries + 1, tiles + 2))
            })
            .collect();
        replace_pools(&mut f, device, raw, &device.limits(), shape, &whole);
        f.state.targets.clear();
        Self {
            f,
            device: device.clone(),
            queue: UploadQueue::new(device, raw.clone(), true),
            mandatory: BTreeSet::new(),
            optional: BTreeSet::new(),
            ready: BTreeSet::new(),
            mask: LightTermMask::ALL,
            joining: BTreeSet::new(),
            leaving: BTreeSet::new(),
            departing: BTreeSet::new(),
            held: false,
            victims_wanted: false,
            lit_rows,
        }
    }

    /// `installed` in and out again in turn, `kept` left resident and
    /// mandatory: an earlier frame's work, landed at once. Then the stream
    /// lands at the fixed count.
    pub(super) fn settle(&mut self, installed: &[u32], kept: &[u32]) {
        self.f.state.set_landing_policy(LandingPolicy::Synchronous);
        for &cluster in installed {
            self.want(cluster);
            self.step();
        }
        self.step();
        for &cluster in installed {
            if !kept.contains(&cluster) {
                self.leave(cluster);
            }
        }
        self.step();
        self.step();
        assert!(self.ready.is_empty(), "every settled cluster placed");
        assert_eq!(self.f.state.sampleable, kept.iter().copied().collect());
        finish_retirement(&mut self.f, &self.device);
        self.f
            .state
            .set_landing_policy(LandingPolicy::FixedCount(COUNT));
    }

    /// `cluster` turns mandatory, its chunk decoded unless it is resident.
    pub(super) fn want(&mut self, cluster: u32) {
        self.optional.remove(&cluster);
        self.mandatory.insert(cluster);
        self.target(cluster);
    }

    /// `cluster` turns optional, its chunk decoded unless it is resident.
    pub(super) fn hint(&mut self, cluster: u32) {
        self.mandatory.remove(&cluster);
        self.optional.insert(cluster);
        self.target(cluster);
    }

    fn target(&mut self, cluster: u32) {
        self.leaving.remove(&cluster);
        self.departing.remove(&cluster);
        if !self.f.state.targets.contains(&cluster) {
            self.joining.insert(cluster);
        }
        if !self.f.state.installed.contains_key(&cluster) {
            self.ready.insert(cluster);
        }
    }

    /// `cluster` leaves the targets; the controller evicts it.
    pub(super) fn leave(&mut self, cluster: u32) {
        self.mandatory.remove(&cluster);
        self.optional.remove(&cluster);
        self.ready.remove(&cluster);
        self.joining.remove(&cluster);
        if self.f.state.targets.contains(&cluster) {
            self.leaving.insert(cluster);
        }
        self.departing.insert(cluster);
    }

    /// One frame: the drain, the compose, and what the frame would sample.
    pub(super) fn step(&mut self) -> ShDrainOutcome {
        let outcome = self.drain();
        self.compose();
        self.check();
        outcome
    }

    /// The hand-off play's controller would make, and what it would do with
    /// the answer.
    pub(super) fn drain(&mut self) -> ShDrainOutcome {
        // Whatever left while it was wanted is read again.
        for cluster in self.mandatory.iter().chain(&self.optional) {
            if !self.f.state.installed.contains_key(cluster) {
                self.ready.insert(*cluster);
            }
        }
        let offered: Vec<u32> = if self.held {
            Vec::new()
        } else {
            // Mandatory first, as the controller orders them.
            let (first, rest): (Vec<u32>, Vec<u32>) = self
                .ready
                .iter()
                .copied()
                .partition(|cluster| self.mandatory.contains(cluster));
            first.into_iter().chain(rest).collect()
        };
        let joining = std::mem::take(&mut self.joining);
        let leaving = std::mem::take(&mut self.leaving);
        // The payload reads the state's own tables, so none changes yet.
        let ready = offered.iter().map(|&id| self.prepared(id)).collect();
        let names_victims = self.victims_wanted || offered.iter().any(|id| self.is_mandatory(*id));
        let victims = if names_victims && !self.mandatory.is_empty() {
            self.optional
                .iter()
                .copied()
                .filter(|id| self.f.state.sampleable.contains(id))
                .collect()
        } else {
            Vec::new()
        };
        let installed = &self.f.state.installed;
        self.departing.retain(|id| installed.contains_key(id));
        let batch = ShDrainBatch {
            generation: self.f.state.generation,
            content_tag: self.f.state.content_tag,
            target_add: joining.into_iter().collect(),
            target_remove: leaving.into_iter().collect(),
            evictions: self.departing.iter().copied().collect(),
            mandatory: self.mandatory.iter().copied().collect(),
            victims,
            ready,
            ..ShDrainBatch::default()
        };
        let outcome = self
            .f
            .state
            .drain(
                &self.device,
                &self.queue,
                &mut self.f.sh,
                &self.f.weights,
                batch,
            )
            .expect("the SH drain runs");
        for placed in &outcome.placed {
            self.ready.remove(placed);
        }
        // One stopped part-way finishes unasked.
        for leaving in &outcome.evicting {
            self.departing.remove(leaving);
        }
        for gone in &outcome.evicted {
            self.departing.remove(gone);
            // A capacity victim leaves the targets until the view moves.
            if self.optional.remove(gone) {
                self.leaving.insert(*gone);
            }
        }
        for refused in &outcome.pool_refused {
            self.leave(*refused);
        }
        self.held = outcome.pool_held;
        self.victims_wanted = outcome.victims_wanted;
        outcome
    }

    fn is_mandatory(&self, cluster: u32) -> bool {
        self.mandatory.contains(&cluster)
    }

    /// Compose what changed under [`Self::mask`], as play does, and finish it
    /// on the GPU.
    pub(super) fn compose(&mut self) {
        let mut encoder = self.device.create_command_encoder(&Default::default());
        for pass in self.f.record_compose(
            &self.device,
            &self.queue,
            &mut encoder,
            self.mask,
            true,
            false,
        ) {
            pass.expect("the frame composes");
        }
        self.queue.submit([encoder.finish()]);
        self.device
            .poll(wgpu::PollType::wait_indefinitely())
            .unwrap();
    }

    /// Frames until `done`, each checked.
    pub(super) fn step_until(
        &mut self,
        what: &str,
        mut done: impl FnMut(&mut Self, &ShDrainOutcome) -> bool,
    ) {
        for _ in 0..LIMIT {
            let outcome = self.step();
            if done(self, &outcome) {
                return;
            }
            self.let_old_pools_drop();
        }
        panic!(
            "{what}: never; {:?} open, asked {:?}",
            self.step_now(),
            self.f.state.asked_pool_resize()
        );
    }

    /// Wait for the upload thread to drop what it was handed, with nothing
    /// being created there: the drop's own thread, never a sleep.
    fn let_old_pools_drop(&mut self) {
        let retiring = self
            .step_now()
            .is_some_and(|step| step.stage == ShPoolStepStage::Retiring);
        if retiring && !self.f.state.growth.is_creating() {
            let _ = self.f.state.growth.lane.settle();
        }
    }

    /// Frames until the planned resize asked for ends.
    pub(super) fn step_to_end(&mut self) -> ShPoolResizeEnd {
        let mut end = None;
        self.step_until("the resize ended", |level, _| {
            end = level.f.state.take_pool_resize_end();
            end.is_some()
        });
        end.unwrap()
    }

    /// Frames until `cluster` is sampled.
    pub(super) fn step_until_sampled(&mut self, cluster: u32) {
        self.step_until("the cluster is sampled", |level, _| {
            level.f.state.sampleable.contains(&cluster)
        });
    }

    pub(super) fn step_now(&self) -> Option<ShPoolStep> {
        self.f.state.pool_step()
    }

    pub(super) fn stands_in(&self, kind: ShPoolStepKind, stage: ShPoolStepStage) -> bool {
        self.step_now()
            .is_some_and(|step| (step.kind, step.stage) == (kind, stage))
    }

    pub(super) fn shape(&self) -> AtlasShape {
        self.f.state.gpu.as_ref().unwrap().shape
    }

    pub(super) fn sparse_capacity(&self, section_id: u32) -> (u32, u32) {
        let pools = self.f.state.gpu.as_ref().unwrap();
        (
            pools.sparse_entry_capacity(section_id),
            pools.sparse_tile_f16_capacity(section_id),
        )
    }

    /// Every generation event of the lane so far.
    pub(super) fn events(&self) -> Vec<GenerationEvent> {
        let ledger = self.f.state.growth.lane.ledger();
        ledger.lock().unwrap().events.to_vec()
    }

    /// Bytes of each generation created so far.
    pub(super) fn created(&self) -> Vec<u64> {
        self.events()
            .iter()
            .filter_map(|event| match event {
                GenerationEvent::Created { bytes, .. } => Some(*bytes),
                _ => None,
            })
            .collect()
    }

    /// The families the level streams, whole.
    fn families(&self) -> Vec<(u32, (u32, u32))> {
        let map = self.f.state.pool_map.as_ref().unwrap();
        map.families
            .iter()
            .map(|family| (family.section_id, family.whole))
            .collect()
    }

    /// The bound a compiled window over `bricks` L0 bricks stores, whose pool
    /// is as many layers of [`brick_layers`]: the sizing's headroom fills the
    /// last one.
    pub(super) fn window(&self, bricks: u32) -> ShPoolBound {
        self.window_of(bricks * BRICK * 100 / 125, bricks)
    }

    /// A window of `dense_slots`, and `rows` of the level's equal sparse rows.
    pub(super) fn window_of(&self, dense_slots: u32, rows: u32) -> ShPoolBound {
        let count = self.f.map.row_count();
        ShPoolBound {
            dense_slots,
            sparse: self
                .families()
                .into_iter()
                .map(|(section_id, (entries, tiles))| {
                    (section_id, (entries / count * rows, tiles / count * rows))
                })
                .collect(),
        }
    }

    // What the GPU holds.

    /// `cluster`'s chunk, every stored tile its own value.
    fn prepared(&self, cluster: u32) -> PreparedShCluster {
        let mut ready = self.f.prepared(cluster);
        let state = &self.f.state;
        let mut nodes: Vec<_> = self
            .f
            .map
            .cluster_probes(cluster)
            .iter()
            .map(|&dense| state.dense_node[dense as usize].unwrap())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        nodes.sort_by_key(|node| state.node_layouts[node].global_base_slot);
        let tiles: Vec<u16> = nodes
            .iter()
            .flat_map(|node| {
                let layout = state.node_layouts[node];
                (0..layout.tile_count).map(move |local| tile_value(layout.global_base_slot + local))
            })
            .collect();
        for block in &ready.chunk.blocks {
            let body = &mut ready.chunk.bytes[block.body.clone()];
            if block.kind == ISOLATED_ATLAS_BLOCK {
                assert!([INDIRECT_BASE_ID, DIRECT_BASE_ID].contains(&block.section_id));
                assert_eq!(tiles.len(), block.element_count as usize);
                let (header, body) = body.split_at_mut(20);
                // One layer of one row of tiles.
                let width = u32::from_le_bytes(header[8..12].try_into().unwrap());
                assert_eq!(width, block.element_count * PHYSICAL_TILE_DIMENSION);
                for line in body.chunks_exact_mut(width as usize * 8) {
                    for (x, texel) in line.as_chunks_mut::<8>().0.iter_mut().enumerate() {
                        let value = tiles[x / PHYSICAL_TILE_DIMENSION as usize];
                        for (half, value) in texel
                            .as_chunks_mut::<2>()
                            .0
                            .iter_mut()
                            .zip([value, value, value, 0x3C00])
                        {
                            *half = value.to_le_bytes();
                        }
                    }
                }
            } else if block.kind == SPARSE_ROWS_BLOCK && self.lit_rows {
                let word = |body: &[u8], at: usize| {
                    u32::from_le_bytes(body[at..at + 4].try_into().unwrap())
                };
                let (rows, entries, halves) = (word(body, 0), word(body, 4), word(body, 8));
                if entries == 0 {
                    continue;
                }
                let stride = (halves / entries) as usize;
                let tiles_at = body.len() - halves as usize * 2;
                for at in 0..rows as usize {
                    let header = 16 + at * CLUSTER_SH_SPARSE_ROW_RECORD_SIZE;
                    let row = word(body, header);
                    let first = word(body, header + 4) as usize;
                    for entry in 0..word(body, header + 8) as usize {
                        let start = tiles_at + (first + entry) * stride * 2;
                        for half in body[start..start + stride * 2].as_chunks_mut::<2>().0 {
                            *half = row_value(row, entry as u32).to_le_bytes();
                        }
                    }
                }
            }
        }
        ready
    }

    /// What the frame just drawn read: each sampled word leads to its own
    /// probe's tile in every base atlas, each sampled row pair to its own
    /// row's tiles, and every probe of a sampleable cluster is sampled. With
    /// no lit rows, the composed atlas shows the same tile.
    pub(super) fn check(&self) {
        let state = &self.f.state;
        let pools = state.gpu.as_ref().unwrap();
        let shape = pools.shape;
        assert!(state.whole_dense_slots <= TILE_VALUES, "each tile its own");
        let sampled = gpu_sampled_words(&self.f, &self.device, &self.queue);
        let composed = gpu_compose_words(&self.f, &self.device, &self.queue);
        let read = |texture: &wgpu::Texture| read_pool(&self.device, &self.queue, texture);
        let mut atlases = vec![read(&pools.base)];
        atlases.extend(pools.direct_base.as_ref().map(|base| read(base)));
        let total = (!self.lit_rows).then(|| read(&pools.total));
        for (dense, (&sampled, &compose)) in sampled.iter().zip(&composed).enumerate() {
            let value = self.probe_value(dense);
            for word in [sampled, compose] {
                if word == 0 {
                    continue;
                }
                let slot = word >> PROBE_INDIRECTION_SLOT_SHIFT;
                assert!(slot < shape.slots, "probe {dense} names slot {slot}");
                for atlas in &atlases {
                    for texel in tile(atlas, shape, slot) {
                        assert_eq!(texel, value, "probe {dense} at slot {slot}");
                    }
                }
            }
            if let (Some(total), true) = (&total, sampled != 0) {
                let slot = sampled >> PROBE_INDIRECTION_SLOT_SHIFT;
                // Past the border: every compose writes there.
                let middle = tile(total, shape, slot)[PHYSICAL_TILE_DIMENSION as usize * 3 + 3];
                assert_eq!(middle, value, "probe {dense} composed at slot {slot}");
            }
        }
        for &cluster in &state.sampleable {
            for dense in self.f.map.cluster_probes(cluster) {
                assert_ne!(sampled[dense as usize], 0, "cluster {cluster} is sampled");
            }
        }
        if self.lit_rows {
            self.check_rows();
        }
    }

    /// The value every texel of `dense`'s stored tile holds.
    fn probe_value(&self, dense: usize) -> u16 {
        let state = &self.f.state;
        let node = state.dense_node[dense].unwrap();
        tile_value(
            state.node_layouts[&node].global_base_slot
                + state.dense_node_local_slot[dense].unwrap(),
        )
    }

    fn check_rows(&self) {
        let pools = self.f.state.gpu.as_ref().unwrap();
        let words = |buffer: &wgpu::Buffer| {
            read_words(
                &self.device,
                &self.queue,
                buffer,
                (buffer.size() / 4) as usize,
            )
        };
        for (section_id, _) in self.families() {
            let family = pools.live_sparse_family(section_id).unwrap();
            let pairs = words(&family.row_pairs);
            let offsets = words(&family.compaction_metadata);
            let tiles = words(&family.tiles);
            let half = |at: u32| (tiles[at as usize / 2] >> (at % 2 * 16)) as u16;
            let stride = delta_probe_f16_stride(4) as u32;
            for &cluster in &self.f.state.sampleable {
                for row in self.f.map.cluster_sparse_rows(cluster) {
                    let [start, end] = [0, 1].map(|at| pairs[row as usize * 2 + at]);
                    assert_eq!(
                        end - start,
                        self.f.map.entry_count(section_id, row),
                        "id-{section_id} row {row}"
                    );
                    assert!(end <= pools.sparse_entry_capacity(section_id));
                    for entry in start..end {
                        let at = offsets[(family.compaction_entry_offset_words + entry) as usize];
                        assert!(at + stride <= pools.sparse_tile_f16_capacity(section_id));
                        let value = row_value(row, entry - start);
                        assert!(
                            (at..at + stride).all(|at| half(at) == value),
                            "id-{section_id} row {row} entry {entry} at {at}"
                        );
                    }
                }
            }
        }
    }

    /// What each probe the frame samples reads in every composed atlas.
    pub(super) fn composed(&self) -> BTreeMap<usize, Vec<Vec<u16>>> {
        let pools = self.f.state.gpu.as_ref().unwrap();
        let atlases: Vec<Vec<u8>> = [
            Some(&pools.total),
            pools.direct_atlas.as_ref().map(|pool| &pool.texture),
            pools.direct_handoff.as_ref().map(|pool| &pool.texture),
        ]
        .into_iter()
        .flatten()
        .map(|texture| read_pool(&self.device, &self.queue, texture))
        .collect();
        gpu_sampled_words(&self.f, &self.device, &self.queue)
            .into_iter()
            .enumerate()
            .filter(|&(_, word)| word != 0)
            .map(|(dense, word)| {
                let slot = word >> PROBE_INDIRECTION_SLOT_SHIFT;
                let tiles = atlases
                    .iter()
                    .map(|atlas| tile(atlas, pools.shape, slot))
                    .collect();
                (dense, tiles)
            })
            .collect()
    }

    /// Every probe this level samples shows what `still`, a level whose pools
    /// never changed size, composed for it.
    pub(super) fn assert_composes_as(&self, still: &Self, frame: usize) {
        let (mine, other) = (self.composed(), still.composed());
        assert!(mine.keys().eq(other.keys()), "frame {frame}: other probes");
        for (dense, tiles) in &mine {
            for (atlas, tile) in tiles.iter().enumerate() {
                assert_eq!(
                    lit_texels(tile),
                    lit_texels(&other[dense][atlas]),
                    "frame {frame}: probe {dense}, atlas {atlas}"
                );
            }
        }
    }

    /// No slot, entry or tile half has two owners, none lies past the live
    /// pools, and every probe's word names its own node's range.
    pub(super) fn assert_one_owner(&self) {
        let state = &self.f.state;
        let pools = state.gpu.as_ref().unwrap();
        let disjoint = |what: &str, mut ranges: Vec<PoolRange>, live: u32, capacity: u32| {
            ranges.retain(|range| range.len > 0);
            ranges.sort_unstable_by_key(|range| range.start);
            for pair in ranges.windows(2) {
                assert!(pair[0].end() <= pair[1].start, "{what}: {pair:?}");
            }
            assert_eq!(ranges.iter().map(|range| range.len).sum::<u32>(), live);
            assert!(ranges.iter().all(|range| range.end() <= capacity), "{what}");
        };
        let nodes = state.node_slots.iter().map(|(_, range)| range).collect();
        let live = state.dense_slots.live_units();
        disjoint("dense", nodes, live, pools.shape.slots);
        for (&section_id, pool) in state.sparse_pools.iter() {
            let rows: Vec<_> = pool.live_rows_from(0).collect();
            let capacity = self.sparse_capacity(section_id);
            let entries = rows.iter().map(|&(_, entries, _)| entries).collect();
            disjoint("entries", entries, pool.entries.live_units(), capacity.0);
            let tiles = rows.iter().map(|&(_, _, tiles)| tiles).collect();
            disjoint("tiles", tiles, pool.tiles.live_units(), capacity.1);
        }
        for (dense, &word) in state.compose_words.iter().enumerate() {
            if word != 0 {
                let range = state
                    .node_slots
                    .get(state.node_index.of_dense(dense as u32))
                    .expect("a word names a live node");
                let slot = word >> PROBE_INDIRECTION_SLOT_SHIFT;
                assert!((range.start..range.end()).contains(&slot), "probe {dense}");
            }
        }
    }
}

/// Tiles with a value of their own.
const TILE_VALUES: u32 = 0x800;

/// Stored tile `at`'s value, an f16 of its own from 0.25 up.
fn tile_value(at: u32) -> u16 {
    0x3400 + (at % TILE_VALUES) as u16
}

/// Entry `entry` of `row`'s, small beside every tile's.
fn row_value(row: u32, entry: u32) -> u16 {
    0x2000 + ((row * 0x95 + entry * 0x11) % 0xC00) as u16
}

/// The first half of each texel of `slot`'s physical tile.
fn tile(atlas: &[u8], shape: AtlasShape, slot: u32) -> Vec<u16> {
    let extent = shape.extent();
    let within = slot % shape.tiles_per_layer;
    let x = within % shape.tiles_per_row * PHYSICAL_TILE_DIMENSION;
    let y = within / shape.tiles_per_row * PHYSICAL_TILE_DIMENSION;
    let layer = slot / shape.tiles_per_layer * extent.height;
    (0..PHYSICAL_TILE_DIMENSION)
        .flat_map(|row| {
            (0..PHYSICAL_TILE_DIMENSION).map(move |column| (layer + y + row, x + column))
        })
        .map(|(line, column)| {
            let at = ((line * extent.width + column) * 8) as usize;
            u16::from_le_bytes([atlas[at], atlas[at + 1]])
        })
        .collect()
}

/// The texels of a composed tile whose lights the fixture's rows store: a row
/// holds 16 of the 36 the compose reads, so past them it reads whatever lies
/// next in the pool.
fn lit_texels(tile: &[u16]) -> Vec<u16> {
    let side = PHYSICAL_TILE_DIMENSION as usize;
    let stored = delta_probe_f16_stride(4) / DELTA_TILE_TEXEL_F16_COUNT;
    let logical = CLUSTER_SH_LOGICAL_TILE_DIMENSION as usize;
    (0..stored)
        .map(|at| tile[at / logical * side + at % logical])
        .collect()
}
