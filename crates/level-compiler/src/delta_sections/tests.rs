//! The post-bake delta handoff: drop, compaction, coarsened levels, emitted view and cap.
//! See: context/lib/build_pipeline.md §PRL section IDs.

use super::emitted::emitted_reconstruction_error_by_cell;
use super::*;
use log::Level as LogLevel;
use postretro_level_format::animated_direct_sh_delta_volumes::AnimatedDirectShDeltaVolumesSection;
use postretro_level_format::delta_sh_volumes::{
    AFFINITY_FACTOR, DEFAULT_DELTA_PROBE_F16_STRIDE, DELTA_TILE_TEXEL_F16_COUNT, PROBES_PER_CELL,
    valid_probe_mask_payload_f16_count,
};
use postretro_level_format::lightmap::f32_to_f16_bits;
use postretro_level_format::octahedral::{
    DEFAULT_IRRADIANCE_TILE_BORDER, DEFAULT_IRRADIANCE_TILE_DIMENSION,
};
use postretro_level_format::sh_reconstruct::{Tile, reconstruct_l2_tile};
use postretro_level_format::sh_volume::{OctahedralShProbe, OctahedralShVolumeSection};
use postretro_test_log_capture::LogCapture;

use crate::delta_drop_policy::ScriptMutableDescriptorSlots;

const TILE: u32 = DEFAULT_IRRADIANCE_TILE_DIMENSION;
const ENTRY_STRIDE: usize = PROBES_PER_CELL * DEFAULT_DELTA_PROBE_F16_STRIDE;

fn block(rgb: [f32; 3]) -> Vec<u16> {
    let mut payload = Vec::with_capacity(ENTRY_STRIDE);
    for _ in 0..ENTRY_STRIDE / DELTA_TILE_TEXEL_F16_COUNT {
        payload.extend(rgb.map(f32_to_f16_bits));
    }
    payload
}

fn dense_entry(seed: u16) -> Vec<u16> {
    let mut payload = Vec::with_capacity(ENTRY_STRIDE);
    for local_probe in 0..PROBES_PER_CELL {
        payload.extend(std::iter::repeat_n(
            seed.wrapping_add(local_probe as u16),
            DEFAULT_DELTA_PROBE_F16_STRIDE,
        ));
    }
    payload
}

fn base_with_valid_locals(valid_locals: &[usize]) -> OctahedralShVolumeSection {
    let mut base = OctahedralShVolumeSection::placeholder();
    base.grid_dimensions = [4, 4, 4];
    base.probes = vec![OctahedralShProbe::default(); PROBES_PER_CELL];
    for &local in valid_locals {
        base.probes[local].validity = 1;
    }
    base
}

fn base_with_x_cells(valid_locals: &[&[usize]]) -> OctahedralShVolumeSection {
    let cell_count = valid_locals.len();
    let dims = [cell_count * AFFINITY_FACTOR as usize, 4, 4];
    let mut base = OctahedralShVolumeSection::placeholder();
    base.grid_dimensions = [dims[0] as u32, dims[1] as u32, dims[2] as u32];
    base.probes = vec![OctahedralShProbe::default(); dims.iter().product()];
    for (cell_x, locals) in valid_locals.iter().enumerate() {
        for &local in *locals {
            let (local_x, local_y, local_z) =
                postretro_level_format::sh_reconstruct::local_xyz(local);
            let x = cell_x * AFFINITY_FACTOR as usize + local_x;
            let probe = x + local_y * dims[0] + local_z * dims[0] * dims[1];
            base.probes[probe].validity = 1;
        }
    }
    base
}

fn indirect(entries: Vec<u32>, payload: Vec<u16>) -> DeltaShVolumesSection {
    DeltaShVolumesSection {
        affinity_factor: 4,
        affinity_dims: [entries.len() as u32, 1, 1],
        tile_dimension: TILE,
        tile_border: DEFAULT_IRRADIANCE_TILE_BORDER,
        animation_descriptor_indices: vec![0],
        valid_probe_masks: vec![u64::MAX; entries.len()],
        cell_levels: vec![0u8; entries.len()],
        affinity_offsets: (0..=entries.len()).map(|index| index as u32).collect(),
        affinity_lights: entries,
        delta_subblocks: payload,
    }
}

fn direct(entries: Vec<u32>, payload: Vec<u16>) -> DirectShDeltaVolumesSection {
    DirectShDeltaVolumesSection {
        affinity_factor: 4,
        affinity_dims: [entries.len() as u32, 1, 1],
        tile_dimension: TILE,
        tile_border: DEFAULT_IRRADIANCE_TILE_BORDER,
        valid_probe_masks: vec![u64::MAX; entries.len()],
        cell_levels: vec![0u8; entries.len()],
        affinity_offsets: (0..=entries.len()).map(|index| index as u32).collect(),
        affinity_lights: entries,
        delta_subblocks: payload,
    }
}

fn animated_direct(entries: Vec<u32>, payload: Vec<u16>) -> AnimatedDirectShDeltaVolumesSection {
    AnimatedDirectShDeltaVolumesSection {
        affinity_factor: 4,
        affinity_dims: [entries.len() as u32, 1, 1],
        tile_dimension: TILE,
        tile_border: DEFAULT_IRRADIANCE_TILE_BORDER,
        animation_descriptor_indices: vec![0],
        valid_probe_masks: vec![u64::MAX; entries.len()],
        cell_levels: vec![0u8; entries.len()],
        affinity_offsets: (0..=entries.len()).map(|index| index as u32).collect(),
        affinity_lights: entries,
        delta_subblocks: payload,
    }
}

