// The direct SH volume (id 35): each static-direct light's raw term per probe, cached per
// light over its reach, then summed per probe in light order and packed; the packed section memoised whole.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality)

use postretro_level_format::direct_sh_volume::DirectShVolumeSection;
use postretro_level_format::lightmap::IRRADIANCE_FORMAT_RGBA16F;
use postretro_level_format::octahedral::{
    IrradianceAtlasArrayLayout, irradiance_array_tile_location,
};
use postretro_level_format::sh_volume::OctahedralAtlasTexel;

use super::section_memo::SectionMemo;
use super::{
    DIRECT_SH_STAGE_ID, DIRECT_SH_STAGE_VERSION, DirectBakeInputs, TILE_BORDER, TILE_DIMENSION,
    direct_early_outs, direct_reach_csr, empty_section, static_direct_lights, static_probe_lights,
};
use crate::affinity_grid::AFFINITY_FACTOR;
use crate::bake_control::BakeControl;
use crate::cache::StageCache;
use crate::delta_sh_cache::ProbeEntryTally;
use crate::probe_grid::ProbeGrid;
use crate::probe_light_memo::{
    LightEntries, ProbeLightMemo, ProbeLightStage, bake_or_load_planned, f32_from_halves,
    push_f32_halves,
};
use crate::sh_bake::{
    ProbeGridLayout, RaytracingCtx, ShConfig, pack_octahedral_irradiance_tile,
    probe_direct_light_term, probe_direct_sh, sh_atlas_array_layout, static_light_refs, vec3_from,
};

/// The direct SH volume's per-light memo: each static-direct light's raw
/// pre-lobe term at every valid probe of every affinity cell it reaches.
pub(crate) const DIRECT_SH_STAGE: ProbeLightStage = ProbeLightStage {
    id: DIRECT_SH_STAGE_ID,
    version: DIRECT_SH_STAGE_VERSION,
};

/// Halves per probe in a light's block: 27 `f32` coefficients, exact.
const TERM_HALVES: usize = 27 * 2;
/// Probe slots per affinity cell.
const SLOTS: usize = (AFFINITY_FACTOR * AFFINITY_FACTOR * AFFINITY_FACTOR) as usize;
/// Progress units beside the CSR entries: the section's assembly (sum,
/// lobe and pack), fresh when it runs and cached on a section hit.
const ASSEMBLY_UNITS: usize = 1;

