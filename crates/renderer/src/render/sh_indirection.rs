// Load-derived SH probe indirection shared by the compose and sampler paths.
//
// The word is deliberately not serialized. id-34 metadata is the only source
// of validity, brick density level, and the stored-atlas slot mapping.

use postretro_level_format::delta_sh_volumes::AFFINITY_FACTOR;
use postretro_level_format::sh_reconstruct::{Level, MAX_NODE_SCALE, stored_node_prefix_sum};
use postretro_level_format::sh_volume::OctahedralShVolumeSection;

/// Low two bits name the brick's storage level (L0/L1/L2).
pub(super) const SH_INDIRECTION_LEVEL_MASK: u32 = 0x0000_0003;
/// A nonzero word is valid only when this bit is set.
pub(super) const SH_INDIRECTION_VALID_BIT: u32 = 0x0000_0004;
/// Two bits carry the node scale (0..=3).
pub(super) const SH_INDIRECTION_SCALE_MASK: u32 = 0x0000_0018;
pub(super) const SH_INDIRECTION_SCALE_SHIFT: u32 = 3;
/// Stored-atlas slots occupy the remaining high bits.
pub(super) const SH_INDIRECTION_SLOT_SHIFT: u32 = 5;
pub(super) const SH_INDIRECTION_SLOT_BITS: u32 = u32::BITS - SH_INDIRECTION_SLOT_SHIFT;
pub(super) const SH_INDIRECTION_MAX_SLOT: u32 = u32::MAX >> SH_INDIRECTION_SLOT_SHIFT;

/// The all-zero word is the sole invalid/sentinel representation.
pub(super) const INVALID_PROBE_INDIRECTION: u32 = 0;

/// Canonical decode helper appended to all WGSL consumers by the sampler task.
/// It declares no resources, so callers keep ownership of their bindings.
#[cfg_attr(not(test), allow(dead_code))]
pub(super) const WGSL_DECODE_HELPER: &str = include_str!("../shaders/sh_indirection.wgsl");

/// Decode a word for CPU assertions and diagnostics. Invalid words have no
/// level or slot; consumers must test `valid` before using either field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(not(test), allow(dead_code))]
pub(super) struct ProbeIndirectionWord {
    pub(super) valid: bool,
    pub(super) level: u32,
    pub(super) scale: u32,
    pub(super) slot: u32,
}

#[cfg_attr(not(test), allow(dead_code))]
pub(super) fn decode_probe_indirection_word(word: u32) -> ProbeIndirectionWord {
    ProbeIndirectionWord {
        valid: word & SH_INDIRECTION_VALID_BIT != 0,
        level: word & SH_INDIRECTION_LEVEL_MASK,
        scale: (word & SH_INDIRECTION_SCALE_MASK) >> SH_INDIRECTION_SCALE_SHIFT,
        slot: word >> SH_INDIRECTION_SLOT_SHIFT,
    }
}

fn encode_probe_indirection_word(level: Level, scale: u8, slot: u32) -> u32 {
    assert!(
        scale <= MAX_NODE_SCALE,
        "SH node scale {scale} exceeds the {MAX_NODE_SCALE} runtime indirection limit",
    );
    assert!(
        slot <= SH_INDIRECTION_MAX_SLOT,
        "SH stored-atlas slot {slot} exceeds the {}-bit probe-indirection field",
        SH_INDIRECTION_SLOT_BITS,
    );
    (slot << SH_INDIRECTION_SLOT_SHIFT)
        | SH_INDIRECTION_VALID_BIT
        | (u32::from(scale) << SH_INDIRECTION_SCALE_SHIFT)
        | (u32::from(level.to_u8()) & SH_INDIRECTION_LEVEL_MASK)
}