fn empty_indirect() -> DeltaShVolumesSection {
    DeltaShVolumesSection {
        affinity_factor: 4,
        affinity_dims: [0, 0, 0],
        tile_dimension: 6,
        tile_border: 1,
        animation_descriptor_indices: vec![],
        valid_probe_masks: vec![],
        cell_levels: vec![],
        affinity_offsets: vec![0],
        affinity_lights: vec![],
        delta_subblocks: vec![],
    }
}

fn empty_direct() -> DirectShDeltaVolumesSection {
    DirectShDeltaVolumesSection {
        affinity_factor: 4,
        affinity_dims: [0, 0, 0],
        tile_dimension: 6,
        tile_border: 1,
        valid_probe_masks: vec![],
        cell_levels: vec![],
        affinity_offsets: vec![0],
        affinity_lights: vec![],
        delta_subblocks: vec![],
    }
}

fn empty_animated_direct() -> AnimatedDirectShDeltaVolumesSection {
    AnimatedDirectShDeltaVolumesSection {
        affinity_factor: 4,
        affinity_dims: [0, 0, 0],
        tile_dimension: 6,
        tile_border: 1,
        animation_descriptor_indices: vec![],
        valid_probe_masks: vec![],
        cell_levels: vec![],
        affinity_offsets: vec![0],
        affinity_lights: vec![],
        delta_subblocks: vec![],
    }
}

#[test]
fn post_bake_handoff_preserves_sections_and_owns_the_cap() {
    let config = DeltaSectionConfig {
        max_payload_bytes: 123,
    };
    let indirect = empty_indirect();
    let entity_shadow_lights = EntityShadowLightsSection {
        light_indices: vec![2, 7],
    };
    let direct = empty_direct();
    let animated_direct = empty_animated_direct();

    let handoff = PostBakeDeltaSections::new(
        config,
        Some(indirect.clone()),
        Some(entity_shadow_lights.clone()),
        Some(direct.clone()),
        Some(animated_direct.clone()),
    );

    assert_eq!(handoff.config, config);
    assert_eq!(handoff.indirect, Some(indirect));
    assert_eq!(handoff.entity_shadow_lights, Some(entity_shadow_lights));
    assert_eq!(handoff.direct, Some(direct));
    assert_eq!(handoff.animated_direct, Some(animated_direct));
}

#[test]
fn delta_section_config_defaults_to_payload_cap() {
    assert_eq!(
        DeltaSectionConfig::default().max_payload_bytes,
        256 * 1024 * 1024
    );
}

#[test]
fn payload_over_64_mib_warns_without_changing_the_256_mib_cap() {
    let capture = LogCapture::start();
    let payload = DeltaPayloadBytes {
        indirect: 17,
        direct: 29,
        animated_direct: DIAGNOSTIC_MAX_PAYLOAD_BYTES + 1 - 46,
    };

    warn_if_over_authoring_budget(
        payload,
        DIAGNOSTIC_MAX_PAYLOAD_BYTES + 1,
        DEFAULT_MAX_PAYLOAD_BYTES,
    );

    capture.assert_logged_once(
        LogLevel::Warn,
        "SH delta authoring budget warning: id 27 17 bytes",
    );
    capture.assert_logged_once(LogLevel::Warn, "id 41 29 bytes");
    capture.assert_logged_once(LogLevel::Warn, "total 67108865 bytes");
    capture.assert_logged_once(LogLevel::Warn, "production cap");
}

#[test]
fn policy_keeps_id27_empty_but_normalizes_empty_id45_to_absent() {
    let zero = block([0.0; 3]);
    let mut sections = PostBakeDeltaSections::new(
        DeltaSectionConfig::default(),
        Some(indirect(vec![0], zero.clone())),
        None,
        None,
        Some(animated_direct(vec![0], zero)),
    );

    sections
        .apply_exact_zero_drop_policy(&ScriptMutableDescriptorSlots::empty(1))
        .expect("zero payloads fit the default cap");
    sections
        .apply_valid_probe_compaction(&base_with_valid_locals(&[]))
        .expect("compaction must preserve id 45's absent spelling");

    let indirect = sections
        .indirect
        .expect("id 27 preserves its empty spelling");
    assert!(indirect.affinity_lights.is_empty());
    assert_eq!(indirect.affinity_offsets, vec![0, 0]);
    assert!(sections.animated_direct.is_none());
}

#[test]
fn policy_preserves_id41_selection_coverage_and_loader_shape() {
    let zero = block([0.0; 3]);
    let mut sections = PostBakeDeltaSections::new(
        DeltaSectionConfig::default(),
        None,
        Some(EntityShadowLightsSection {
            light_indices: vec![42],
        }),
        Some(direct(vec![0, 0], [zero.clone(), zero].concat())),
        None,
    );

    sections
        .apply_exact_zero_drop_policy(&ScriptMutableDescriptorSlots::empty(0))
        .expect("covered zero direct section fits the default cap");

    let direct = sections.direct.expect("id 41 remains present");
    assert_eq!(direct.affinity_lights, vec![0]);
    assert!(crate::pack::direct_sh_delta_covers_selection(&direct, 1));
    assert!(crate::pack::direct_sh_delta_has_valid_csr_shape(&direct));
    let decoded = DirectShDeltaVolumesSection::from_bytes(&direct.to_bytes())
        .expect("retained id 41 uses the existing loader format");
    assert_eq!(decoded, direct);
}

