// The probe residency mode end to end through section 54's decode over a
// retained file: `all-resident` within the ceilings loads whole without a
// warning even past the compiled bound, and past a ceiling streams both
// pools, naming the class's count.
// See: context/lib/resource_management.md §5.3 · context/lib/rendering_pipeline.md §4

use postretro_level_format::SectionId;
use postretro_level_format::lightmap::IRRADIANCE_FORMAT_BC6H;
use postretro_level_format::reflection_probes::{
    REFLECTION_DISTANCE_METRES, REFLECTION_PROBE_DISTANCE_F16_INVERSE_L1,
    REFLECTION_PROBE_TILE_BORDER, ReflectionProbeClass, ReflectionProbeClassTiles,
    ReflectionProbeFluidBinding, ReflectionProbeRelation, ReflectionProbesSection,
    WATER_PROBE_CEILING,
};
use postretro_test_log_capture::LogCapture;

use super::tests::{EDGE, blob, environment, record};
use super::*;
use crate::prl_load_test_fixtures::write_prl_load_fixture;
use crate::sh_stream::read_container_positionally;

/// `count` water probes, probe p bound to face p, related to cell 0, its water
/// bound `bound`: a section compiled with a usable id 51.
fn water_section(count: u32, bound: u32) -> ReflectionProbesSection {
    let texels = (EDGE * EDGE) as usize * count as usize;
    ReflectionProbesSection {
        tile_border: REFLECTION_PROBE_TILE_BORDER,
        atlas_format: IRRADIANCE_FORMAT_BC6H,
        distance_format: REFLECTION_PROBE_DISTANCE_F16_INVERSE_L1,
        water: ReflectionProbeClassTiles {
            tile_dimension: EDGE,
            colour_mip_count: 1,
            colour: (0..texels).map(|i| (i % 251) as u8).collect(),
            distances: (0..texels).flat_map(|_| 0x3000u16.to_le_bytes()).collect(),
        },
        world: ReflectionProbeClassTiles::EMPTY,
        water_pool_bound: bound,
        world_pool_bound: 0,
        reflection_distance: REFLECTION_DISTANCE_METRES,
        probes: (0..count).map(record).collect(),
        fluid_bindings: (0..count)
            .map(|probe| ReflectionProbeFluidBinding {
                volume: 0,
                face: probe,
                probe,
            })
            .collect(),
        world_bindings: Vec::new(),
        relation: ReflectionProbeRelation {
            offsets: (0..=count).collect(),
            cells: vec![0; count as usize],
        },
    }
}

/// Section 54 decoded under `requested` through the retained file, as a
/// load with a usable id 51 decodes it.
fn decode(
    section: &ReflectionProbesSection,
    name: &str,
    requested: ReflectionProbeStreamingMode,
) -> DecodedReflectionProbes {
    let path = write_prl_load_fixture(
        vec![
            blob(SectionId::EnvironmentVolumes, environment().to_bytes()),
            blob(SectionId::ReflectionProbes, section.to_bytes()),
        ],
        name,
    );
    let (file, metadata) = read_container_positionally(path.to_str().unwrap()).unwrap();
    let container = PrlContainer::from_positional(file, metadata, false);
    let decoded = decode_reflection_probes_for_residency(&container, requested, true, |_| Ok(()))
        .expect("the section decodes");
    std::fs::remove_file(&path).ok();
    decoded
}

// AC 33: `all-resident` on a level within its ceilings but past its
// compiled bound (12 probes, bound 2) loads whole, every tile in hand, with
// no warning; `stream` on the same level streams.
#[test]
fn all_resident_within_the_ceilings_loads_whole_without_a_warning_past_the_bound() {
    let section = water_section(12, 2);
    let capture = LogCapture::start();
    let decoded = decode(
        &section,
        "postretro_test_probe_mode_all_resident.prl",
        ReflectionProbeStreamingMode::AllResident,
    );
    assert_eq!(decoded.mode, ReflectionProbeStreamingMode::AllResident);
    assert!(decoded.stream.is_none());
    assert_eq!(
        decoded.section.as_ref(),
        Some(&section),
        "tiles loaded whole"
    );
    assert!(
        capture
            .records()
            .iter()
            .all(|record| record.level > log::Level::Warn),
        "no warning: {:?}",
        capture.records()
    );

    let streamed = decode(
        &section,
        "postretro_test_probe_mode_stream.prl",
        ReflectionProbeStreamingMode::Stream,
    );
    assert_eq!(streamed.mode, ReflectionProbeStreamingMode::Stream);
    let source = streamed
        .stream
        .expect("a streamed level keeps a tile source");
    assert_eq!(source.past_ceiling(ReflectionProbeClass::Water), 0);
}

// AC 33: `all-resident` on a level past the water ceiling streams both
// pools instead, its source naming the class's count for the session's one
// warning; the other class reads 0.
#[test]
fn all_resident_past_a_ceiling_streams_and_names_the_class_count() {
    let count = WATER_PROBE_CEILING as u32 + 1;
    let decoded = decode(
        &water_section(count, 2),
        "postretro_test_probe_mode_past_ceiling.prl",
        ReflectionProbeStreamingMode::AllResident,
    );
    assert_eq!(decoded.mode, ReflectionProbeStreamingMode::Stream);
    let source = decoded.stream.expect("past a ceiling the level streams");
    assert_eq!(
        source.past_ceiling(ReflectionProbeClass::Water),
        count as usize
    );
    assert_eq!(source.past_ceiling(ReflectionProbeClass::World), 0);
    assert!(
        decoded.section.unwrap().water.colour.is_empty(),
        "records only, as any streamed level"
    );
}
