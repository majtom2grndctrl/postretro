// Load-time proofs for reflection-probe residency: a streamed level decodes
// section 54's records prefix alone and keeps no tile byte, reading tiles
// later through its retained file; a level that cannot stream loads whole.
// See: context/lib/testing_guide.md §Resource bounds · context/lib/resource_management.md §5.3

use postretro_level_format::cell_residency_set::{CellResidencySetSection, ResidencyEntry};
use postretro_level_format::coded_plane::BlockCodec;
use postretro_level_format::environment_volumes::{
    EnvironmentBrush, EnvironmentPlane, EnvironmentSurfaceFace, EnvironmentSurfaceVertex,
    EnvironmentVolumeRecord, EnvironmentVolumesSection,
};
use postretro_level_format::lightmap::IRRADIANCE_FORMAT_BC6H;
use postretro_level_format::reflection_probes::{
    REFLECTION_DISTANCE_METRES, REFLECTION_PROBE_DISTANCE_F16_INVERSE_L1,
    REFLECTION_PROBE_LIGHTS_PER_PROBE, REFLECTION_PROBE_NO_TILE, REFLECTION_PROBE_TILE_BORDER,
    ReflectionProbeClass, ReflectionProbeClassTiles, ReflectionProbeFluidBinding,
    ReflectionProbeLightShare, ReflectionProbeRecord, ReflectionProbeRelation,
    ReflectionProbesSection, WATER_PROBE_CEILING,
};
use postretro_level_format::{SectionBlob, SectionId};

use super::*;
use crate::load_prl;
use crate::prl_load_test_fixtures::write_prl_load_fixture;

pub(super) const EDGE: u32 = 8;

pub(super) fn record(water_tile: u32) -> ReflectionProbeRecord {
    ReflectionProbeRecord {
        source_entity: 1,
        box_min: [0.0; 3],
        box_max: [1.0; 3],
        capture_point: [0.5; 3],
        water_tile,
        world_tile: REFLECTION_PROBE_NO_TILE,
        lights: [ReflectionProbeLightShare::UNUSED; REFLECTION_PROBE_LIGHTS_PER_PROBE],
    }
}

/// Two water probes, each binding one face of the fixture's fluid volume,
/// the first in cell 0 and the second in cell 1; each tile's bytes are
/// distinct, so a read that lands on another tile shows.
fn section(relation: ReflectionProbeRelation, bound: u32) -> ReflectionProbesSection {
    let colour_tile = (EDGE * EDGE) as usize;
    ReflectionProbesSection {
        tile_border: REFLECTION_PROBE_TILE_BORDER,
        atlas_format: IRRADIANCE_FORMAT_BC6H,
        distance_format: REFLECTION_PROBE_DISTANCE_F16_INVERSE_L1,
        water: ReflectionProbeClassTiles {
            tile_dimension: EDGE,
            colour_mip_count: 1,
            colour: (0..2 * colour_tile).map(|i| (i * 7 % 251) as u8).collect(),
            distances: (0..2 * colour_tile)
                .flat_map(|i| (0x3000u16 + i as u16).to_le_bytes())
                .collect(),
        },
        world: ReflectionProbeClassTiles::EMPTY,
        water_pool_bound: bound,
        world_pool_bound: 0,
        reflection_distance: REFLECTION_DISTANCE_METRES,
        probes: vec![record(0), record(1)],
        fluid_bindings: vec![
            ReflectionProbeFluidBinding {
                volume: 0,
                face: 0,
                probe: 0,
            },
            ReflectionProbeFluidBinding {
                volume: 0,
                face: 1,
                probe: 1,
            },
        ],
        world_bindings: Vec::new(),
        relation,
    }
}

fn streamable() -> ReflectionProbesSection {
    section(
        ReflectionProbeRelation {
            offsets: vec![0, 1, 2],
            cells: vec![0, 1],
        },
        1,
    )
}

pub(super) fn environment() -> EnvironmentVolumesSection {
    let vertex = |x: f32, z: f32| EnvironmentSurfaceVertex {
        position: [x, 0.5, z],
        uv: [x, z],
    };
    let face = |x: f32| EnvironmentSurfaceFace {
        texture_index: 0,
        vertices: vec![vertex(x, 0.0), vertex(x, 1.0), vertex(x + 1.0, 1.0)],
    };
    EnvironmentVolumesSection {
        level_gravity: -9.81,
        ai_wake_lead: None,
        corpse_budget: None,
        volumes: vec![EnvironmentVolumeRecord {
            source_entity: 1,
            priority: 0,
            gravity: None,
            push: None,
            fluid: "water".into(),
            brushes: vec![unit_brush()],
            surface_faces: vec![face(0.0), face(2.0)],
        }],
    }
}