#[test]
fn policy_output_is_deterministic_and_retains_nonzero_payload_pairs() {
    let zero = block([0.0; 3]);
    let nonzero = block([0.25, 0.0, 0.0]);
    let make_sections = || {
        PostBakeDeltaSections::new(
            DeltaSectionConfig::default(),
            Some(indirect(
                vec![0, 0, 0],
                [zero.clone(), nonzero.clone(), zero.clone()].concat(),
            )),
            None,
            None,
            None,
        )
    };
    let mut first = make_sections();
    let mut second = make_sections();
    let mutable = ScriptMutableDescriptorSlots::empty(1);
    first
        .apply_exact_zero_drop_policy(&mutable)
        .expect("small payload fits cap");
    second
        .apply_exact_zero_drop_policy(&mutable)
        .expect("small payload fits cap");

    let first = first.indirect.expect("id 27 is emitted");
    let second = second.indirect.expect("id 27 is emitted");
    assert_eq!(first.affinity_offsets, vec![0, 0, 1, 1]);
    assert_eq!(first.affinity_lights, vec![0]);
    assert_eq!(first.delta_subblocks, nonzero);
    assert_eq!(first.to_bytes(), second.to_bytes());
}

#[test]
fn cap_rejection_reports_every_delta_section_before_packing() {
    let nonzero = block([0.25, 0.0, 0.0]);
    let mut sections = PostBakeDeltaSections::new(
        DeltaSectionConfig {
            max_payload_bytes: payload_bytes(&nonzero) - 1,
        },
        Some(indirect(vec![0], nonzero)),
        None,
        None,
        None,
    );

    sections
        .apply_exact_zero_drop_policy(&ScriptMutableDescriptorSlots::empty(1))
        .expect("dropping does not enforce the cap before compaction");
    let error = sections
        .enforce_payload_cap()
        .expect_err("the retained raw payload is over the explicit cap");
    let message = error.to_string();
    assert!(message.contains("id 27"));
    assert!(message.contains("id 41"));
    assert!(message.contains("id 45"));
    assert!(message.contains("exceeds cap"));
}

#[test]
fn valid_probe_compaction_copies_only_id34_valid_tiles_in_x_fastest_order() {
    let mut section = direct(vec![0, 1], [dense_entry(100), dense_entry(1_000)].concat());
    section.affinity_dims = [1, 1, 1];
    section.affinity_offsets = vec![0, 2];
    section.valid_probe_masks = vec![u64::MAX];
    let base = base_with_valid_locals(&[1, 6, 32]);

    let compacted = compact_direct_valid_probes(&section, &base)
        .expect("a dense post-drop direct section should compact");
    let expected_mask = (1u64 << 1) | (1u64 << 6) | (1u64 << 32);
    assert_eq!(compacted.valid_probe_masks, vec![expected_mask]);
    assert_eq!(
        compacted.delta_subblocks.len(),
        2 * 3 * DEFAULT_DELTA_PROBE_F16_STRIDE,
        "two CSR entries retain exactly the three id-34-valid tiles"
    );

    for (rank, local_probe) in [1usize, 6, 32].into_iter().enumerate() {
        let first_start = rank * DEFAULT_DELTA_PROBE_F16_STRIDE;
        let second_start = (3 + rank) * DEFAULT_DELTA_PROBE_F16_STRIDE;
        assert!(
            compacted.delta_subblocks[first_start..first_start + DEFAULT_DELTA_PROBE_F16_STRIDE]
                .iter()
                .all(|&half| half == 100 + local_probe as u16)
        );
        assert!(
            compacted.delta_subblocks[second_start..second_start + DEFAULT_DELTA_PROBE_F16_STRIDE]
                .iter()
                .all(|&half| half == 1_000 + local_probe as u16)
        );
    }
}

#[test]
fn animated_direct_valid_probe_compaction_copies_only_id34_valid_tiles_in_x_fastest_order() {
    let mut section = animated_direct(vec![0, 0], [dense_entry(100), dense_entry(1_000)].concat());
    section.affinity_dims = [1, 1, 1];
    section.affinity_offsets = vec![0, 2];
    section.valid_probe_masks = vec![u64::MAX];
    let base = base_with_valid_locals(&[1, 6, 32]);

    let compacted = compact_animated_direct_valid_probes(&section, &base)
        .expect("a dense post-drop animated-direct section should compact");
    let expected_mask = (1u64 << 1) | (1u64 << 6) | (1u64 << 32);
    assert_eq!(
        compacted.animation_descriptor_indices,
        section.animation_descriptor_indices
    );
    assert_eq!(compacted.valid_probe_masks, vec![expected_mask]);
    assert_eq!(
        compacted.delta_subblocks.len(),
        2 * 3 * DEFAULT_DELTA_PROBE_F16_STRIDE,
        "two CSR entries retain exactly the three id-34-valid tiles"
    );

    for (rank, local_probe) in [1usize, 6, 32].into_iter().enumerate() {
        let first_start = rank * DEFAULT_DELTA_PROBE_F16_STRIDE;
        let second_start = (3 + rank) * DEFAULT_DELTA_PROBE_F16_STRIDE;
        assert!(
            compacted.delta_subblocks[first_start..first_start + DEFAULT_DELTA_PROBE_F16_STRIDE]
                .iter()
                .all(|&half| half == 100 + local_probe as u16)
        );
        assert!(
            compacted.delta_subblocks[second_start..second_start + DEFAULT_DELTA_PROBE_F16_STRIDE]
                .iter()
                .all(|&half| half == 1_000 + local_probe as u16)
        );
    }
}

