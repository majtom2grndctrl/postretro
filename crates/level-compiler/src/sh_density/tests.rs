use super::*;
use log::Level as LogLevel;
use postretro_level_format::animated_direct_sh_delta_volumes::AnimatedDirectShDeltaVolumesSection;
use postretro_level_format::delta_sh_volumes::DeltaShVolumesSection;
use postretro_level_format::direct_sh_delta_volumes::DirectShDeltaVolumesSection;
use postretro_level_format::lightmap::IRRADIANCE_FORMAT_RGBA16F;
use postretro_level_format::octahedral::{
    DEFAULT_IRRADIANCE_TILE_BORDER, irradiance_atlas_array_layout,
};
use postretro_level_format::sh_volume::{OCTAHEDRAL_PROBE_STRIDE, OctahedralShProbe};
use postretro_test_log_capture::LogCapture;

const TILE_DIMENSION: u32 = 6;

fn raw_indirect(dimensions: [u32; 3], valid: impl Fn(usize) -> bool) -> OctahedralShVolumeSection {
    let total = checked_probe_count(dimensions).unwrap();
    let probes: Vec<_> = (0..total)
        .map(|index| OctahedralShProbe {
            validity: u8::from(valid(index)),
            ..Default::default()
        })
        .collect();
    let valid_count = probes.iter().filter(|probe| probe.validity != 0).count() as u32;
    let layout = irradiance_atlas_array_layout([valid_count, 1, 1], TILE_DIMENSION, 8192).unwrap();
    let mut atlas = vec![
        OctahedralAtlasTexel::default();
        layout.layer_count as usize
            * layout.atlas_width as usize
            * layout.atlas_height as usize
    ];
    let mut rank = 0usize;
    for (probe, metadata) in probes.iter().enumerate() {
        if metadata.validity == 0 {
            continue;
        }
        let value = f32_to_f16_bits(probe as f32);
        let [layer, tx, ty] = irradiance_array_tile_location(
            rank,
            layout.tiles_per_layer,
            layout.atlas_tiles_per_row,
        );
        for y in 0..TILE_DIMENSION as usize {
            for x in 0..TILE_DIMENSION as usize {
                let destination =
                    layer as usize * layout.atlas_width as usize * layout.atlas_height as usize
                        + (ty as usize * TILE_DIMENSION as usize + y) * layout.atlas_width as usize
                        + tx as usize * TILE_DIMENSION as usize
                        + x;
                atlas[destination] = OctahedralAtlasTexel {
                    rgba: [value, value, value, f32_to_f16_bits(1.0)],
                };
            }
        }
        rank += 1;
    }
    let mut bytes = Vec::new();
    for texel in atlas {
        for channel in texel.rgba {
            bytes.extend_from_slice(&channel.to_le_bytes());
        }
    }
    OctahedralShVolumeSection {
        grid_origin: [0.0; 3],
        cell_size: [1.0; 3],
        grid_dimensions: dimensions,
        probe_stride: OCTAHEDRAL_PROBE_STRIDE,
        tile_dimension: TILE_DIMENSION,
        tile_border: DEFAULT_IRRADIANCE_TILE_BORDER,
        atlas_dimensions: [layout.atlas_width, layout.atlas_height],
        layer_count: layout.layer_count,
        tiles_per_layer: layout.tiles_per_layer,
        atlas_tiles_per_row: layout.atlas_tiles_per_row,
        probes,
        irradiance_format: IRRADIANCE_FORMAT_RGBA16F,
        compact_atlas: bytes,
        animation_descriptors: Vec::new(),
        slot_for_map_light: Vec::new(),
    }
}

fn slot_value(section: &OctahedralShVolumeSection, slot: usize) -> f32 {
    let [layer, tx, ty] =
        irradiance_array_tile_location(slot, section.tiles_per_layer, section.atlas_tiles_per_row);
    let texel = layer as usize
        * section.atlas_dimensions[0] as usize
        * section.atlas_dimensions[1] as usize
        + ty as usize * TILE_DIMENSION as usize * section.atlas_dimensions[0] as usize
        + tx as usize * TILE_DIMENSION as usize;
    let byte = texel * 8;
    f16_bits_to_f32(u16::from_le_bytes([
        section.compact_atlas[byte],
        section.compact_atlas[byte + 1],
    ]))
}