/// Derive one word per dense grid probe from id-34 metadata and its brick-major
/// stored-tile prefix sum. This is the only builder: the indirect compose,
/// direct compose, animated-direct compose, and depth-moment B/A payload all
/// receive this exact returned array.
pub(super) fn build_probe_indirection_words(
    sh_section: Option<&OctahedralShVolumeSection>,
) -> Vec<u32> {
    let Some(section) = sh_section else {
        return vec![INVALID_PROBE_INDIRECTION];
    };

    let grid = section.grid_dimensions;
    let probe_count = section.total_probes();
    debug_assert_eq!(section.probes.len(), probe_count);
    if probe_count == 0 {
        return vec![INVALID_PROBE_INDIRECTION];
    }

    let affinity_dims = grid.map(|axis| axis.div_ceil(u32::from(AFFINITY_FACTOR)));
    let brick_count =
        (affinity_dims[0] as usize) * (affinity_dims[1] as usize) * (affinity_dims[2] as usize);
    let mut brick_levels = Vec::with_capacity(brick_count);
    let mut brick_scales = Vec::with_capacity(brick_count);
    for brick_z in 0..affinity_dims[2] {
        for brick_y in 0..affinity_dims[1] {
            for brick_x in 0..affinity_dims[0] {
                let probe_index = brick_x as usize * AFFINITY_FACTOR as usize
                    + brick_y as usize * AFFINITY_FACTOR as usize * grid[0] as usize
                    + brick_z as usize
                        * AFFINITY_FACTOR as usize
                        * grid[0] as usize
                        * grid[1] as usize;
                let level = Level::from_u8(section.probes[probe_index].density_level)
                    .expect("id-34 metadata was validated before renderer resource creation");
                brick_levels.push(level);
                brick_scales.push(section.probes[probe_index].node_scale);
            }
        }
    }
    let validity: Vec<bool> = section
        .probes
        .iter()
        .map(|probe| probe.validity != 0)
        .collect();
    let prefix = stored_node_prefix_sum(grid, &brick_levels, &brick_scales, &validity)
        .expect("id-34 metadata was validated before renderer resource creation");

    let mut words = vec![INVALID_PROBE_INDIRECTION; probe_count];
    let factor = AFFINITY_FACTOR as usize;
    for brick_z in 0..affinity_dims[2] as usize {
        for brick_y in 0..affinity_dims[1] as usize {
            for brick_x in 0..affinity_dims[0] as usize {
                let brick_index = brick_x
                    + brick_y * affinity_dims[0] as usize
                    + brick_z * affinity_dims[0] as usize * affinity_dims[1] as usize;
                let level = brick_levels[brick_index];
                let scale = brick_scales[brick_index];
                let node_edge = 1usize << scale;
                let node_origin = [
                    brick_x / node_edge * node_edge,
                    brick_y / node_edge * node_edge,
                    brick_z / node_edge * node_edge,
                ];
                let node_origin_index = node_origin[0]
                    + node_origin[1] * affinity_dims[0] as usize
                    + node_origin[2] * affinity_dims[0] as usize * affinity_dims[1] as usize;
                let range = prefix.bricks[node_origin_index];
                let mut l0_slot_offset = 0u32;
                for local_z in 0..factor {
                    for local_y in 0..factor {
                        for local_x in 0..factor {
                            let x = brick_x * factor + local_x;
                            let y = brick_y * factor + local_y;
                            let z = brick_z * factor + local_z;
                            if x >= grid[0] as usize
                                || y >= grid[1] as usize
                                || z >= grid[2] as usize
                            {
                                continue;
                            }
                            let probe_index =
                                x + y * grid[0] as usize + z * grid[0] as usize * grid[1] as usize;
                            if !validity[probe_index] {
                                continue;
                            }
                            let slot = match level {
                                Level::L0 => {
                                    let slot = range.base_slot + l0_slot_offset;
                                    l0_slot_offset += 1;
                                    slot
                                }
                                Level::L1 | Level::L2 => range.base_slot,
                            };
                            words[probe_index] = encode_probe_indirection_word(level, scale, slot);
                        }
                    }
                }
                debug_assert!(
                    level != Level::L0
                        || l0_slot_offset == prefix.bricks[brick_index].stored_tile_count,
                    "the L0 stored-slot prefix must exactly cover valid probes",
                );
            }
        }
    }
    words
}

