//! A growth slice's build on the stream thread: each live record the frame
//! thread named, a node's slots or a sparse row, copied whole from the live
//! generation into the arrived one on the GPU.
//! See: context/lib/rendering_pipeline.md §4 (Bounded SH pool; IP constraints)

use super::super::*;
use crate::render::sh_streaming::PoolRange;
use crate::render::sh_streaming::pool_demand::PoolCap;

/// One slice of a spread: whole records, named by the frame thread.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(in crate::render::sh_streaming) struct GrowthSliceRequest {
    /// Each live node's dense slots.
    pub(in crate::render::sh_streaming) dense: Vec<PoolRange>,
    pub(in crate::render::sh_streaming) rows: Vec<SliceRow>,
}

/// One live sparse row: its pair, entries and f16 tiles.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::render::sh_streaming) struct SliceRow {
    pub(in crate::render::sh_streaming) section_id: u32,
    pub(in crate::render::sh_streaming) row: u32,
    pub(in crate::render::sh_streaming) entries: PoolRange,
    pub(in crate::render::sh_streaming) tiles: PoolRange,
}

/// The two generations a slice copies between, taken when it is sent.
pub(in crate::render::sh_streaming) struct GrowthSliceTargets {
    shape: AtlasShape,
    /// Where a record may end and lie in both.
    room: PoolCap,
    dense: Vec<(GpuTexture, GpuTexture)>,
    sparse: Vec<(u32, SparseFamilyBuffers, SparseFamilyBuffers)>,
}

impl StreamingGpuPools {
    /// The live and arrived handles a slice sent now copies between.
    pub(in crate::render::sh_streaming) fn growth_slice_targets(&self) -> GrowthSliceTargets {
        let dense = self.spread_dense_pairs();
        debug_assert_eq!(
            dense.len() as u32,
            self.spread_dense_pair_count(),
            "the walk counts the pairs a slice copies between"
        );
        GrowthSliceTargets {
            shape: self.shape,
            room: self.spread_room().unwrap_or_default(),
            dense,
            sparse: self.spread_sparse_pairs(),
        }
    }
}

/// The texel regions a run of `len` slots from `start` covers at `shape`:
/// per layer, a partial first row, the full rows between, a partial last
/// row. A node's slots may straddle a layer; its regions stay one record.
pub(in crate::render::sh_streaming) fn slot_regions(
    shape: AtlasShape,
    start: u32,
    len: u32,
) -> Vec<(wgpu::Origin3d, wgpu::Extent3d)> {
    let mut regions = Vec::new();
    for_each_slot_region(shape, start, len, |origin, extent| {
        regions.push((origin, extent));
    });
    regions
}

/// How many regions [`slot_regions`] makes, with no allocation: a node's
/// copies per dense atlas, which the frame thread counts as it walks a
/// slice.
pub(in crate::render::sh_streaming) fn slot_region_count(
    shape: AtlasShape,
    start: u32,
    len: u32,
) -> u32 {
    let mut count = 0;
    for_each_slot_region(shape, start, len, |_, _| count += 1);
    count
}

/// The copies one live sparse row's record makes: its pair, and its
/// entries, entry offsets and tiles where it has any.
pub(in crate::render::sh_streaming) fn row_copies(entries: u32, tiles: u32) -> u32 {
    1 + 2 * u32::from(entries > 0) + u32::from(tiles > 0)
}

fn for_each_slot_region(
    shape: AtlasShape,
    start: u32,
    len: u32,
    mut region: impl FnMut(wgpu::Origin3d, wgpu::Extent3d),
) {
    let tile = postretro_level_format::sh_pool_size::PHYSICAL_TILE_DIMENSION;
    let per_row = shape.tiles_per_row;
    let per_layer = shape.tiles_per_layer;
    let mut slot = start;
    let end = start + len;
    let mut push = |layer: u32, row: u32, column: u32, columns: u32, rows: u32| {
        region(
            wgpu::Origin3d {
                x: column * tile,
                y: row * tile,
                z: layer,
            },
            wgpu::Extent3d {
                width: columns * tile,
                height: rows * tile,
                depth_or_array_layers: 1,
            },
        );
    };
    while slot < end {
        let layer = slot / per_layer;
        let within = slot % per_layer;
        let layer_end = end.min((layer + 1) * per_layer);
        let (row, column) = (within / per_row, within % per_row);
        if column != 0 || layer_end - slot < per_row {
            // A partial row: to its end, or the run's.
            let columns = (per_row - column).min(layer_end - slot);
            push(layer, row, column, columns, 1);
            slot += columns;
            continue;
        }
        // Full rows, as one region.
        let rows = (layer_end - slot) / per_row;
        push(layer, row, 0, per_row, rows);
        slot += rows * per_row;
    }
}