fn raw_direct_from_indirect(section: &OctahedralShVolumeSection) -> DirectShVolumeSection {
    DirectShVolumeSection {
        grid_origin: section.grid_origin,
        cell_size: section.cell_size,
        grid_dimensions: section.grid_dimensions,
        tile_dimension: section.tile_dimension,
        tile_border: section.tile_border,
        atlas_dimensions: section.atlas_dimensions,
        layer_count: section.layer_count,
        tiles_per_layer: section.tiles_per_layer,
        atlas_tiles_per_row: section.atlas_tiles_per_row,
        irradiance_format: section.irradiance_format,
        atlas: section.compact_atlas.clone(),
    }
}

fn direct_slot_value(section: &DirectShVolumeSection, slot: usize) -> f32 {
    let [layer, tx, ty] =
        irradiance_array_tile_location(slot, section.tiles_per_layer, section.atlas_tiles_per_row);
    let texel = layer as usize
        * section.atlas_dimensions[0] as usize
        * section.atlas_dimensions[1] as usize
        + ty as usize * TILE_DIMENSION as usize * section.atlas_dimensions[0] as usize
        + tx as usize * TILE_DIMENSION as usize;
    let byte = texel * 8;
    f16_bits_to_f32(u16::from_le_bytes([
        section.atlas[byte],
        section.atlas[byte + 1],
    ]))
}

fn indirect_delta(levels: &[u8], entries: &[bool]) -> DeltaShVolumesSection {
    DeltaShVolumesSection {
        affinity_factor: 4,
        affinity_dims: [levels.len() as u32, 1, 1],
        tile_dimension: TILE_DIMENSION,
        tile_border: DEFAULT_IRRADIANCE_TILE_BORDER,
        animation_descriptor_indices: vec![0],
        valid_probe_masks: vec![u64::MAX; levels.len()],
        cell_levels: levels.to_vec(),
        affinity_offsets: entries
            .iter()
            .scan(0u32, |offset, &entry| {
                let current = *offset;
                *offset += u32::from(entry);
                Some(current)
            })
            .chain(std::iter::once(
                entries.iter().filter(|&&entry| entry).count() as u32,
            ))
            .collect(),
        affinity_lights: vec![0; entries.iter().filter(|&&entry| entry).count()],
        delta_subblocks: Vec::new(),
    }
}

fn direct_delta(levels: &[u8], entries: &[bool]) -> DirectShDeltaVolumesSection {
    DirectShDeltaVolumesSection {
        affinity_factor: 4,
        affinity_dims: [levels.len() as u32, 1, 1],
        tile_dimension: TILE_DIMENSION,
        tile_border: DEFAULT_IRRADIANCE_TILE_BORDER,
        valid_probe_masks: vec![u64::MAX; levels.len()],
        cell_levels: levels.to_vec(),
        affinity_offsets: entries
            .iter()
            .scan(0u32, |offset, &entry| {
                let current = *offset;
                *offset += u32::from(entry);
                Some(current)
            })
            .chain(std::iter::once(
                entries.iter().filter(|&&entry| entry).count() as u32,
            ))
            .collect(),
        affinity_lights: vec![0; entries.iter().filter(|&&entry| entry).count()],
        delta_subblocks: Vec::new(),
    }
}

fn animated_direct_delta(levels: &[u8], entries: &[bool]) -> AnimatedDirectShDeltaVolumesSection {
    AnimatedDirectShDeltaVolumesSection {
        affinity_factor: 4,
        affinity_dims: [levels.len() as u32, 1, 1],
        tile_dimension: TILE_DIMENSION,
        tile_border: DEFAULT_IRRADIANCE_TILE_BORDER,
        animation_descriptor_indices: vec![0],
        valid_probe_masks: vec![u64::MAX; levels.len()],
        cell_levels: levels.to_vec(),
        affinity_offsets: entries
            .iter()
            .scan(0u32, |offset, &entry| {
                let current = *offset;
                *offset += u32::from(entry);
                Some(current)
            })
            .chain(std::iter::once(
                entries.iter().filter(|&&entry| entry).count() as u32,
            ))
            .collect(),
        affinity_lights: vec![0; entries.iter().filter(|&&entry| entry).count()],
        delta_subblocks: Vec::new(),
    }
}