#[cfg(test)]
fn is_node_origin_writer(brick: [u32; 3], scale: u32) -> bool {
    let edge = 1u32 << scale;
    brick.iter().all(|axis| axis % edge == 0)
}

#[cfg(test)]
fn l1_node_writer_slot(brick: [u32; 3], local_probe: u32, scale: u32) -> Option<u32> {
    if !is_node_origin_writer(brick, scale) {
        return None;
    }
    let local = [local_probe % 4, (local_probe / 4) % 4, local_probe / 16];
    if local.into_iter().any(|axis| axis != 0 && axis != 3) {
        return None;
    }
    Some(local[0] / 3 + local[1] / 3 * 2 + local[2] / 3 * 4)
}

#[cfg(test)]
mod tests {
    use super::*;
    use postretro_level_format::lightmap::IRRADIANCE_FORMAT_BC6H;
    use postretro_level_format::octahedral::{
        DEFAULT_IRRADIANCE_TILE_BORDER, DEFAULT_IRRADIANCE_TILE_DIMENSION,
        irradiance_atlas_array_layout,
    };
    use postretro_level_format::sh_volume::{OCTAHEDRAL_PROBE_STRIDE, OctahedralShProbe};

    fn fixture() -> OctahedralShVolumeSection {
        let grid = [16, 4, 4];
        let layout =
            irradiance_atlas_array_layout([73, 1, 1], DEFAULT_IRRADIANCE_TILE_DIMENSION, 8192)
                .unwrap();
        let mut probes = vec![
            OctahedralShProbe {
                validity: 1,
                ..Default::default()
            };
            16 * 4 * 4
        ];
        for z in 0..4 {
            for y in 0..4 {
                for x in 0..16 {
                    let index = x + y * 16 + z * 16 * 4;
                    probes[index].density_level = (x / 4) as u8;
                    if x >= 12 {
                        probes[index].validity = 0;
                        probes[index].density_level = 2;
                    }
                }
            }
        }
        OctahedralShVolumeSection {
            grid_origin: [0.0; 3],
            cell_size: [1.0; 3],
            grid_dimensions: grid,
            probe_stride: OCTAHEDRAL_PROBE_STRIDE,
            tile_dimension: DEFAULT_IRRADIANCE_TILE_DIMENSION,
            tile_border: DEFAULT_IRRADIANCE_TILE_BORDER,
            atlas_dimensions: [layout.atlas_width, layout.atlas_height],
            layer_count: layout.layer_count,
            tiles_per_layer: layout.tiles_per_layer,
            atlas_tiles_per_row: layout.atlas_tiles_per_row,
            probes,
            irradiance_format: IRRADIANCE_FORMAT_BC6H,
            compact_atlas: vec![
                0;
                (layout.layer_count
                    * layout.atlas_width.div_ceil(4)
                    * layout.atlas_height.div_ceil(4)
                    * 16) as usize
            ],
            animation_descriptors: Vec::new(),
            slot_for_map_light: Vec::new(),
        }
    }

    fn scaled_l2_fixture() -> OctahedralShVolumeSection {
        let grid = [8, 8, 8];
        let layout =
            irradiance_atlas_array_layout([1, 1, 1], DEFAULT_IRRADIANCE_TILE_DIMENSION, 8192)
                .unwrap();
        OctahedralShVolumeSection {
            grid_origin: [0.0; 3],
            cell_size: [1.0; 3],
            grid_dimensions: grid,
            probe_stride: OCTAHEDRAL_PROBE_STRIDE,
            tile_dimension: DEFAULT_IRRADIANCE_TILE_DIMENSION,
            tile_border: DEFAULT_IRRADIANCE_TILE_BORDER,
            atlas_dimensions: [layout.atlas_width, layout.atlas_height],
            layer_count: layout.layer_count,
            tiles_per_layer: layout.tiles_per_layer,
            atlas_tiles_per_row: layout.atlas_tiles_per_row,
            probes: vec![
                OctahedralShProbe {
                    validity: 1,
                    mean_distance: 0x1234,
                    mean_sq_distance: 0xabcd,
                    density_level: Level::L2.to_u8(),
                    node_scale: 1,
                };
                8 * 8 * 8
            ],
            irradiance_format: IRRADIANCE_FORMAT_BC6H,
            compact_atlas: vec![
                0;
                (layout.layer_count
                    * layout.atlas_width.div_ceil(4)
                    * layout.atlas_height.div_ceil(4)
                    * 16) as usize
            ],
            animation_descriptors: Vec::new(),
            slot_for_map_light: Vec::new(),
        }
    }

