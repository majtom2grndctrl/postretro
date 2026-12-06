//! Valid-probe compaction: each post-drop CSR entry's dense payload cut to its kept tiles.
//! See: context/lib/build_pipeline.md §PRL section IDs.

use postretro_level_format::animated_direct_sh_delta_volumes::AnimatedDirectShDeltaVolumesSection;
use postretro_level_format::delta_sh_volumes::{
    AFFINITY_FACTOR, DELTA_TILE_TEXEL_F16_COUNT, DeltaShVolumesSection, PROBES_PER_CELL,
};
use postretro_level_format::direct_sh_delta_volumes::DirectShDeltaVolumesSection;
use postretro_level_format::lightmap::f32_to_f16_bits;
use postretro_level_format::sh_reconstruct::{Level, kept_mask, reconstruct_l2_tile};
use postretro_level_format::sh_volume::OctahedralShVolumeSection;

pub(super) fn compact_indirect_valid_probes(
    section: &DeltaShVolumesSection,
    base: &OctahedralShVolumeSection,
) -> anyhow::Result<DeltaShVolumesSection> {
    let compacted = compact_dense_valid_probe_payload(
        DenseDeltaPayload {
            section_name: "DeltaShVolumes",
            affinity_factor: section.affinity_factor,
            affinity_dims: section.affinity_dims,
            affinity_offsets: &section.affinity_offsets,
            affinity_lights: &section.affinity_lights,
            cell_levels: &section.cell_levels,
            delta_subblocks: &section.delta_subblocks,
            probe_stride: section.delta_probe_f16_stride(),
        },
        base,
    )?;

    Ok(DeltaShVolumesSection {
        affinity_factor: section.affinity_factor,
        affinity_dims: section.affinity_dims,
        tile_dimension: section.tile_dimension,
        tile_border: section.tile_border,
        animation_descriptor_indices: section.animation_descriptor_indices.clone(),
        valid_probe_masks: compacted.valid_probe_masks,
        cell_levels: section.cell_levels.clone(),
        affinity_offsets: section.affinity_offsets.clone(),
        affinity_lights: section.affinity_lights.clone(),
        delta_subblocks: compacted.delta_subblocks,
    })
}

pub(crate) fn compact_direct_valid_probes(
    section: &DirectShDeltaVolumesSection,
    base: &OctahedralShVolumeSection,
) -> anyhow::Result<DirectShDeltaVolumesSection> {
    let compacted = compact_dense_valid_probe_payload(
        DenseDeltaPayload {
            section_name: "DirectShDeltaVolumes",
            affinity_factor: section.affinity_factor,
            affinity_dims: section.affinity_dims,
            affinity_offsets: &section.affinity_offsets,
            affinity_lights: &section.affinity_lights,
            cell_levels: &section.cell_levels,
            delta_subblocks: &section.delta_subblocks,
            probe_stride: section.delta_probe_f16_stride(),
        },
        base,
    )?;

    Ok(DirectShDeltaVolumesSection {
        affinity_factor: section.affinity_factor,
        affinity_dims: section.affinity_dims,
        tile_dimension: section.tile_dimension,
        tile_border: section.tile_border,
        valid_probe_masks: compacted.valid_probe_masks,
        cell_levels: section.cell_levels.clone(),
        affinity_offsets: section.affinity_offsets.clone(),
        affinity_lights: section.affinity_lights.clone(),
        delta_subblocks: compacted.delta_subblocks,
    })
}

pub(super) fn compact_animated_direct_valid_probes(
    section: &AnimatedDirectShDeltaVolumesSection,
    base: &OctahedralShVolumeSection,
) -> anyhow::Result<AnimatedDirectShDeltaVolumesSection> {
    let compacted = compact_dense_valid_probe_payload(
        DenseDeltaPayload {
            section_name: "AnimatedDirectShDeltaVolumes",
            affinity_factor: section.affinity_factor,
            affinity_dims: section.affinity_dims,
            affinity_offsets: &section.affinity_offsets,
            affinity_lights: &section.affinity_lights,
            cell_levels: &section.cell_levels,
            delta_subblocks: &section.delta_subblocks,
            probe_stride: section.delta_probe_f16_stride(),
        },
        base,
    )?;

    Ok(AnimatedDirectShDeltaVolumesSection {
        affinity_factor: section.affinity_factor,
        affinity_dims: section.affinity_dims,
        tile_dimension: section.tile_dimension,
        tile_border: section.tile_border,
        animation_descriptor_indices: section.animation_descriptor_indices.clone(),
        valid_probe_masks: compacted.valid_probe_masks,
        cell_levels: section.cell_levels.clone(),
        affinity_offsets: section.affinity_offsets.clone(),
        affinity_lights: section.affinity_lights.clone(),
        delta_subblocks: compacted.delta_subblocks,
    })
}

struct CompactedDeltaPayload {
    valid_probe_masks: Vec<u64>,
    delta_subblocks: Vec<u16>,
}