#[test]
fn animated_direct_compaction_keeps_script_mutable_zero_length_entry() {
    let mut section = animated_direct(vec![0], block([0.0; 3]));
    section.affinity_dims = [1, 1, 1];
    section.affinity_offsets = vec![0, 1];
    let mut mutable = ScriptMutableDescriptorSlots::empty(1);
    mutable.animated_direct[0] = true;
    let mut sections = PostBakeDeltaSections::new(
        DeltaSectionConfig::default(),
        None,
        None,
        None,
        Some(section),
    );

    sections
        .apply_exact_zero_drop_policy(&mutable)
        .expect("a script-mutable zero entry must survive drop");
    sections
        .apply_valid_probe_compaction(&base_with_valid_locals(&[]))
        .expect("an all-invalid retained entry has a zero-length compact payload");

    let compacted = sections
        .animated_direct
        .expect("a retained script-mutable entry keeps id 45 present");
    assert_eq!(compacted.affinity_offsets, vec![0, 1]);
    assert_eq!(compacted.affinity_lights, vec![0]);
    assert_eq!(compacted.valid_probe_masks, vec![0]);
    assert!(compacted.delta_subblocks.is_empty());
}

#[test]
fn animated_direct_drop_then_compaction_caps_the_compacted_payload() {
    let zero = block([0.0; 3]);
    let nonzero = block([0.25, 0.0, 0.0]);
    let compacted_bytes =
        u64::try_from(2 * DEFAULT_DELTA_PROBE_F16_STRIDE * size_of::<u16>()).unwrap();
    let mut section = animated_direct(vec![0, 0], [zero, nonzero].concat());
    section.affinity_dims = [1, 1, 1];
    section.affinity_offsets = vec![0, 2];
    section.valid_probe_masks = vec![u64::MAX];
    let mut sections = PostBakeDeltaSections::new(
        DeltaSectionConfig {
            max_payload_bytes: compacted_bytes - 1,
        },
        None,
        None,
        None,
        Some(section),
    );

    sections
        .apply_exact_zero_drop_policy(&ScriptMutableDescriptorSlots::empty(1))
        .expect("the payload cap runs after id-45 compaction");
    let dense_after_drop = sections.animated_direct.as_ref().unwrap();
    assert_eq!(dense_after_drop.affinity_lights, vec![0]);
    assert_eq!(dense_after_drop.delta_subblocks.len(), ENTRY_STRIDE);

    sections
        .apply_valid_probe_compaction(&base_with_valid_locals(&[0, 2]))
        .expect("id-45 compaction follows exact-zero dropping");
    let compacted = sections.animated_direct.as_ref().unwrap();
    assert_eq!(compacted.affinity_lights, vec![0]);
    assert_eq!(compacted.valid_probe_masks, vec![(1u64 << 0) | (1u64 << 2)]);
    assert_eq!(
        compacted.delta_subblocks.len(),
        2 * DEFAULT_DELTA_PROBE_F16_STRIDE
    );

    let error = sections
        .enforce_payload_cap()
        .expect_err("the cap must count id-45's compacted survivor only");
    assert!(error.to_string().contains("id 45"));
    assert!(error.to_string().contains("by 1 bytes"));
}

#[test]
fn indirect_valid_probe_compaction_copies_only_id34_valid_tiles_in_x_fastest_order() {
    let mut section = indirect(vec![0, 0], [dense_entry(100), dense_entry(1_000)].concat());
    section.affinity_dims = [1, 1, 1];
    section.affinity_offsets = vec![0, 2];
    section.valid_probe_masks = vec![u64::MAX];
    let base = base_with_valid_locals(&[1, 6, 32]);

    let compacted = compact_indirect_valid_probes(&section, &base)
        .expect("a dense post-drop indirect section should compact");
    let expected_mask = (1u64 << 1) | (1u64 << 6) | (1u64 << 32);
    assert_eq!(compacted.valid_probe_masks, vec![expected_mask]);
    assert_eq!(
        compacted.delta_subblocks.len(),
        2 * 3 * DEFAULT_DELTA_PROBE_F16_STRIDE,
        "two CSR entries retain exactly the three id-34-valid tiles"
    );

    for (rank, local_probe) in [1usize, 6, 32].into_iter().enumerate() {
        let first_start = rank * DEFAULT_DELTA_PROBE_F16_STRIDE;
        let second_start = (3 + rank) * DEFAULT_DELTA_PROBE_F16_STRIDE;
        assert!(
            compacted.delta_subblocks[first_start..first_start + DEFAULT_DELTA_PROBE_F16_STRIDE]
                .iter()
                .all(|&half| half == 100 + local_probe as u16)
        );
        assert!(
            compacted.delta_subblocks[second_start..second_start + DEFAULT_DELTA_PROBE_F16_STRIDE]
                .iter()
                .all(|&half| half == 1_000 + local_probe as u16)
        );
    }
}

#[test]
fn direct_drop_then_compaction_caps_the_compacted_payload_and_preserves_drop_set() {
    let zero = block([0.0; 3]);
    let nonzero = block([0.25, 0.0, 0.0]);
    let compacted_bytes =
        u64::try_from(2 * DEFAULT_DELTA_PROBE_F16_STRIDE * size_of::<u16>()).unwrap();
    let mut direct_section = direct(vec![0, 0], [zero, nonzero].concat());
    direct_section.affinity_dims = [1, 1, 1];
    direct_section.affinity_offsets = vec![0, 2];
    direct_section.valid_probe_masks = vec![u64::MAX];
    let mut sections = PostBakeDeltaSections::new(
        DeltaSectionConfig {
            max_payload_bytes: compacted_bytes - 1,
        },
        None,
        None,
        Some(direct_section),
        None,
    );

    sections
        .apply_exact_zero_drop_policy(&ScriptMutableDescriptorSlots::empty(0))
        .expect("the cap is intentionally delayed until compaction");
    let dense_after_drop = sections.direct.as_ref().unwrap();
    assert_eq!(dense_after_drop.affinity_lights, vec![0]);
    assert_eq!(dense_after_drop.delta_subblocks.len(), ENTRY_STRIDE);

    sections
        .apply_valid_probe_compaction(&base_with_valid_locals(&[0, 2]))
        .expect("valid-probe compaction should follow exact-zero dropping");
    let compacted = sections.direct.as_ref().unwrap();
    assert_eq!(compacted.affinity_lights, vec![0]);
    assert_eq!(compacted.valid_probe_masks, vec![(1u64 << 0) | (1u64 << 2)]);
    assert_eq!(
        compacted.delta_subblocks.len(),
        2 * DEFAULT_DELTA_PROBE_F16_STRIDE
    );

    let error = sections
        .enforce_payload_cap()
        .expect_err("the cap must count the compacted survivor only");
    let message = error.to_string();
    assert!(message.contains("id 27"));
    assert!(message.contains("id 41"));
    assert!(message.contains("id 45"));
    assert!(message.contains("by 1 bytes"));
}