#[test]
fn stored_set_packing_matches_each_level_on_a_constructed_brick() {
    for (level, expected_slots) in [(Level::L0, 64), (Level::L1, 8), (Level::L2, 1)] {
        let raw = raw_indirect([4, 4, 4], |_| true);
        let (packed, stats) = pack_indirect_section(raw, Some(level)).unwrap();
        assert_eq!(stats.stored_tiles, expected_slots);
        assert_eq!(
            packed
                .probes
                .iter()
                .map(|probe| probe.density_level)
                .collect::<Vec<_>>(),
            vec![level.to_u8(); 64]
        );
        for (slot, stored) in stored_tile_set(level, u64::MAX).into_iter().enumerate() {
            let expected = match stored {
                StoredTile::Probe(local) => local as f32,
                StoredTile::BrickMean => 31.5,
            };
            assert_eq!(slot_value(&packed, slot), expected);
        }
    }
}

#[test]
fn l0_packing_is_brick_major_across_adjacent_bricks() {
    let raw = raw_indirect([8, 4, 4], |_| true);
    let (packed, stats) = pack_indirect_section(raw, None).unwrap();

    assert_eq!(stats.stored_tiles, 128);
    assert_eq!(slot_value(&packed, 0), 0.0);
    assert_eq!(slot_value(&packed, 63), 123.0);
    assert_eq!(slot_value(&packed, 64), 4.0);
    assert_eq!(slot_value(&packed, 127), 127.0);
}

#[test]
fn scale_zero_node_path_is_byte_identical_to_brick_path() {
    let raw = raw_indirect([8, 4, 4], |probe| probe % 5 != 0);
    let (brick_path, brick_stats) = pack_indirect_section(raw.clone(), None).unwrap();
    let levels = vec![Level::L0; 2];
    let scales = vec![0; 2];
    let (node_path, node_stats) = pack_indirect_section_with_levels(raw, &levels, &scales).unwrap();

    assert_eq!(node_path, brick_path);
    assert_eq!(node_stats, brick_stats);
    assert!(node_path.probes.iter().all(|probe| probe.node_scale == 0));
    assert_eq!(
        node_path.try_to_bytes().unwrap(),
        brick_path.try_to_bytes().unwrap(),
        "the v11 scale byte occupies the old zero-reserved byte"
    );
}

#[test]
fn l2_packing_synthesizes_the_mean_over_valid_tiles() {
    let raw = raw_indirect([4, 4, 4], |probe| probe != 0);
    let (packed, _) = pack_indirect_section(raw, Some(Level::L2)).unwrap();
    assert!((slot_value(&packed, 0) - 32.0).abs() < 0.01);
}

#[test]
fn l1_packing_reserves_an_invalid_corner_as_a_zero_tile() {
    let raw = raw_indirect([4, 4, 4], |probe| probe != 0);
    let (packed, stats) = pack_indirect_section(raw, Some(Level::L1)).unwrap();
    assert_eq!(stats.stored_tiles, 8);
    assert_eq!(slot_value(&packed, 0), 0.0);
    assert_eq!(slot_value(&packed, 1), 3.0);
}

#[test]
fn scaled_nodes_pack_one_shared_l1_or_l2_basis() {
    let levels = vec![Level::L1; 8];
    let scales = vec![1; 8];
    let (l1, stats) =
        pack_indirect_section_with_levels(raw_indirect([8, 8, 8], |_| true), &levels, &scales)
            .unwrap();
    assert_eq!(stats.stored_tiles, 8);
    assert_eq!(stats.node_histogram[1], [0, 1, 0]);
    assert_eq!(
        (0..8).map(|slot| slot_value(&l1, slot)).collect::<Vec<_>>(),
        vec![0.0, 7.0, 56.0, 63.0, 448.0, 455.0, 504.0, 511.0]
    );
    assert!(l1.probes.iter().all(|probe| probe.node_scale == 1));

    let levels = vec![Level::L2; 8];
    let (l2, stats) =
        pack_indirect_section_with_levels(raw_indirect([8, 8, 8], |_| true), &levels, &scales)
            .unwrap();
    assert_eq!(stats.stored_tiles, 1);
    assert!((slot_value(&l2, 0) - 255.5).abs() < 0.1);

    let raw_direct = raw_direct_from_indirect(&raw_indirect([8, 8, 8], |_| true));
    let direct = pack_direct_section(raw_direct, &l2).unwrap();
    assert_eq!(direct.atlas_dimensions, l2.atlas_dimensions);
    assert_eq!(direct.layer_count, l2.layer_count);
    assert!((direct_slot_value(&direct, 0) - 255.5).abs() < 0.1);
    let decoded_l2 = OctahedralShVolumeSection::from_bytes(&l2.try_to_bytes().unwrap()).unwrap();
    let decoded_direct =
        DirectShVolumeSection::from_bytes(&direct.try_to_bytes().unwrap()).unwrap();
    assert_eq!(decoded_l2, l2);
    assert_eq!(decoded_direct, direct);
}

