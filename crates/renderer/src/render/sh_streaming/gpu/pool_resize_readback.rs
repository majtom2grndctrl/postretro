//! What a [`Level`]'s pools hold: every stored tile given a value of its own as
//! its chunk is decoded, and read back through the GPU's own words and row
//! pairs, so a word naming the wrong slot, or a slot half filled, reads as
//! another value.
//! See: context/lib/rendering_pipeline.md §4 (Bounded SH pool; Seam windows)

use std::collections::{BTreeMap, BTreeSet};

use postretro_level_format::cluster_sh_payloads::CLUSTER_SH_LOGICAL_TILE_DIMENSION;
use postretro_level_format::delta_sh_volumes::DELTA_TILE_TEXEL_F16_COUNT;
use postretro_level_format::sh_pool_size::PHYSICAL_TILE_DIMENSION;
use postretro_level_loader::PreparedShCluster;

use super::pool_readback_test_support::read_pool;
use super::pool_resize_support::{Frames, Level};
use super::shared_storage_tests::{gpu_compose_words, gpu_sampled_words, read_words};
use super::*;
use crate::render::sh_streaming::{
    DIRECT_BASE_ID, INDIRECT_BASE_ID, ISOLATED_ATLAS_BLOCK, PROBE_INDIRECTION_SLOT_SHIFT,
    PoolRange, SPARSE_ROWS_BLOCK,
};
impl Level {
    /// `cluster`'s chunk, every stored tile its own value.
    pub(super) fn prepared(&self, cluster: u32) -> PreparedShCluster {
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
    /// no lit rows, the composed atlas of a drawn level shows the same tile.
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
        // A held level's sampled rows may trail their storage: nothing draws it.
        let drawn = !matches!(self.frames, Frames::Held(_));
        let total = (drawn && !self.lit_rows).then(|| read(&pools.total));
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