/// The unit cube the fluid fills.
fn unit_brush() -> EnvironmentBrush {
    let plane = |normal: [f32; 3], distance: f32| EnvironmentPlane { normal, distance };
    EnvironmentBrush {
        aabb_min: [0.0; 3],
        aabb_max: [1.0; 3],
        planes: vec![
            plane([1.0, 0.0, 0.0], 1.0),
            plane([-1.0, 0.0, 0.0], 0.0),
            plane([0.0, 1.0, 0.0], 1.0),
            plane([0.0, -1.0, 0.0], 0.0),
            plane([0.0, 0.0, 1.0], 1.0),
            plane([0.0, 0.0, -1.0], 0.0),
        ],
    }
}

/// Every camera cell sees both cells: a usable id 51 over the fixture's two.
pub(super) fn residency_set() -> CellResidencySetSection {
    let entry = |cell_id, lead| ResidencyEntry { lead, cell_id };
    CellResidencySetSection {
        max_lead: 32 * 1024,
        offsets: vec![0, 2, 4],
        entries: vec![entry(0, 0), entry(1, 1024), entry(1, 0), entry(0, 1024)],
    }
}

pub(super) fn blob(id: SectionId, data: Vec<u8>) -> SectionBlob {
    SectionBlob {
        section_id: id as u32,
        version: 1,
        data,
    }
}

fn load(section: &ReflectionProbesSection, with_id51: bool, name: &str) -> crate::LevelWorld {
    try_load(section, with_id51, name).expect("the fixture loads")
}

fn try_load(
    section: &ReflectionProbesSection,
    with_id51: bool,
    name: &str,
) -> Result<crate::LevelWorld, crate::PrlLoadError> {
    let mut sections = vec![
        blob(SectionId::EnvironmentVolumes, environment().to_bytes()),
        blob(SectionId::ReflectionProbes, section.to_bytes()),
    ];
    if with_id51 {
        sections.push(blob(
            SectionId::CellResidencySet,
            residency_set().to_bytes(BlockCodec::Raw),
        ));
    }
    let path = write_prl_load_fixture(sections, name);
    let world = load_prl(path.to_str().unwrap());
    std::fs::remove_file(&path).ok();
    world
}

/// The section a refused load names, and its message.
fn refusal(section: &ReflectionProbesSection, name: &str) -> (String, String) {
    match try_load(section, true, name) {
        Err(crate::PrlLoadError::SectionValidation { section, message }) => {
            (section.to_string(), message)
        }
        other => panic!("{name}: expected a section refusal, got {other:?}"),
    }
}

// AC 13 through the stream path (a retained file and a usable id 51, so the
// load decodes the records prefix alone): a relation naming a cell past the
// level's cells, and an empty relation beside a pool bound, each fail the
// load naming ReflectionProbes.
#[test]
fn a_streamed_load_refuses_a_bad_relation_naming_the_section() {
    let world = load(
        &streamable(),
        true,
        "postretro_test_probe_stream_relation_ok.prl",
    );
    assert_eq!(
        world.reflection_probe_streaming,
        ReflectionProbeStreamingMode::Stream,
        "the fixture takes the stream path"
    );
    assert_eq!(world.cells.len(), 2);
    let past = section(
        ReflectionProbeRelation {
            offsets: vec![0, 1, 2],
            cells: vec![0, 2],
        },
        1,
    );
    let (named, message) = refusal(&past, "postretro_test_probe_stream_relation_past.prl");
    assert_eq!(named, "ReflectionProbes", "{message}");
    assert!(
        message.starts_with(
            "ReflectionProbesRelationCellPastCount: probe 1 names cell 2, past the 2 cells"
        ),
        "{message}"
    );
    let empty_with_bound = section(ReflectionProbeRelation::default(), 1);
    let (named, message) = refusal(
        &empty_with_bound,
        "postretro_test_probe_stream_empty_relation_bound.prl",
    );
    assert_eq!(named, "ReflectionProbes", "{message}");
    assert!(
        message.starts_with("ReflectionProbesEmptyRelationWithBound: "),
        "{message}"
    );
}