#[test]
fn indirect_drop_then_compaction_caps_the_compacted_payload_and_preserves_drop_set() {
    let zero = block([0.0; 3]);
    let nonzero = block([0.25, 0.0, 0.0]);
    let compacted_bytes =
        u64::try_from(2 * DEFAULT_DELTA_PROBE_F16_STRIDE * size_of::<u16>()).unwrap();
    let mut indirect_section = indirect(vec![0, 0], [zero, nonzero].concat());
    indirect_section.affinity_dims = [1, 1, 1];
    indirect_section.affinity_offsets = vec![0, 2];
    indirect_section.valid_probe_masks = vec![u64::MAX];
    let mut sections = PostBakeDeltaSections::new(
        DeltaSectionConfig {
            max_payload_bytes: compacted_bytes - 1,
        },
        Some(indirect_section),
        None,
        None,
        None,
    );

    sections
        .apply_exact_zero_drop_policy(&ScriptMutableDescriptorSlots::empty(1))
        .expect("the cap is intentionally delayed until compaction");
    let dense_after_drop = sections.indirect.as_ref().unwrap();
    assert_eq!(dense_after_drop.affinity_lights, vec![0]);
    assert_eq!(dense_after_drop.delta_subblocks.len(), ENTRY_STRIDE);

    sections
        .apply_valid_probe_compaction(&base_with_valid_locals(&[0, 2]))
        .expect("valid-probe compaction should follow exact-zero dropping");
    let compacted = sections.indirect.as_ref().unwrap();
    assert_eq!(compacted.affinity_lights, vec![0]);
    assert_eq!(compacted.valid_probe_masks, vec![(1u64 << 0) | (1u64 << 2)]);
    assert_eq!(
        compacted.delta_subblocks.len(),
        2 * DEFAULT_DELTA_PROBE_F16_STRIDE
    );

    let error = sections
        .enforce_payload_cap()
        .expect_err("the cap must count the compacted survivor only");
    let message = error.to_string();
    assert!(message.contains("id 27"));
    assert!(message.contains("id 41"));
    assert!(message.contains("id 45"));
    assert!(message.contains("by 1 bytes"));
}

/// A dense delta entry whose named local probe tiles carry a constant RGB;
/// every other probe tile is left zero. Lets an L2 test pin
/// known distinct per-probe values.
fn dense_entry_with_probe_rgb(values: &[(usize, [f32; 3])]) -> Vec<u16> {
    let mut payload = vec![0u16; ENTRY_STRIDE];
    for &(local, rgb) in values {
        let base = local * DEFAULT_DELTA_PROBE_F16_STRIDE;
        for texel in 0..DEFAULT_DELTA_PROBE_F16_STRIDE / DELTA_TILE_TEXEL_F16_COUNT {
            let i = base + texel * DELTA_TILE_TEXEL_F16_COUNT;
            payload[i] = f32_to_f16_bits(rgb[0]);
            payload[i + 1] = f32_to_f16_bits(rgb[1]);
            payload[i + 2] = f32_to_f16_bits(rgb[2]);
        }
    }
    payload
}

fn dense_entry_from_rgb(mut rgb: impl FnMut(usize) -> [f32; 3]) -> Vec<u16> {
    let values: Vec<_> = (0..PROBES_PER_CELL)
        .map(|local| (local, rgb(local)))
        .collect();
    dense_entry_with_probe_rgb(&values)
}

/// P1 / AC1: an L1 cell stores only its valid corner tiles — fewer than the
/// full valid set — while `valid_probe_masks` still carries full validity and
/// the payload length matches the level-aware wire identity.
#[test]
fn l1_coarsening_stores_only_valid_corner_tiles() {
    // Validity spans corners {0, 3} and non-corner interiors {1, 6}.
    let base = base_with_valid_locals(&[0, 1, 3, 6]);
    let validity = (1u64 << 0) | (1u64 << 1) | (1u64 << 3) | (1u64 << 6);
    let mut section = direct(vec![0], dense_entry(100));
    section.affinity_dims = [1, 1, 1];
    section.affinity_offsets = vec![0, 1];
    section.cell_levels = vec![Level::L1.to_u8()];

    let compacted = compact_direct_valid_probes(&section, &base).expect("an L1 cell compacts");

    // Emitted `valid_probe_masks` stays FULL validity; the kept set is
    // derived from (level, validity) via `kept_mask`, never stored.
    assert_eq!(compacted.valid_probe_masks, vec![validity]);
    assert_eq!(compacted.cell_levels, vec![Level::L1.to_u8()]);

    // Only the valid corners {0, 3} are stored: 2 tiles < 4 valid probes.
    assert_eq!(
        compacted.delta_subblocks.len(),
        2 * DEFAULT_DELTA_PROBE_F16_STRIDE
    );
    assert!(2 < validity.count_ones());

    // The two stored tiles are exactly corners 0 and 3 in x-fastest order.
    for (rank, local) in [0usize, 3].into_iter().enumerate() {
        let start = rank * DEFAULT_DELTA_PROBE_F16_STRIDE;
        assert!(
            compacted.delta_subblocks[start..start + DEFAULT_DELTA_PROBE_F16_STRIDE]
                .iter()
                .all(|&half| half == 100 + local as u16)
        );
    }

    // Payload length equals the level-aware wire identity.
    let expected = valid_probe_mask_payload_f16_count(
        &compacted.affinity_offsets,
        &compacted.valid_probe_masks,
        &compacted.cell_levels,
        section.delta_probe_f16_stride(),
    )
    .expect("the level-aware identity is defined for an L1 cell");
    assert_eq!(compacted.delta_subblocks.len(), expected);
}

