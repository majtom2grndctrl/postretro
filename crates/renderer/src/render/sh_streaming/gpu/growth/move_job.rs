//! A shrink's moves on the stream thread: each live record past the pool's
//! new size copied whole below it inside the live generation, then the words
//! and row pairs that name it, in the request's last slice.
//! See: context/lib/rendering_pipeline.md §4 (Bounded SH pool; IP constraints)
//!
//! A buffer takes no copy from itself, nor a texture layer from itself, so
//! rows go through a scratch buffer and a tile that stays on its layer goes
//! through a scratch texture.

use postretro_level_format::sh_pool_size::PHYSICAL_TILE_DIMENSION;

use super::super::stream_job::{ShStreamTargets, write_moved_words};
use super::super::*;
use crate::render::GpuDevice;
use crate::render::gpu_create::GpuCreate;
use crate::render::mover_channel::MoverChannelResources;
use crate::render::sh_streaming::PoolRange;
use crate::render::sh_streaming::allocator::SparseRowMove;
use crate::render::sh_streaming::requests::WordRequest;

/// The scratch buffer sparse moves go through: a longer row goes in pieces,
/// all in its one record.
pub(super) const MOVE_SCRATCH_ROW_BYTES: u64 = 64 * 1024;

/// One drain's moves: whole records, and the words that name the moved nodes
/// as the mirrors hold them.
#[derive(Debug, Default)]
pub(in crate::render::sh_streaming) struct MoveRequest {
    /// Each moved node's dense slots, from and to.
    pub(in crate::render::sh_streaming) nodes: Vec<(PoolRange, PoolRange)>,
    /// Each moved sparse row, by family.
    pub(in crate::render::sh_streaming) rows: Vec<(u32, SparseRowMove)>,
    pub(in crate::render::sh_streaming) words: WordRequest,
}

impl MoveRequest {
    pub(in crate::render::sh_streaming) fn is_empty(&self) -> bool {
        self.nodes.is_empty() && self.rows.is_empty()
    }
}

/// What a shrink's moves bounce through, made as the first move needs it and
/// dropped with the shrink's clearing.
#[derive(Default)]
pub(in crate::render::sh_streaming) struct MoveScratch {
    /// One tile row per atlas format.
    tiles: Vec<GpuTexture>,
    rows: Option<GpuBuffer>,
}

/// The live backings a move sent now copies within.
pub(in crate::render::sh_streaming) struct MoveTargets {
    shape: AtlasShape,
    atlases: Vec<GpuTexture>,
    tiles: Vec<GpuTexture>,
    sparse: Vec<(u32, SparseFamilyBuffers)>,
    rows: Option<GpuBuffer>,
    words: std::sync::Arc<ShStreamTargets>,
}