/// Bake id 35, reading and writing each light's entry when `cache` is
/// present, and its per-entry tally. Each light's terms are its own (a probe
/// sums its lights' terms in light order, which reproduces the multi-light
/// bake bit for bit), so a warm build that re-bakes one light equals cold.
/// With a cache the assembled section is memoised whole ([`SectionMemo`]):
/// a hit, which needs every entry's key but none of its bytes, reads no
/// entry and re-packs no probe. Progress counts each CSR entry and one unit
/// for the assembly, cached on a section hit.
/// The section is the lossless `IRRADIANCE_FORMAT_RGBA16F` form; BC6H
/// encoding happens at emit ([`super::encode_direct_section_bc6h`]). Empty
/// geometry yields the empty-section degradation path.
pub(crate) fn bake_direct_sh_volume_with_tally(
    inputs: &DirectBakeInputs<'_, '_>,
    grid: &ProbeGrid<'_>,
    config: &ShConfig,
    cache: Option<&StageCache>,
    control: &BakeControl,
) -> (DirectShVolumeSection, ProbeEntryTally) {
    debug_assert!(
        grid.fits(config),
        "the build's grid is laid out at this spacing"
    );
    let layout = &grid.layout;
    if layout.is_empty() {
        control.publish_total(0);
        return (empty_section(), ProbeEntryTally::default());
    }

    let static_lights = static_light_refs(inputs.sh_ctx);
    let (direct_lights, global_indices) = static_direct_lights(&static_lights);
    let early_outs = direct_early_outs(inputs.embedded_emitters, &global_indices);
    let csr = direct_reach_csr(&grid.flood, &direct_lights);
    control.publish_total(csr.lights.len() + ASSEMBLY_UNITS);

    let lights = static_probe_lights(
        inputs,
        layout,
        &csr,
        &direct_lights,
        &early_outs,
        cache.is_some(),
    );
    let memo = cache
        .map(|cache| ProbeLightMemo::new(cache, DIRECT_SH_STAGE, layout, csr.affinity_dims, &[]));
    let entries = LightEntries::plan(memo.as_ref(), &lights, &csr.lights, &csr.cells);
    let section_memo =
        cache.map(|cache| SectionMemo::new(cache, &entries, layout, csr.affinity_dims));
    if let Some(section) = section_memo.as_ref().and_then(|memo| memo.load(layout)) {
        // A section hit checkpoints without a bake permit.
        control.governor().checkpoint();
        control.advance_cached(csr.lights.len() + ASSEMBLY_UNITS);
        let tally = ProbeEntryTally {
            hits: csr.lights.len(),
            misses: 0,
        };
        return (section, tally);
    }
    let ctx = RaytracingCtx {
        // Direct-light visibility rays never bounce, so they stay colour-blind.
        bounce_materials: None,
        bvh: inputs.sh_ctx.bvh,
        primitives: inputs.sh_ctx.primitives,
        geometry: inputs.sh_ctx.geometry,
    };
    let blocks = bake_or_load_planned(
        memo.as_ref(),
        &entries,
        &csr.lights,
        SLOTS * TERM_HALVES,
        control,
        |light, cell| {
            let light = light as usize;
            let mut block = Vec::with_capacity(SLOTS * TERM_HALVES);
            for_each_cell_slot(layout, csr.affinity_dims, cell, |probe| {
                match probe.filter(|&probe| layout.validity[probe] != 0) {
                    Some(probe) => push_f32_halves(
                        &mut block,
                        &probe_direct_light_term(
                            &ctx,
                            vec3_from(layout.probe_positions[probe]),
                            direct_lights[light],
                            lights[light].seed_axis,
                            early_outs[light],
                            layout.probe_seed(probe),
                            None,
                        ),
                    ),
                    None => block.extend(std::iter::repeat_n(0u16, TERM_HALVES)),
                }
            });
            block
        },
    );

    // Each cell's probes sum their lights' terms in CSR (ascending light)
    // order; a valid probe no light reaches still takes its zero tile.
    let cell_tiles = blocks.map_cells(&csr.offsets, &csr.lights, |cell, terms| {
        let mut tiles = Vec::new();
        let mut slot = 0;
        for_each_cell_slot(layout, csr.affinity_dims, cell, |probe| {
            if let Some(probe) = probe {
                tiles.push((probe, probe_tile(layout, probe, slot, terms)));
            }
            slot += 1;
        });
        tiles
    });
    let mut tiles: Vec<Vec<OctahedralAtlasTexel>> = vec![Vec::new(); layout.total_probes()];
    for (probe, tile) in cell_tiles.into_iter().flatten() {
        tiles[probe] = tile;
    }
    debug_assert!(
        tiles.iter().all(|tile| !tile.is_empty()),
        "every probe lies in one affinity cell"
    );

    let dims = layout.dims;
    let atlas_layout =
        sh_atlas_array_layout(dims, TILE_DIMENSION).unwrap_or_else(|e| panic!("{e}"));
    let atlas = pack_atlas(&tiles, atlas_layout);
    let section = DirectShVolumeSection {
        grid_origin: [
            layout.origin.x as f32,
            layout.origin.y as f32,
            layout.origin.z as f32,
        ],
        cell_size: layout.cell_size,
        grid_dimensions: dims,
        tile_dimension: TILE_DIMENSION,
        tile_border: TILE_BORDER,
        atlas_dimensions: [atlas_layout.atlas_width, atlas_layout.atlas_height],
        layer_count: atlas_layout.layer_count,
        tiles_per_layer: atlas_layout.tiles_per_layer,
        atlas_tiles_per_row: atlas_layout.atlas_tiles_per_row,
        irradiance_format: IRRADIANCE_FORMAT_RGBA16F,
        atlas,
    };
    control.advance_fresh(ASSEMBLY_UNITS);
    if let Some(memo) = &section_memo {
        memo.store(&section);
    }
    (section, blocks.tally)
}