#[test]
fn forced_scale_three_merges_only_a_full_ceiling_free_node() {
    let base = raw_indirect([32, 32, 32], |_| true);
    let mut levels = vec![Level::L2; 8 * 8 * 8];
    let forced =
        apply_forced_scale_constraints(&mut levels, &base, DeltaSectionsRef::default(), &[], 3)
            .unwrap();
    assert!(forced.scales.iter().all(|&scale| scale == 3));
    assert_eq!(forced.blocks.delta, 0);
    assert_eq!(forced.blocks.partial, 0);
    assert_eq!(forced.blocks.protection, 0);
}

#[test]
fn forced_scale_keeps_delta_protection_and_partial_bricks_at_zero() {
    let base = raw_indirect([21, 8, 8], |_| true);
    let affinity = [6, 2, 2];
    let mut direct = direct_delta(&[Level::L2.to_u8(); 24], &[false; 24]);
    direct.affinity_dims = affinity;
    direct.affinity_offsets = std::iter::once(0)
        .chain(std::iter::repeat_n(1, 24))
        .collect();
    direct.affinity_lights = vec![0];
    let mut levels = vec![Level::L2; 24];
    let forced = apply_forced_scale_constraints(
        &mut levels,
        &base,
        DeltaSectionsRef {
            direct: Some(&direct),
            ..Default::default()
        },
        &[[8.1, 0.1, 0.1, 8.2, 0.2, 0.2]],
        1,
    )
    .unwrap();
    assert_eq!(forced.scales[0], 0, "id 41 member must remain scale zero");
    assert_eq!(
        forced.scales[2], 0,
        "protected member must remain scale zero"
    );
    assert!(forced.scales.iter().enumerate().all(|(brick, &scale)| {
        let x = brick % affinity[0] as usize;
        x < 4 || scale == 0
    }));
    assert!(forced.blocks.delta > 0);
    assert!(forced.blocks.protection > 0);
    assert!(forced.blocks.partial > 0);
}

#[test]
fn forced_scale_keeps_center_only_valid_l1_bricks_separate() {
    // Regression: every 4^3 child has a valid local corner, but the 8^3
    // node has no valid node-outer corner and cannot represent scaled L1.
    let base = raw_indirect([8, 8, 8], |probe| {
        let x = probe % 8;
        let y = (probe / 8) % 8;
        let z = probe / 64;
        [x, y, z].into_iter().all(|axis| axis == 3 || axis == 4)
    });
    let mut levels = vec![Level::L1; 8];
    let forced =
        apply_forced_scale_constraints(&mut levels, &base, DeltaSectionsRef::default(), &[], 1)
            .unwrap();

    assert_eq!(levels, vec![Level::L1; 8]);
    assert_eq!(forced.scales, vec![0; 8]);
    assert_eq!(forced.blocks.gate, 1);
}

#[test]
fn compact_hierarchy_truth_preserves_exact_node_gate_results() {
    let dimensions = [8, 8, 8];
    let texels = 3;
    let mut heap_truth = Vec::with_capacity(8 * 8 * 8);
    let mut compact_values = Vec::with_capacity(8 * 8 * 8 * texels);
    for probe in 0..8 * 8 * 8 {
        let tile = vec![
            Vec3::new(probe as f32, 1.0, 2.0),
            Vec3::new(3.0, probe as f32 * 0.5, 4.0),
            Vec3::new(5.0, 6.0, probe as f32 * 0.25),
        ];
        compact_values.extend_from_slice(&tile);
        heap_truth.push(Some(tile));
    }
    let compact_truth = CompactHierarchyTruth {
        valid_rank: (0_i64..8 * 8 * 8).collect(),
        texels,
        values: compact_values,
    };
    let params = CoarsenParams::default();

    for level in [Level::L1, Level::L2] {
        let heap = evaluate_hierarchy_node(
            &heap_truth,
            dimensions,
            [0, 0, 0],
            1,
            level,
            texels,
            1.0e-6,
            &params,
        );
        let compact = evaluate_hierarchy_node(
            &compact_truth,
            dimensions,
            [0, 0, 0],
            1,
            level,
            texels,
            1.0e-6,
            &params,
        );
        assert_eq!(compact.passes, heap.passes);
        assert_eq!(compact.darkness_bypass, heap.darkness_bypass);
        assert!((compact.rel_p95 - heap.rel_p95).abs() < f32::EPSILON);
        assert!((compact.rel_max - heap.rel_max).abs() < f32::EPSILON);
    }
}