// AC 14, load half (byte-range observation on the reader): a streamed level
// reads section 54's records prefix and not one tile byte, keeps none in its
// section, and its source then reads each tile exactly as stored.
#[test]
fn a_streamed_level_reads_the_records_prefix_alone_and_reads_tiles_through_its_source() {
    let whole = streamable();
    let world = load(&whole, true, "postretro_test_probe_stream_records_only.prl");
    assert_eq!(
        world.reflection_probe_streaming,
        ReflectionProbeStreamingMode::Stream
    );
    let source = world
        .reflection_probe_stream
        .clone()
        .expect("a streamed level keeps a tile source");
    let records = world.reflection_probes.as_ref().expect("records decode");
    assert_eq!(records.probes, whole.probes);
    assert_eq!(records.fluid_bindings, whole.fluid_bindings);
    assert_eq!(records.relation, whole.relation);
    assert!(
        records.water.colour.is_empty() && records.water.distances.is_empty(),
        "no tile byte stays in the level"
    );
    assert_eq!(records.water.tile_dimension, EDGE);

    let bytes = whole.to_bytes();
    let prefix_len = ReflectionProbesSection::records_prefix_len(&bytes).unwrap();
    let section_reads = source
        .read_counters()
        .section_bytes(SectionId::ReflectionProbes as u32);
    assert_eq!(
        section_reads, prefix_len,
        "the load read the records prefix and no tile byte"
    );
    assert!(prefix_len < bytes.len() as u64);

    for tile in 0..2u32 {
        let (colour, distance) = source
            .tile_ranges(ReflectionProbeClass::Water, tile)
            .expect("in the water region");
        assert_eq!(
            source.read_file_span(colour).unwrap(),
            whole.colour_tile(ReflectionProbeClass::Water, tile as usize, 0)
        );
        let distance = source.read_file_span(distance).unwrap();
        assert_eq!(
            distance,
            whole.distance_tile(ReflectionProbeClass::Water, tile as usize)
        );
        assert!(ReflectionProbeStreamSource::distance_tile_valid(&distance));
    }
    assert_eq!(
        source.tile_ranges(ReflectionProbeClass::Water, 2),
        None,
        "past the region"
    );
    assert_eq!(source.tile_ranges(ReflectionProbeClass::World, 0), None);
    let (colour, _) = source.tile_ranges(ReflectionProbeClass::Water, 0).unwrap();
    assert!(
        source.read_file_span(colour.start - 1..colour.end).is_err(),
        "a span reaching into the records is refused"
    );
    assert_eq!(
        source.tile_bytes(ReflectionProbeClass::Water),
        u64::from(EDGE * EDGE) * 3,
        "one BC6H mip-0 tile and its f16 distance tile"
    );
}

// A section compiled without a usable id 51 (empty relation, zero bounds),
// or a level without id 51, loads all-resident whole, as before.
#[test]
fn a_level_that_cannot_stream_loads_its_tiles_whole() {
    let unfit = section(ReflectionProbeRelation::default(), 0);
    for (section, with_id51, name) in [
        (&unfit, true, "postretro_test_probe_stream_no_relation.prl"),
        (
            &streamable(),
            false,
            "postretro_test_probe_stream_no_id51.prl",
        ),
    ] {
        let world = load(section, with_id51, name);
        assert_eq!(
            world.reflection_probe_streaming,
            ReflectionProbeStreamingMode::AllResident,
            "{name}"
        );
        assert!(world.reflection_probe_stream.is_none(), "{name}");
        assert_eq!(world.reflection_probes.as_ref(), Some(section), "{name}");
    }
}

// The one rule: `stream` streams a fit level; `all-resident` stays resident
// within its ceilings and streams past one, naming the class's count; a
// level without a usable id 51 is all-resident either way.
#[test]
fn the_residency_rule_streams_fit_levels_and_all_resident_past_a_ceiling() {
    use ReflectionProbeStreamingMode::{AllResident, Stream};
    let fit = streamable();
    assert_eq!(
        select_reflection_probe_residency(Stream, &fit, true),
        ReflectionProbeResidency::Stream {
            past_ceiling: [0, 0]
        }
    );
    assert_eq!(
        select_reflection_probe_residency(AllResident, &fit, true),
        ReflectionProbeResidency::AllResident
    );
    for mode in [Stream, AllResident] {
        assert_eq!(
            select_reflection_probe_residency(mode, &fit, false),
            ReflectionProbeResidency::AllResident
        );
        assert_eq!(
            select_reflection_probe_residency(
                mode,
                &section(ReflectionProbeRelation::default(), 0),
                true
            ),
            ReflectionProbeResidency::AllResident
        );
    }
    let mut past = fit.clone();
    past.probes = (0..=WATER_PROBE_CEILING as u32).map(record).collect();
    assert_eq!(
        select_reflection_probe_residency(AllResident, &past, true),
        ReflectionProbeResidency::Stream {
            past_ceiling: [WATER_PROBE_CEILING + 1, 0]
        }
    );
}