impl StreamingGpuPools {
    /// The handles `request` copies through, its scratch made if this is the
    /// first move to need it.
    pub(in crate::render::sh_streaming) fn move_targets(
        &mut self,
        device: &GpuDevice,
        request: &MoveRequest,
        mover_channel: &MoverChannelResources,
        grid: [u32; 3],
    ) -> std::sync::Arc<MoveTargets> {
        let bounces = request
            .nodes
            .iter()
            .any(|&(from, to)| bounces(self.shape, from, to));
        let needs_tiles = bounces
            && self
                .move_scratch
                .as_ref()
                .is_none_or(|scratch| scratch.tiles.is_empty());
        let needs_rows = !request.rows.is_empty()
            && self
                .move_scratch
                .as_ref()
                .is_none_or(|scratch| scratch.rows.is_none());
        // It reads in the ledger beside the generation it serves.
        let _claim = postretro_memory::scope_claim(self.generation_claim());
        if needs_tiles {
            let size = self.bounce_extent();
            let tiles = self
                .atlas_formats()
                .into_iter()
                .map(|format| {
                    device.new_texture(&wgpu::TextureDescriptor {
                        label: Some("Streamed SH Move Scratch Tiles"),
                        size,
                        mip_level_count: 1,
                        sample_count: 1,
                        dimension: wgpu::TextureDimension::D2,
                        format,
                        usage: wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST,
                        view_formats: &[],
                    })
                })
                .collect();
            self.move_scratch.get_or_insert_default().tiles = tiles;
        }
        if needs_rows {
            let rows = device.new_buffer(&wgpu::BufferDescriptor {
                label: Some("Streamed SH Move Scratch Rows"),
                size: MOVE_SCRATCH_ROW_BYTES,
                usage: wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.move_scratch.get_or_insert_default().rows = Some(rows);
        }
        let scratch = self.move_scratch.as_ref();
        let mut sections: Vec<u32> = request.rows.iter().map(|&(section, _)| section).collect();
        sections.sort_unstable();
        sections.dedup();
        std::sync::Arc::new(MoveTargets {
            shape: self.shape,
            atlases: if request.nodes.is_empty() {
                Vec::new()
            } else {
                self.live_atlases()
            },
            tiles: scratch.map_or_else(Vec::new, |scratch| scratch.tiles.clone()),
            sparse: sections
                .into_iter()
                .filter_map(|section| Some((section, self.live_sparse_family(section)?)))
                .collect(),
            rows: scratch.and_then(|scratch| scratch.rows.clone()),
            words: self.stream_targets(mover_channel, grid),
        })
    }

    pub(in crate::render::sh_streaming) fn take_move_scratch(&mut self) -> Option<MoveScratch> {
        self.move_scratch.take()
    }
}

/// Copies moving `from`'s slots to `to` takes in one atlas.
pub(in crate::render::sh_streaming) fn move_copies(
    shape: AtlasShape,
    from: PoolRange,
    to: PoolRange,
) -> u32 {
    let mut copies = 0;
    for_each_piece(shape, from, to, |source, target, _| {
        copies += if source.z == target.z { 2 } else { 1 };
    });
    copies
}

/// Copies moving `row` takes: each part in and out of the scratch buffer, its
/// entry offsets and its pair.
pub(in crate::render::sh_streaming) fn row_move_copies(row: &SparseRowMove) -> u32 {
    let (entry_bytes, tile_bytes) = row_part_bytes(row);
    let pieces =
        entry_bytes.div_ceil(MOVE_SCRATCH_ROW_BYTES) + tile_bytes.div_ceil(MOVE_SCRATCH_ROW_BYTES);
    2 * pieces as u32 + 2
}

/// Bytes of the lights and of the tiles `row` copies, none for a part that
/// stays.
fn row_part_bytes(row: &SparseRowMove) -> (u64, u64) {
    let entries = if row.moves_entries() {
        u64::from(row.to.0.len) * 4
    } else {
        0
    };
    let tiles = if row.moves_tiles() {
        u64::from(row.to.1.len) * 2
    } else {
        0
    };
    (entries, tiles)
}

fn bounces(shape: AtlasShape, from: PoolRange, to: PoolRange) -> bool {
    let mut same_layer = false;
    for_each_piece(shape, from, to, |source, target, _| {
        same_layer |= source.z == target.z;
    });
    same_layer
}

/// `from`'s slots onto `to`'s, in pieces that lie on one tile row at both
/// ends.
fn for_each_piece(
    shape: AtlasShape,
    from: PoolRange,
    to: PoolRange,
    mut piece: impl FnMut(wgpu::Origin3d, wgpu::Origin3d, wgpu::Extent3d),
) {
    let per_row = shape.tiles_per_row;
    let origin = |slot: u32| {
        let within = slot % shape.tiles_per_layer;
        wgpu::Origin3d {
            x: within % per_row * PHYSICAL_TILE_DIMENSION,
            y: within / per_row * PHYSICAL_TILE_DIMENSION,
            z: slot / shape.tiles_per_layer,
        }
    };
    let mut at = 0;
    while at < from.len {
        let (source, target) = (from.start + at, to.start + at);
        let columns = (from.len - at)
            .min(per_row - source % shape.tiles_per_layer % per_row)
            .min(per_row - target % shape.tiles_per_layer % per_row);
        piece(
            origin(source),
            origin(target),
            wgpu::Extent3d {
                width: columns * PHYSICAL_TILE_DIMENSION,
                height: PHYSICAL_TILE_DIMENSION,
                depth_or_array_layers: 1,
            },
        );
        at += columns;
    }
}

/// Stage `request`: a record per node, its slots in every atlas, and per row,
/// its lights, tiles and entry offsets; then the words, texels and pairs that
/// name them, which land in the last slice.
pub(in crate::render::sh_streaming::gpu) fn write_moves(
    uploads: &mut StagedUploads,
    request: &MoveRequest,
    targets: &MoveTargets,
) -> Result<(), ShResidencyDrainError> {
    for &(from, to) in &request.nodes {
        if from.end() > targets.shape.slots || to.end() > targets.shape.slots || from.len != to.len
        {
            return Err(ShResidencyDrainError::SlotOverflow);
        }
        for atlas in &targets.atlases {
            let scratch = targets
                .tiles
                .iter()
                .find(|scratch| scratch.format() == atlas.format());
            let mut missing = false;
            for_each_piece(targets.shape, from, to, |source, target, extent| {
                if source.z != target.z {
                    uploads.copy_texture_region(atlas, source, atlas, target, extent);
                } else if let Some(scratch) = scratch {
                    let zero = wgpu::Origin3d::ZERO;
                    uploads.copy_texture_region(atlas, source, scratch, zero, extent);
                    uploads.copy_texture_region(scratch, zero, atlas, target, extent);
                } else {
                    missing = true;
                }
            });
            if missing {
                return Err(ShResidencyDrainError::GpuCapacity {
                    reason: "a dense move on one layer has no scratch texture",
                });
            }
        }
        uploads.end_record();
    }
    for (section_id, row) in &request.rows {
        write_row_move(uploads, *section_id, row, targets)?;
    }
    write_moved_words(uploads.naming(), &request.words, &targets.words)
}

fn write_row_move(
    uploads: &mut StagedUploads,
    section_id: u32,
    row: &SparseRowMove,
    targets: &MoveTargets,
) -> Result<(), ShResidencyDrainError> {
    let family = targets
        .sparse
        .iter()
        .find(|(section, _)| *section == section_id)
        .map(|(_, family)| family)
        .ok_or(ShResidencyDrainError::GpuCapacity {
            reason: "a sparse move names an absent family",
        })?;
    let scratch = targets
        .rows
        .as_ref()
        .ok_or(ShResidencyDrainError::GpuCapacity {
            reason: "a sparse move has no scratch buffer",
        })?;
    let (entry_bytes, tile_bytes) = row_part_bytes(row);
    let starts = |from: PoolRange, to: PoolRange, unit: u64| {
        (u64::from(from.start) * unit, u64::from(to.start) * unit)
    };
    for (buffer, (source, target), bytes) in [
        (&family.lights, starts(row.from.0, row.to.0, 4), entry_bytes),
        (&family.tiles, starts(row.from.1, row.to.1, 2), tile_bytes),
    ] {
        let mut at = 0;
        while at < bytes {
            let piece = (bytes - at).min(MOVE_SCRATCH_ROW_BYTES);
            uploads.copy_buffer_range(buffer, source + at, scratch, 0, piece)?;
            uploads.copy_buffer_range(scratch, 0, buffer, target + at, piece)?;
            at += piece;
        }
    }
    let (entries, tiles) = row.to;
    let offsets: Vec<u32> = (0..entries.len)
        .map(|entry| tiles.start + entry * row.tile_f16_per_entry)
        .collect();
    if !offsets.is_empty() {
        // Entries that stay keep their pair, so their new offsets ride in the
        // record that fills the tiles they name.
        uploads.write_buffer(
            &family.compaction_metadata,
            (u64::from(family.compaction_entry_offset_words) + u64::from(entries.start)) * 4,
            &u32_bytes(&offsets),
        )?;
    }
    uploads.end_record();
    if row.moves_entries() {
        uploads.naming().write_buffer(
            &family.row_pairs,
            u64::from(row.row) * 8,
            &u32_bytes(&[entries.start, entries.end()]),
        )?;
        uploads.naming().end_record();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    // Two tile rows of four a layer: a straddling run's pieces reach exactly
    // its slots, each piece on one tile row at both ends, and only a piece
    // that stays on its layer needs the scratch texture.
    #[test]
    fn a_moved_run_is_cut_where_either_end_leaves_its_tile_row() {
        let shape = AtlasShape {
            tiles_per_row: 4,
            tiles_per_layer: 8,
            layers: 4,
            slots: 32,
        };
        let range = |start, len| PoolRange { start, len };
        for (from, to) in [
            (range(6, 5), range(1, 5)),
            (range(16, 8), range(3, 8)),
            (range(31, 1), range(0, 1)),
            (range(9, 12), range(20, 12)),
        ] {
            let slot = |origin: wgpu::Origin3d| origin.z * 8 + origin.y / 8 * 4 + origin.x / 8;
            let (mut at, mut copies) = (0, 0);
            for_each_piece(shape, from, to, |source, target, extent| {
                let columns = extent.width / 8;
                assert_eq!(slot(source), from.start + at);
                assert_eq!(slot(target), to.start + at);
                assert!(source.x + extent.width <= 32 && target.x + extent.width <= 32);
                copies += if source.z == target.z { 2 } else { 1 };
                at += columns;
            });
            assert_eq!(at, from.len, "every slot once");
            assert_eq!(move_copies(shape, from, to), copies);
        }
        assert!(bounces(shape, range(6, 5), range(1, 5)));
        assert!(!bounces(shape, range(16, 8), range(3, 8)));
    }
}