    #[test]
    fn builder_maps_levels_slots_and_empty_bricks_from_metadata() {
        let words = build_probe_indirection_words(Some(&fixture()));
        assert_eq!(words.len(), 16 * 4 * 4);

        let l0_first = decode_probe_indirection_word(words[0]);
        let l0_last = decode_probe_indirection_word(words[3 + 3 * 16 + 3 * 16 * 4]);
        assert_eq!(
            l0_first,
            ProbeIndirectionWord {
                valid: true,
                level: 0,
                scale: 0,
                slot: 0
            }
        );
        assert_eq!(
            l0_last,
            ProbeIndirectionWord {
                valid: true,
                level: 0,
                scale: 0,
                slot: 63
            }
        );

        let l1_a = decode_probe_indirection_word(words[4]);
        let l1_b = decode_probe_indirection_word(words[7 + 2 * 16 + 16 * 4]);
        assert_eq!(
            l1_a,
            ProbeIndirectionWord {
                valid: true,
                level: 1,
                scale: 0,
                slot: 64
            }
        );
        assert_eq!(l1_b, l1_a);

        let l2_a = decode_probe_indirection_word(words[8]);
        let l2_b = decode_probe_indirection_word(words[11 + 16 + 2 * 16 * 4]);
        assert_eq!(
            l2_a,
            ProbeIndirectionWord {
                valid: true,
                level: 2,
                scale: 0,
                slot: 72
            }
        );
        assert_eq!(l2_b, l2_a);

        assert_eq!(words[12], INVALID_PROBE_INDIRECTION);
        assert!(!decode_probe_indirection_word(words[12]).valid);
    }

    #[test]
    fn invalid_and_missing_sections_use_the_all_zero_sentinel() {
        assert_eq!(
            build_probe_indirection_words(None),
            vec![INVALID_PROBE_INDIRECTION]
        );
        assert_eq!(
            decode_probe_indirection_word(INVALID_PROBE_INDIRECTION),
            ProbeIndirectionWord {
                valid: false,
                level: 0,
                scale: 0,
                slot: 0,
            }
        );
    }

    #[test]
    fn serialized_scale_one_l2_fixture_builds_runtime_words_and_moments() {
        let encoded = scaled_l2_fixture().to_bytes();
        let section = OctahedralShVolumeSection::from_bytes(&encoded)
            .expect("the scale-1 fixture must cross the wire/runtime seam");
        let words = build_probe_indirection_words(Some(&section));
        assert_eq!(words.len(), 8 * 8 * 8);
        for &word in &words {
            assert_eq!(
                decode_probe_indirection_word(word),
                ProbeIndirectionWord {
                    valid: true,
                    level: 2,
                    scale: 1,
                    slot: 0,
                }
            );
        }
        let packed = crate::render::sh_volume::pack_probe_depth_moments(
            &section.probes,
            section.grid_dimensions,
            &words,
            &postretro_render_cpu::sh_depth_tiles::ProbeDepthTileReferences::default(),
        );
        for texel in packed.as_chunks::<4>().0 {
            assert_eq!(&texel[..2], &[0x1234, 0xabcd]);
        }
    }