/// Stage `request`'s copies: each node a record (its slots in every dense
/// atlas the growth replaces), then each sparse row a record (its pair,
/// entries, entry offsets and tiles). The arrived generation is sampled by
/// nothing until the swap, so a slice names nothing and its records land in
/// any slice; none splits.
pub(in crate::render::sh_streaming) fn write_growth_slice(
    uploads: &mut StagedUploads,
    request: &GrowthSliceRequest,
    targets: &GrowthSliceTargets,
) -> Result<(), ShResidencyDrainError> {
    for range in &request.dense {
        if range
            .start
            .checked_add(range.len)
            .is_none_or(|end| end > targets.room.dense_slots)
        {
            return Err(ShResidencyDrainError::GpuCapacity {
                reason: "a growth slice copies slots past one of its two generations",
            });
        }
        for (origin, extent) in slot_regions(targets.shape, range.start, range.len) {
            for (live, next) in &targets.dense {
                uploads.copy_texture_region(live, origin, next, origin, extent);
            }
        }
        uploads.end_record();
    }
    for row in &request.rows {
        let (_, live, next) = targets
            .sparse
            .iter()
            .find(|(section_id, _, _)| *section_id == row.section_id)
            .ok_or(ShResidencyDrainError::GpuCapacity {
                reason: "a growth slice names a sparse family that is not growing",
            })?;
        if !targets
            .room
            .holds_row(row.section_id, (row.entries, row.tiles))
        {
            return Err(ShResidencyDrainError::GpuCapacity {
                reason: "a growth slice copies a sparse row past one of its two generations",
            });
        }
        let pair = u64::from(row.row) * 8;
        uploads.copy_buffer_range(&live.row_pairs, pair, &next.row_pairs, pair, 8)?;
        let entries = u64::from(row.entries.start) * 4;
        let entry_bytes = u64::from(row.entries.len) * 4;
        uploads.copy_buffer_range(&live.lights, entries, &next.lights, entries, entry_bytes)?;
        let offsets =
            (u64::from(live.compaction_entry_offset_words) + u64::from(row.entries.start)) * 4;
        uploads.copy_buffer_range(
            &live.compaction_metadata,
            offsets,
            &next.compaction_metadata,
            offsets,
            entry_bytes,
        )?;
        let tiles = u64::from(row.tiles.start) * 2;
        uploads.copy_buffer_range(
            &live.tiles,
            tiles,
            &next.tiles,
            tiles,
            u64::from(row.tiles.len) * 2,
        )?;
        uploads.end_record();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shape() -> AtlasShape {
        AtlasShape {
            tiles_per_row: 4,
            tiles_per_layer: 16,
            layers: 3,
            slots: 48,
        }
    }

    fn covered(regions: &[(wgpu::Origin3d, wgpu::Extent3d)]) -> Vec<u32> {
        let mut slots = Vec::new();
        for (origin, extent) in regions {
            for row in 0..extent.height / 8 {
                for column in 0..extent.width / 8 {
                    slots.push(origin.z * 16 + (origin.y / 8 + row) * 4 + origin.x / 8 + column);
                }
            }
        }
        slots.sort_unstable();
        slots
    }

    // A node's slots map to whole regions, a node straddling a layer
    // included, each slot once and no other.
    #[test]
    fn a_slot_run_maps_to_regions_covering_exactly_its_slots() {
        for (start, len) in [(0, 1), (3, 2), (0, 16), (5, 20), (14, 4), (2, 40), (47, 1)] {
            let regions = slot_regions(shape(), start, len);
            assert_eq!(covered(&regions), (start..start + len).collect::<Vec<_>>());
            assert_eq!(
                slot_region_count(shape(), start, len) as usize,
                regions.len(),
                "the frame thread counts the copies the build makes"
            );
            // Per layer at most a partial row, full rows, a partial row.
            let layers = (start + len - 1) / 16 - start / 16 + 1;
            assert!(
                regions.len() as u32 <= layers * 3,
                "{start}+{len}: {regions:?}"
            );
        }
    }
}