struct DenseDeltaPayload<'a> {
    section_name: &'static str,
    affinity_factor: u8,
    affinity_dims: [u32; 3],
    affinity_offsets: &'a [u32],
    affinity_lights: &'a [u32],
    cell_levels: &'a [u8],
    delta_subblocks: &'a [u16],
    probe_stride: usize,
}

fn compact_dense_valid_probe_payload(
    payload: DenseDeltaPayload<'_>,
    base: &OctahedralShVolumeSection,
) -> anyhow::Result<CompactedDeltaPayload> {
    let DenseDeltaPayload {
        section_name,
        affinity_factor,
        affinity_dims,
        affinity_offsets,
        affinity_lights,
        cell_levels,
        delta_subblocks,
        probe_stride,
    } = payload;
    let affinity_cell_count =
        affinity_dims[0] as usize * affinity_dims[1] as usize * affinity_dims[2] as usize;
    anyhow::ensure!(
        affinity_factor == AFFINITY_FACTOR,
        "{section_name} affinity factor {affinity_factor} does not match the valid-probe compaction factor {AFFINITY_FACTOR}",
    );
    anyhow::ensure!(
        affinity_offsets.len() == affinity_cell_count.saturating_add(1)
            && affinity_offsets.first().copied() == Some(0)
            && affinity_offsets.windows(2).all(|pair| pair[0] <= pair[1])
            && affinity_offsets.last().copied() == u32::try_from(affinity_lights.len()).ok(),
        "{section_name} has an invalid CSR shape before valid-probe compaction"
    );
    anyhow::ensure!(
        affinity_dims == affinity_dims_for_grid(base.grid_dimensions, affinity_factor),
        "{section_name} affinity dims {affinity_dims:?} do not match OctahedralShVolume grid {:?} for valid-probe compaction",
        base.grid_dimensions,
    );
    anyhow::ensure!(
        base.probes.len() == base.total_probes(),
        "OctahedralShVolume probe metadata length {} does not match its grid volume {} during {section_name} compaction",
        base.probes.len(),
        base.total_probes(),
    );

    let dense_entry_stride = PROBES_PER_CELL
        .checked_mul(probe_stride)
        .ok_or_else(|| anyhow::anyhow!("{section_name} dense entry stride overflow"))?;
    let expected_dense_payload = affinity_lights
        .len()
        .checked_mul(dense_entry_stride)
        .ok_or_else(|| anyhow::anyhow!("{section_name} dense payload length overflow"))?;
    anyhow::ensure!(
        delta_subblocks.len() == expected_dense_payload,
        "{section_name} must retain dense 64-probe payloads until valid-probe compaction"
    );

    let valid_probe_masks: Vec<u64> = (0..affinity_cell_count)
        .map(|cell| valid_probe_mask_for_affinity_cell(base, affinity_dims, cell))
        .collect();
    // Each cell's stored (kept) probe set is derived from its coarsening level
    // and full validity. At L0 `kept_mask == validity`, so this is byte-for-byte
    // identical to the pre-coarsening path; L1/L2 store a coarser lattice while
    // the emitted `valid_probe_masks` remains full validity.
    let levels: Vec<Level> = (0..affinity_cell_count)
        .map(|cell| {
            let byte = *cell_levels.get(cell).ok_or_else(|| {
                anyhow::anyhow!(
                    "{section_name} cell_levels length {} is shorter than affinity cell count {affinity_cell_count} during valid-probe compaction",
                    cell_levels.len(),
                )
            })?;
            Level::from_u8(byte).ok_or_else(|| {
                anyhow::anyhow!(
                    "{section_name} cell level byte {byte} is out of range during valid-probe compaction"
                )
            })
        })
        .collect::<anyhow::Result<Vec<Level>>>()?;
    let kept_masks: Vec<u64> = levels
        .iter()
        .zip(&valid_probe_masks)
        .map(|(&level, &validity)| kept_mask(level, validity))
        .collect();
    let compact_tile_count = (0..affinity_cell_count).try_fold(0usize, |total, cell| {
        let entry_count = (affinity_offsets[cell + 1] - affinity_offsets[cell]) as usize;
        let cell_tiles = entry_count
            .checked_mul(kept_masks[cell].count_ones() as usize)
            .ok_or_else(|| anyhow::anyhow!("{section_name} compact tile count overflow"))?;
        total
            .checked_add(cell_tiles)
            .ok_or_else(|| anyhow::anyhow!("{section_name} compact tile count overflow"))
    })?;
    let capacity = compact_tile_count
        .checked_mul(probe_stride)
        .ok_or_else(|| anyhow::anyhow!("{section_name} compact payload length overflow"))?;
    let mut compacted_subblocks = Vec::with_capacity(capacity);

    for cell in 0..affinity_cell_count {
        let validity = valid_probe_masks[cell];
        let level = levels[cell];
        let kept = kept_masks[cell];
        let start = affinity_offsets[cell] as usize;
        let end = affinity_offsets[cell + 1] as usize;
        for entry in start..end {
            let dense_entry =
                &delta_subblocks[entry * dense_entry_stride..(entry + 1) * dense_entry_stride];
            match level {
                // L0/L1 copy each kept probe's raw dense tile in x-fastest order.
                // The copy loop is identical to the pre-coarsening path except
                // that it is gated by `kept` (which equals validity at L0).
                Level::L0 | Level::L1 => {
                    for local_probe in 0..PROBES_PER_CELL {
                        if kept & (1u64 << local_probe) == 0 {
                            continue;
                        }
                        let tile_start = local_probe * probe_stride;
                        compacted_subblocks
                            .extend_from_slice(&dense_entry[tile_start..tile_start + probe_stride]);
                    }
                }
                // L2 stores exactly one synthesized brick-mean tile at the
                // representative kept slot, over this entry's own valid probes.
                Level::L2 => {
                    if kept == 0 {
                        continue;
                    }
                    let mean_tile = synthesize_l2_mean_tile(dense_entry, validity, probe_stride);
                    compacted_subblocks.extend_from_slice(&mean_tile);
                }
            }
        }
    }

    Ok(CompactedDeltaPayload {
        valid_probe_masks,
        delta_subblocks: compacted_subblocks,
    })
}