    #[test]
    fn one_brick_elects_the_l2_node_writer_at_every_scale() {
        for scale in 1..=3 {
            let edge = 1u32 << scale;
            let writers = (0..edge)
                .flat_map(|z| (0..edge).flat_map(move |y| (0..edge).map(move |x| [x, y, z])))
                .filter(|&brick| is_node_origin_writer(brick, scale))
                .collect::<Vec<_>>();
            assert_eq!(writers, vec![[0, 0, 0]]);
        }
    }

    #[test]
    fn one_brick_elects_each_l1_node_corner_writer_at_every_scale() {
        for scale in 1..=3 {
            let edge = 1u32 << scale;
            let mut writers = (0..edge)
                .flat_map(|z| (0..edge).flat_map(move |y| (0..edge).map(move |x| [x, y, z])))
                .flat_map(|brick| {
                    (0..64).filter_map(move |local| {
                        l1_node_writer_slot(brick, local, scale).map(|slot| (brick, local, slot))
                    })
                })
                .collect::<Vec<_>>();
            writers.sort_by_key(|&(_, _, slot)| slot);
            assert_eq!(writers.len(), 8);
            assert_eq!(
                writers.iter().map(|&(_, _, slot)| slot).collect::<Vec<_>>(),
                (0..8).collect::<Vec<_>>(),
            );
            assert!(writers.iter().all(|&(brick, _, _)| brick == [0, 0, 0]));
        }
    }

    #[test]
    fn wgsl_decode_constants_match_the_rust_contract() {
        const { assert!(SH_INDIRECTION_SLOT_BITS >= 27) };
        for (name, value) in [
            ("SH_INDIRECTION_LEVEL_MASK", SH_INDIRECTION_LEVEL_MASK),
            ("SH_INDIRECTION_VALID_BIT", SH_INDIRECTION_VALID_BIT),
            ("SH_INDIRECTION_SCALE_MASK", SH_INDIRECTION_SCALE_MASK),
            ("SH_INDIRECTION_SCALE_SHIFT", SH_INDIRECTION_SCALE_SHIFT),
            ("SH_INDIRECTION_SLOT_SHIFT", SH_INDIRECTION_SLOT_SHIFT),
        ] {
            let literal = format!("const {name}: u32 = 0x{value:08x}u");
            assert!(
                WGSL_DECODE_HELPER.contains(&literal),
                "missing WGSL constant {literal}"
            );
        }
        naga::front::wgsl::parse_str(WGSL_DECODE_HELPER)
            .expect("the canonical SH indirection decode helper must remain valid WGSL");
    }

    #[test]
    fn compose_carriers_share_one_word_array_and_moments_pack_the_same_words() {
        let section = fixture();
        let words = build_probe_indirection_words(Some(&section));
        use crate::render::sh_allocation::{ShAllocationKind, probe_indirection_storage_payload};

        let indirect_carrier = probe_indirection_storage_payload(
            ShAllocationKind::IndirectComposeProbeIndirection,
            &words,
        )
        .contents;
        let direct_carrier = probe_indirection_storage_payload(
            ShAllocationKind::DirectComposeProbeIndirection,
            &words,
        )
        .contents;
        let animated_direct_carrier = probe_indirection_storage_payload(
            ShAllocationKind::AnimatedDirectComposeProbeIndirection,
            &words,
        )
        .contents;
        assert_eq!(indirect_carrier, direct_carrier);
        assert_eq!(direct_carrier, animated_direct_carrier);

        let packed = crate::render::sh_volume::pack_probe_depth_moments(
            &section.probes,
            section.grid_dimensions,
            &words,
            &postretro_render_cpu::sh_depth_tiles::ProbeDepthTileReferences::default(),
        );
        for (probe, &word) in words.iter().enumerate() {
            let packed_word =
                u32::from(packed[probe * 4 + 2]) | (u32::from(packed[probe * 4 + 3]) << 16);
            assert_eq!(packed_word, word, "probe {probe} moment B/A word diverged");
        }
    }
}

#[cfg(test)]
#[path = "sh_merged_lookup_tests.rs"]
mod sh_merged_lookup_tests;