/// P2: an L2 cell emits exactly one synthesized tile at the representative
/// slot, equal to `reconstruct_l2_tile` over the entry's valid probe tiles —
/// the brick mean, not any single copied probe.
#[test]
fn l2_coarsening_stores_synthesized_brick_mean_tile() {
    let values = [
        (1usize, [0.1f32, 0.2, 0.3]),
        (5, [0.4, 0.5, 0.6]),
        (9, [0.7, 0.8, 0.9]),
    ];
    let base = base_with_valid_locals(&[1, 5, 9]);
    let validity = (1u64 << 1) | (1u64 << 5) | (1u64 << 9);
    let mut section = direct(vec![0], dense_entry_with_probe_rgb(&values));
    section.affinity_dims = [1, 1, 1];
    section.affinity_offsets = vec![0, 1];
    section.cell_levels = vec![Level::L2.to_u8()];

    let compacted = compact_direct_valid_probes(&section, &base).expect("an L2 cell compacts");

    assert_eq!(compacted.valid_probe_masks, vec![validity]);
    // Exactly one stored tile (the representative slot = lowest valid bit).
    assert_eq!(
        compacted.delta_subblocks.len(),
        DEFAULT_DELTA_PROBE_F16_STRIDE,
        "L2 stores exactly one tile"
    );

    // Golden brick mean via the shared reconstruction, over the same tiles.
    let tile_texels = DEFAULT_DELTA_PROBE_F16_STRIDE / DELTA_TILE_TEXEL_F16_COUNT;
    let mut valid_tiles: [Option<Vec<glam::Vec3>>; PROBES_PER_CELL] = std::array::from_fn(|_| None);
    for &(local, rgb) in &values {
        valid_tiles[local] = Some(vec![glam::Vec3::from(rgb); tile_texels]);
    }
    let golden = reconstruct_l2_tile(&valid_tiles, tile_texels)
        .expect("a non-empty valid set has a brick mean");

    // Decode the emitted representative tile and compare to the mean.
    for (texel, &golden_rgb) in golden.iter().enumerate().take(tile_texels) {
        let i = texel * DELTA_TILE_TEXEL_F16_COUNT;
        let rgb = glam::Vec3::new(
            crate::sh_bake::f16_bits_to_f32(compacted.delta_subblocks[i]),
            crate::sh_bake::f16_bits_to_f32(compacted.delta_subblocks[i + 1]),
            crate::sh_bake::f16_bits_to_f32(compacted.delta_subblocks[i + 2]),
        );
        assert!(
            (rgb - golden_rgb).abs().max_element() < 1e-2,
            "emitted L2 tile must equal reconstruct_l2_tile: got {rgb:?} expected {golden_rgb:?}"
        );
    }
    // The mean [0.4, 0.5, 0.6] is not any single copied probe value.
    let emitted0 = glam::Vec3::new(
        crate::sh_bake::f16_bits_to_f32(compacted.delta_subblocks[0]),
        crate::sh_bake::f16_bits_to_f32(compacted.delta_subblocks[1]),
        crate::sh_bake::f16_bits_to_f32(compacted.delta_subblocks[2]),
    );
    for &(_, rgb) in &values {
        let probe = glam::Vec3::from(rgb);
        if (probe - glam::Vec3::new(0.4, 0.5, 0.6)).abs().max_element() > 1e-3 {
            assert!(
                (emitted0 - probe).abs().max_element() > 1e-3,
                "the L2 tile must be the mean, not a copied probe {probe:?}"
            );
        }
    }
}

/// AC2: a section this producer emits with an L2 cell round-trips through the
/// existing loader unchanged.
#[test]
fn l2_produced_section_round_trips() {
    let values = [
        (1usize, [0.1f32, 0.2, 0.3]),
        (5, [0.4, 0.5, 0.6]),
        (9, [0.7, 0.8, 0.9]),
    ];
    let base = base_with_valid_locals(&[1, 5, 9]);
    let mut section = direct(vec![0], dense_entry_with_probe_rgb(&values));
    section.affinity_dims = [1, 1, 1];
    section.affinity_offsets = vec![0, 1];
    section.cell_levels = vec![Level::L2.to_u8()];

    let compacted = compact_direct_valid_probes(&section, &base).expect("an L2 cell compacts");
    let decoded = DirectShDeltaVolumesSection::from_bytes(&compacted.to_bytes())
        .expect("a producer-emitted L2 section uses the existing loader format");
    assert_eq!(decoded, compacted);
}