#[test]
fn summary_reports_node_histogram_and_scale_zero_pin_attribution() {
    let capture = LogCapture::start();
    let stats = DensityPackStats {
        brick_levels: [5, 6, 7],
        node_histogram: [[1, 2, 3], [0, 4, 5], [0; 3], [0; 3]],
        stored_tiles: 42,
    };
    let classification = DensityClassification {
        delta_pins: [8, 9, 10, 7],
        protection_pins: 11,
        hierarchy_blocks: crate::sh_hierarchy::BlockCounts {
            delta: 12,
            protection: 13,
            partial: 14,
            member_shape: 15,
            gate: 16,
        },
        ..Default::default()
    };
    log_density_summary(stats, &classification, 100, Some(200), 2);

    capture.assert_logged_once(LogLevel::Info, "nodes scale 0: L0/L1/L2 1/2/3");
    capture.assert_logged_once(LogLevel::Info, "nodes scale 1: L0/L1/L2 0/4/5");
    capture.assert_logged_once(
        LogLevel::Info,
        "delta pins id27/id41/id45/id57 8/9/10/7, protection pins 11",
    );
    capture.assert_logged_once(
        LogLevel::Info,
        "hierarchy pins: delta 12, protection 13, partial 14, shape 15, gate 16",
    );
}

#[test]
fn forced_level_keeps_partial_edge_bricks_at_l0() {
    let validity = vec![true; 5 * 4 * 4];
    let levels = force_levels([5, 4, 4], &validity, Some(Level::L2)).unwrap();
    assert_eq!(levels, vec![Level::L2, Level::L0]);

    // P20: an L1 request may not produce an unloadable L1 stamp when a
    // full brick has valid interior probes but no valid corner.
    let mut no_corner_validity = vec![false; 4 * 4 * 4];
    no_corner_validity[1] = true;
    assert_eq!(
        force_levels([4, 4, 4], &no_corner_validity, Some(Level::L1)).unwrap(),
        vec![Level::L0]
    );
}

#[test]
fn delta_ceilings_follow_present_entries_and_partial_edges() {
    // AC7: an id-27 L0 entry pins the first base brick, an id-41 L1 entry
    // pins the second, and an id-45 L0 entry can independently pin it too.
    let indirect = indirect_delta(&[Level::L0.to_u8(), Level::L2.to_u8()], &[true, false]);
    let direct = direct_delta(&[Level::L2.to_u8(), Level::L1.to_u8()], &[false, true]);
    let animated = animated_direct_delta(&[Level::L2.to_u8(), Level::L0.to_u8()], &[false, true]);
    let ceilings = storage_level_ceilings(
        [8, 4, 4],
        DeltaSectionsRef {
            indirect: Some(&indirect),
            direct: Some(&direct),
            anim_direct: Some(&animated),
            mover_channel: None,
        },
    )
    .unwrap();
    assert_eq!(ceilings, vec![Level::L0, Level::L0]);

    let no_delta = storage_level_ceilings([8, 4, 4], DeltaSectionsRef::default()).unwrap();
    assert_eq!(no_delta, vec![Level::L2, Level::L2]);
    let partial = storage_level_ceilings([5, 4, 4], DeltaSectionsRef::default()).unwrap();
    assert_eq!(partial, vec![Level::L2, Level::L0]);
}

#[test]
fn optout_uniform_levels_are_all_l0() {
    // The pipeline calls this after worldspawn `_sh_coarsen "0"` short
    // circuits both classifiers, so even a full brick has an L0 stamp.
    assert_eq!(
        uniform_l0_levels([8, 4, 4]).unwrap(),
        vec![Level::L0, Level::L0]
    );
}

#[test]
fn forced_level_respects_protection_and_smooths_the_boundary() {
    let base = raw_indirect([8, 4, 4], |_| true);
    let mut levels = vec![Level::L2, Level::L2];
    apply_forced_level_constraints(
        &mut levels,
        &base,
        &[Level::L2, Level::L2],
        &[[0.1, 0.1, 0.1, 0.2, 0.2, 0.2]],
    )
    .unwrap();
    assert_eq!(levels, vec![Level::L0, Level::L1]);
}

// The mover probe channel's storage caps.
mod mover_channel;