/// Visit affinity cell `cell`'s block slots in order (local x fastest):
/// each slot's linear probe, or `None` past the grid's edge.
pub(crate) fn for_each_cell_slot(
    layout: &ProbeGridLayout,
    affinity_dims: [u32; 3],
    cell: u32,
    mut visit: impl FnMut(Option<usize>),
) {
    let [nx, ny, nz] = layout.dims;
    let cell_x = cell % affinity_dims[0];
    let cell_y = cell / affinity_dims[0] % affinity_dims[1];
    let cell_z = cell / (affinity_dims[0] * affinity_dims[1]);
    for local_z in 0..AFFINITY_FACTOR {
        for local_y in 0..AFFINITY_FACTOR {
            for local_x in 0..AFFINITY_FACTOR {
                let x = cell_x * AFFINITY_FACTOR + local_x;
                let y = cell_y * AFFINITY_FACTOR + local_y;
                let z = cell_z * AFFINITY_FACTOR + local_z;
                visit((x < nx && y < ny && z < nz).then(|| {
                    x as usize + y as usize * nx as usize + z as usize * nx as usize * ny as usize
                }));
            }
        }
    }
}

/// Probe `probe`'s packed tile: its lights' terms at block slot `slot`
/// summed in order, then the cosine lobe. An invalid probe packs the
/// all-zero tile.
fn probe_tile(
    layout: &ProbeGridLayout,
    probe: usize,
    slot: usize,
    terms: &[Vec<u16>],
) -> Vec<OctahedralAtlasTexel> {
    #[cfg(test)]
    crate::bake_counters::bump(|counts| counts.direct_sh_probe_packs += 1);
    if layout.validity[probe] == 0 {
        return pack_octahedral_irradiance_tile(&[0.0; 27], false, TILE_DIMENSION, TILE_BORDER);
    }
    let mut sum = [0f32; 27];
    for block in terms {
        let term = &block[slot * TERM_HALVES..(slot + 1) * TERM_HALVES];
        for (value, pair) in sum.iter_mut().zip(term.as_chunks::<2>().0) {
            *value += f32_from_halves(pair);
        }
    }
    pack_octahedral_irradiance_tile(&probe_direct_sh(sum), true, TILE_DIMENSION, TILE_BORDER)
}

/// Pack per-probe octahedral tiles into the dense near-square atlas, then
/// serialize to the row-major `Rgba16Float` byte blob (the lossless intermediate
/// variant). Byte layout matches the indirect `OctahedralShVolumeSection` atlas
/// block, so the BC6H encoder in [`super::encode_direct_section_bc6h`] reads a
/// familiar input.
fn pack_atlas(
    tiles: &[Vec<OctahedralAtlasTexel>],
    atlas_layout: IrradianceAtlasArrayLayout,
) -> Vec<u8> {
    let atlas_width = atlas_layout.atlas_width as usize;
    let layer_texel_count = atlas_width * atlas_layout.atlas_height as usize;
    let atlas_texel_count = atlas_layout.layer_count as usize * layer_texel_count;
    let mut atlas = vec![OctahedralAtlasTexel::default(); atlas_texel_count];
    for (probe_index, tile) in tiles.iter().enumerate() {
        let [layer, tile_x, tile_y] = irradiance_array_tile_location(
            probe_index,
            atlas_layout.tiles_per_layer,
            atlas_layout.atlas_tiles_per_row,
        );
        let origin = [tile_x * TILE_DIMENSION, tile_y * TILE_DIMENSION];
        let layer_offset = layer as usize * layer_texel_count;
        for tile_y in 0..TILE_DIMENSION {
            for tile_x in 0..TILE_DIMENSION {
                let texel = tile[(tile_y * TILE_DIMENSION + tile_x) as usize];
                let atlas_x = origin[0] + tile_x;
                let atlas_y = origin[1] + tile_y;
                let off = layer_offset + atlas_y as usize * atlas_width + atlas_x as usize;
                atlas[off] = texel;
            }
        }
    }

    // Row-major f16×4 RGBA, little-endian — byte-identical to the indirect atlas
    // texel block. Stored verbatim under `irradiance_len`.
    let mut bytes = Vec::with_capacity(atlas_texel_count * 8);
    for texel in &atlas {
        for channel in &texel.rgba {
            bytes.extend_from_slice(&channel.to_le_bytes());
        }
    }
    bytes
}