#[test]
fn emitted_oracle_walks_mixed_level_variable_entry_offsets() {
    let all_locals: Vec<usize> = (0..PROBES_PER_CELL).collect();
    let base = base_with_x_cells(&[&all_locals, &all_locals, &all_locals]);
    let dense_l0 = dense_entry_from_rgb(|local| [local as f32, 0.0, 0.0]);
    let dense_l1 = dense_entry_from_rgb(|local| {
        let (x, y, z) = postretro_level_format::sh_reconstruct::local_xyz(local);
        [x as f32, y as f32, z as f32]
    });
    let dense_l2 = block([3.0, 3.0, 3.0]);
    let dense_payload = [dense_l0, dense_l1, dense_l2].concat();
    let mut section = direct(vec![0, 1, 2], dense_payload.clone());
    section.affinity_dims = [3, 1, 1];
    section.cell_levels = vec![Level::L0.to_u8(), Level::L1.to_u8(), Level::L2.to_u8()];

    let compacted =
        compact_direct_valid_probes(&section, &base).expect("mixed L0/L1/L2 section compacts");
    assert_eq!(
        compacted.delta_subblocks.len(),
        (64 + 8 + 1) * DEFAULT_DELTA_PROBE_F16_STRIDE
    );

    let errors = emitted_reconstruction_error_by_cell(
        &compacted.affinity_offsets,
        &compacted.valid_probe_masks,
        &compacted.cell_levels,
        &dense_payload,
        &compacted.delta_subblocks,
        compacted.tile_dimension,
        compacted.tile_border,
    )
    .expect("oracle resolves each variable-stride entry");
    assert_eq!(errors.len(), 3);
    for (cell, error) in errors.iter().enumerate() {
        assert!(
            error.max < 1.0e-6,
            "cell {cell} reconstructed through the wrong compact offset: {error:?}"
        );
        assert!(error.p95 < 1.0e-6);
        assert_eq!(error.texel_samples, 64 * 16);
    }

    let emitted = EmittedDeltaSectionRef::from_direct(&compacted)
        .expect("producer output forms an emitted view");
    let l2 = emitted
        .reconstruct_entry_tile(2, 2, 63)
        .expect("L2 entry offset is valid")
        .expect("local 63 is valid");
    assert!((l2[0] - glam::Vec3::splat(3.0)).abs().max_element() < 1.0e-6);
}

// Regression: Stress-Warren 1.25 m cell 5213 exposed sparse-L1 targets
// that the candidate scorer omitted while the compose shader wrote zero.
#[test]
fn emitted_oracle_scores_sparse_l1_zero_fallback() {
    let base = base_with_valid_locals(&[0, 7]);
    let dense_payload = dense_entry_with_probe_rgb(&[(0, [0.5, 0.5, 0.5]), (7, [1.0, 1.0, 1.0])]);
    let mut section = direct(vec![0], dense_payload.clone());
    section.affinity_dims = [1, 1, 1];
    section.affinity_offsets = vec![0, 1];
    section.cell_levels = vec![Level::L1.to_u8()];

    let texels = 16;
    let mut candidate_tiles: [Option<Tile>; PROBES_PER_CELL] = std::array::from_fn(|_| None);
    candidate_tiles[0] = Some(vec![glam::Vec3::splat(0.5); texels]);
    candidate_tiles[7] = Some(vec![glam::Vec3::ONE; texels]);
    let weights = vec![1.0; texels];
    let candidate = crate::sh_analyze::level_errors(
        &candidate_tiles,
        crate::sh_analyze::LevelKind::L1,
        texels,
        4,
        &weights,
    );
    assert!(candidate.max.abs() < 1.0e-6);
    assert_eq!(candidate.texel_samples, texels as u64);

    let compacted =
        compact_direct_valid_probes(&section, &base).expect("sparse L1 section compacts");
    let emitted = EmittedDeltaSectionRef::from_direct(&compacted)
        .expect("sparse L1 output forms an emitted view");
    let unsupported = emitted
        .reconstruct_entry_tile(0, 0, 7)
        .expect("sparse L1 lookup is valid")
        .expect("local 7 is base-valid");
    assert!(
        unsupported
            .iter()
            .all(|value| value.abs().max_element() < 1.0e-6)
    );

    let errors = emitted_reconstruction_error_by_cell(
        &compacted.affinity_offsets,
        &compacted.valid_probe_masks,
        &compacted.cell_levels,
        &dense_payload,
        &compacted.delta_subblocks,
        compacted.tile_dimension,
        compacted.tile_border,
    )
    .expect("oracle measures the represented sparse-L1 fallback");
    assert_eq!(errors.len(), 1);
    assert!((errors[0].max - 1.0).abs() < 1.0e-6);
    assert!((errors[0].p95 - 1.0).abs() < 1.0e-6);
    assert_eq!(errors[0].texel_samples, 2 * texels as u64);
}

/// The all-L0 path is byte-identical to the pre-coarsening "copy every valid
/// tile" behavior for a mixed, multi-cell section.
#[test]
fn all_l0_mixed_section_is_byte_identical_to_copy_all_valid() {
    // Two affinity cells along x: cell 0 (x 0..3), cell 1 (x 4..7).
    let mut base = OctahedralShVolumeSection::placeholder();
    base.grid_dimensions = [8, 4, 4];
    base.probes = vec![OctahedralShProbe::default(); 8 * 4 * 4];
    let global = |cell_x_base: u32, local: usize| -> usize {
        let (lx, ly, lz) = (local % 4, (local / 4) % 4, local / 16);
        (cell_x_base as usize + lx) + ly * 8 + lz * 32
    };
    for &local in &[1usize, 6, 32] {
        base.probes[global(0, local)].validity = 1;
    }
    for &local in &[0usize, 3] {
        base.probes[global(4, local)].validity = 1;
    }

    let payload = [dense_entry(100), dense_entry(1_000)].concat();
    let mut section = direct(vec![0, 0], payload);
    section.affinity_dims = [2, 1, 1];
    section.affinity_offsets = vec![0, 1, 2];
    section.valid_probe_masks = vec![u64::MAX; 2];
    section.cell_levels = vec![Level::L0.to_u8(); 2];

    let compacted =
        compact_direct_valid_probes(&section, &base).expect("an all-L0 section compacts");

    assert_eq!(
        compacted.valid_probe_masks,
        vec![
            (1u64 << 1) | (1u64 << 6) | (1u64 << 32),
            (1u64 << 0) | (1u64 << 3),
        ]
    );

    // Hand-built expected = copy every valid tile, x-fastest, per entry.
    let entry0 = dense_entry(100);
    let entry1 = dense_entry(1_000);
    let mut expected = Vec::new();
    for &local in &[1usize, 6, 32] {
        let s = local * DEFAULT_DELTA_PROBE_F16_STRIDE;
        expected.extend_from_slice(&entry0[s..s + DEFAULT_DELTA_PROBE_F16_STRIDE]);
    }
    for &local in &[0usize, 3] {
        let s = local * DEFAULT_DELTA_PROBE_F16_STRIDE;
        expected.extend_from_slice(&entry1[s..s + DEFAULT_DELTA_PROBE_F16_STRIDE]);
    }
    assert_eq!(compacted.delta_subblocks, expected);
}