/// Synthesize the L2 brick-mean tile for one dense delta entry, encoded as an
/// f16 RGB tile. The mean is taken over the entry's own VALID probe tiles using
/// [`reconstruct_l2_tile`] — the exact definition the classifier measured L2
/// error against and the render-cpu golden reads back — not a per-channel average
/// rolled here. The caller guarantees `validity != 0`, so the mean is defined.
fn synthesize_l2_mean_tile(dense_entry: &[u16], validity: u64, probe_stride: usize) -> Vec<u16> {
    let tile_texels = probe_stride / DELTA_TILE_TEXEL_F16_COUNT;
    let mut valid_tiles: [Option<Vec<glam::Vec3>>; PROBES_PER_CELL] = std::array::from_fn(|_| None);
    let mut remaining = validity;
    while remaining != 0 {
        let local = remaining.trailing_zeros() as usize;
        remaining &= remaining - 1;
        let base = local * probe_stride;
        let tile: Vec<glam::Vec3> = (0..tile_texels)
            .map(|texel| {
                let i = base + texel * DELTA_TILE_TEXEL_F16_COUNT;
                glam::Vec3::new(
                    crate::sh_bake::f16_bits_to_f32(dense_entry[i]),
                    crate::sh_bake::f16_bits_to_f32(dense_entry[i + 1]),
                    crate::sh_bake::f16_bits_to_f32(dense_entry[i + 2]),
                )
            })
            .collect();
        valid_tiles[local] = Some(tile);
    }
    let mean = reconstruct_l2_tile(&valid_tiles, tile_texels)
        .expect("a non-empty valid probe set yields an L2 brick mean");
    let mut encoded = Vec::with_capacity(probe_stride);
    for texel in mean {
        encoded.push(f32_to_f16_bits(texel.x));
        encoded.push(f32_to_f16_bits(texel.y));
        encoded.push(f32_to_f16_bits(texel.z));
    }
    encoded
}

fn affinity_dims_for_grid(grid_dimensions: [u32; 3], affinity_factor: u8) -> [u32; 3] {
    let factor = u32::from(affinity_factor);
    [
        grid_dimensions[0].div_ceil(factor),
        grid_dimensions[1].div_ceil(factor),
        grid_dimensions[2].div_ceil(factor),
    ]
}

fn valid_probe_mask_for_affinity_cell(
    base: &OctahedralShVolumeSection,
    affinity_dims: [u32; 3],
    cell_index: usize,
) -> u64 {
    let cell_index = cell_index as u32;
    let cell_x = cell_index % affinity_dims[0];
    let cell_y = (cell_index / affinity_dims[0]) % affinity_dims[1];
    let cell_z = cell_index / (affinity_dims[0] * affinity_dims[1]);
    let factor = u32::from(AFFINITY_FACTOR);
    let mut mask = 0u64;

    for local_z in 0..factor {
        for local_y in 0..factor {
            for local_x in 0..factor {
                let probe = [
                    cell_x * factor + local_x,
                    cell_y * factor + local_y,
                    cell_z * factor + local_z,
                ];
                if probe[0] >= base.grid_dimensions[0]
                    || probe[1] >= base.grid_dimensions[1]
                    || probe[2] >= base.grid_dimensions[2]
                {
                    continue;
                }
                let probe_index = probe[0] as usize
                    + probe[1] as usize * base.grid_dimensions[0] as usize
                    + probe[2] as usize
                        * base.grid_dimensions[0] as usize
                        * base.grid_dimensions[1] as usize;
                if base.probes[probe_index].validity != 0 {
                    let local = local_x + local_y * factor + local_z * factor * factor;
                    mask |= 1u64 << local;
                }
            }
        }
    }
    mask
}