#[test]
fn id41_only_policy_keeps_ids27_and45_byte_identical_to_uniform_l0() {
    let all_valid = (0..PROBES_PER_CELL).collect::<Vec<_>>();
    let base = base_with_x_cells(&[&all_valid, &all_valid]);
    let payload = [block([0.25, 0.5, 0.75]), block([0.5, 0.25, 0.125])].concat();

    let baseline_indirect = indirect(vec![0, 0], payload.clone());
    let baseline_direct = direct(vec![0, 0], payload.clone());
    let baseline_animated = animated_direct(vec![0, 0], payload.clone());
    let mut uniform = PostBakeDeltaSections::new(
        DeltaSectionConfig::default(),
        Some(baseline_indirect.clone()),
        None,
        Some(baseline_direct.clone()),
        Some(baseline_animated.clone()),
    );

    let mut candidate_indirect = baseline_indirect;
    candidate_indirect.cell_levels = vec![Level::L1.to_u8(), Level::L2.to_u8()];
    let mut candidate_direct = baseline_direct;
    candidate_direct.cell_levels = vec![Level::L1.to_u8(), Level::L2.to_u8()];
    let mut candidate_animated = baseline_animated;
    candidate_animated.cell_levels = vec![Level::L1.to_u8(), Level::L2.to_u8()];
    let mut id41_only = PostBakeDeltaSections::new(
        DeltaSectionConfig::default(),
        Some(candidate_indirect),
        None,
        Some(candidate_direct),
        Some(candidate_animated),
    );

    id41_only.enforce_id41_only_coarsening_policy();
    assert_eq!(
        id41_only.indirect.as_ref().unwrap().cell_levels,
        vec![Level::L0.to_u8(); 2]
    );
    assert_eq!(
        id41_only.animated_direct.as_ref().unwrap().cell_levels,
        vec![Level::L0.to_u8(); 2]
    );
    assert_eq!(
        id41_only.direct.as_ref().unwrap().cell_levels,
        vec![Level::L1.to_u8(), Level::L2.to_u8()]
    );
    assert_eq!(
        i16::from(id41_only.direct.as_ref().unwrap().cell_levels[0])
            - i16::from(id41_only.direct.as_ref().unwrap().cell_levels[1]),
        -1,
        "participating adjacent id-41 cells preserve the I5 level bound"
    );

    uniform
        .apply_valid_probe_compaction(&base)
        .expect("uniform sections compact");
    id41_only
        .apply_valid_probe_compaction(&base)
        .expect("id-41-only sections compact");

    assert_eq!(
        id41_only.indirect.as_ref().unwrap().to_bytes(),
        uniform.indirect.as_ref().unwrap().to_bytes(),
        "id 27 must retain the exact uniform-L0 representation"
    );
    assert_eq!(
        id41_only.animated_direct.as_ref().unwrap().to_bytes(),
        uniform.animated_direct.as_ref().unwrap().to_bytes(),
        "id 45 must retain the exact uniform-L0 representation"
    );
    assert_ne!(
        id41_only.direct.as_ref().unwrap().to_bytes(),
        uniform.direct.as_ref().unwrap().to_bytes(),
        "id 41 remains eligible to coarsen"
    );
    assert!(
        id41_only.direct.as_ref().unwrap().delta_subblocks.len()
            < uniform.direct.as_ref().unwrap().delta_subblocks.len()
    );
}

/// P12: the payload cap still hard-errors exactly once on a coarsened section,
/// with no drop-to-fit / coarsening retry.
#[test]
fn coarsened_payload_still_hard_fails_the_cap_without_retry() {
    let base = base_with_valid_locals(&[0, 1, 3, 6]);
    let mut section = indirect(vec![0], dense_entry(100));
    section.affinity_dims = [1, 1, 1];
    section.affinity_offsets = vec![0, 1];
    section.cell_levels = vec![Level::L1.to_u8()];

    let compacted = compact_indirect_valid_probes(&section, &base).expect("an L1 cell compacts");
    let compacted_bytes = payload_bytes(&compacted.delta_subblocks);
    let sections = PostBakeDeltaSections::new(
        DeltaSectionConfig {
            max_payload_bytes: compacted_bytes - 1,
        },
        Some(compacted),
        None,
        None,
        None,
    );

    let error = sections
        .enforce_payload_cap()
        .expect_err("a coarsened payload over the cap hard-fails");
    assert!(error.to_string().contains("exceeds cap"));
    // No retry: the section is untouched and a second call fails identically.
    assert!(sections.indirect.is_some());
    let error_again = sections
        .enforce_payload_cap()
        .expect_err("the cap does not coarsen-to-fit; it fails again");
    assert_eq!(error.to_string(), error_again.to_string());
}
