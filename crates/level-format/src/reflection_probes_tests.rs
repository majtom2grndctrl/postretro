use super::*;
use crate::SectionId;

fn share(roster_index: u32) -> ReflectionProbeLightShare {
    let mut shares = [[0.0; 3]; REFLECTION_PROBE_LOBE_COUNT];
    for (l, lobe) in shares.iter_mut().enumerate() {
        *lobe = [0.1 * l as f32, 0.5, 1.0];
    }
    ReflectionProbeLightShare {
        roster_index,
        reference: [2.0, 1.0, 0.0],
        shares,
    }
}

fn probe(source_entity: u32, water_tile: u32, world_tile: u32) -> ReflectionProbeRecord {
    let mut lights = [ReflectionProbeLightShare::UNUSED; REFLECTION_PROBE_LIGHTS_PER_PROBE];
    lights[0] = share(3);
    lights[1] = share(0);
    ReflectionProbeRecord {
        source_entity,
        box_min: [-4.0, -1.0, -4.0],
        box_max: [4.0, 3.0, 4.0],
        capture_point: [0.5, -0.998, 0.25],
        water_tile,
        world_tile,
        lights,
    }
}

const WORLD_EDGE: u32 = REFLECTION_PROBE_TILE_DIMENSION >> REFLECTION_PROBE_WORLD_FIRST_MIP;
const WORLD_MIPS: u32 = 5;

fn class_tiles(dimension: u32, mips: u32, count: usize, seed: usize) -> ReflectionProbeClassTiles {
    let chain = reflection_probe_colour_chain_bytes(IRRADIANCE_FORMAT_BC6H, dimension, mips)
        .expect("a whole BC6H chain");
    ReflectionProbeClassTiles {
        tile_dimension: dimension,
        colour_mip_count: mips,
        colour: (0..count * chain)
            .map(|i| ((i + seed) % 251) as u8)
            .collect(),
        distances: reflection_probe_zero_distances(count, dimension),
    }
}

/// Three probes, one of each kind: 0 water-only, 1 binding water and a world
/// face, 2 world-only. Water tiles 0..2 and world tiles 0..2 each permute
/// over their class's probes.
fn section() -> ReflectionProbesSection {
    ReflectionProbesSection {
        tile_border: REFLECTION_PROBE_TILE_BORDER,
        atlas_format: IRRADIANCE_FORMAT_BC6H,
        distance_format: REFLECTION_PROBE_DISTANCE_F16_INVERSE_L1,
        water: class_tiles(REFLECTION_PROBE_TILE_DIMENSION, 1, 2, 0),
        world: class_tiles(WORLD_EDGE, WORLD_MIPS, 2, 7),
        water_pool_bound: 2,
        world_pool_bound: 1,
        reflection_distance: REFLECTION_DISTANCE_METRES,
        probes: vec![
            probe(7, 1, REFLECTION_PROBE_NO_TILE),
            probe(2, 0, 1),
            probe(0, REFLECTION_PROBE_NO_TILE, 0),
        ],
        fluid_bindings: vec![
            ReflectionProbeFluidBinding {
                volume: 0,
                face: 2,
                probe: 1,
            },
            ReflectionProbeFluidBinding {
                volume: 3,
                face: 0,
                probe: 0,
            },
            ReflectionProbeFluidBinding {
                volume: 3,
                face: 1,
                probe: 0,
            },
        ],
        world_bindings: vec![
            ReflectionProbeWorldBinding { face: 4, probe: 2 },
            ReflectionProbeWorldBinding { face: 9, probe: 1 },
            ReflectionProbeWorldBinding { face: 10, probe: 2 },
        ],
        relation: ReflectionProbeRelation {
            offsets: vec![0, 2, 3, 6],
            cells: vec![2, 5, 5, 0, 1, 7],
        },
    }
}

fn refusal(section: &ReflectionProbesSection) -> String {
    refusal_error(section).to_string()
}

fn refusal_error(section: &ReflectionProbesSection) -> ReflectionProbesError {
    ReflectionProbesSection::from_bytes(&section.to_bytes()).expect_err("section must be refused")
}

fn with_version(version: u16) -> Vec<u8> {
    let mut bytes = section().to_bytes();
    bytes[0..2].copy_from_slice(&version.to_le_bytes());
    bytes
}

#[test]
fn reflection_probes_section_is_registered_as_id_54() {
    assert_eq!(SectionId::from_u32(54), Some(SectionId::ReflectionProbes));
    assert_eq!(SectionId::ReflectionProbes as u32, 54);
}

#[test]
fn reflection_probes_round_trip_every_field_class_and_relation() {
    let section = section();
    let bytes = section.to_bytes();
    assert_eq!(bytes.len(), section.byte_len());
    let decoded = ReflectionProbesSection::from_bytes(&bytes).expect("valid section decodes");
    assert_eq!(decoded, section);
    assert_eq!(decoded.relation.cells_of(0), &[2, 5]);
    assert_eq!(decoded.relation.cells_of(1), &[5]);
    assert_eq!(decoded.relation.cells_of(2), &[0, 1, 7]);
    assert_eq!(decoded.tile_count(ReflectionProbeClass::Water), 2);
    assert_eq!(decoded.tile_count(ReflectionProbeClass::World), 2);
    assert_eq!(decoded.probes[0].tile(ReflectionProbeClass::World), None);
    assert_eq!(decoded.probes[1].tile(ReflectionProbeClass::Water), Some(0));
}

// Each class's tiles sit in index order at fixed offsets: the water region's
// one-mip tiles, then the world region's halved-edge chains, each mip in
// sequence.
#[test]
fn each_class_reads_its_tiles_by_offset_arithmetic() {
    let section = section();
    let water = 16384;
    assert_eq!(
        section.colour_tile(ReflectionProbeClass::Water, 1, 0),
        &section.water.colour[water..2 * water]
    );
    // 64² to 4²: 4096 + 1024 + 256 + 64 + 16.
    let chain = 5456;
    assert_eq!(
        section.world.colour_chain_bytes(IRRADIANCE_FORMAT_BC6H),
        Some(chain)
    );
    assert_eq!(
        section.colour_tile(ReflectionProbeClass::World, 0, 0),
        &section.world.colour[..4096]
    );
    assert_eq!(
        section.colour_tile(ReflectionProbeClass::World, 1, 2),
        &section.world.colour[chain + 4096 + 1024..chain + 4096 + 1024 + 256]
    );
    let distance = (WORLD_EDGE * WORLD_EDGE * 2) as usize;
    assert_eq!(
        section.distance_tile(ReflectionProbeClass::World, 1).len(),
        distance
    );
    assert_eq!(
        section.distance_tile(ReflectionProbeClass::Water, 1),
        &section.water.distances[2 * 16384..4 * 16384]
    );
}

// A level without a usable id 51 writes an offset table of zeros and no
// entries; it decodes as the empty relation.
#[test]
fn an_empty_relation_round_trips_as_a_table_of_zeros() {
    let mut section = section();
    section.relation = ReflectionProbeRelation::default();
    section.water_pool_bound = 0;
    section.world_pool_bound = 0;
    let bytes = section.to_bytes();
    assert_eq!(bytes.len(), section.byte_len());
    let decoded = ReflectionProbesSection::from_bytes(&bytes).expect("an empty relation decodes");
    assert_eq!(decoded, section);
    assert!(decoded.relation.is_empty());
    assert_eq!(decoded.relation.cells_of(1), &[] as &[u32]);

    // An all-zero table written out explicitly is the same empty relation.
    let mut explicit = section.clone();
    explicit.relation.offsets = vec![0; 4];
    let decoded = ReflectionProbesSection::from_bytes(&explicit.to_bytes())
        .expect("an explicit table of zeros decodes");
    assert_eq!(decoded.relation, ReflectionProbeRelation::default());
}

// Only an empty relation with both bounds 0 means a level without a usable
// id 51; an empty relation beside any bound is refused, naming the section,
// rather than streamed against a relation that names no cell.
#[test]
fn an_empty_relation_with_a_non_zero_bound_is_refused_naming_the_section() {
    for (water, world) in [(2, 0), (0, 1), (2, 1)] {
        let mut section = section();
        section.relation = ReflectionProbeRelation::default();
        section.water_pool_bound = water;
        section.world_pool_bound = world;
        let error = refusal_error(&section);
        assert_eq!(
            error,
            ReflectionProbesError::EmptyRelationWithBound { water, world }
        );
        assert!(
            error
                .to_string()
                .starts_with("ReflectionProbesEmptyRelationWithBound: "),
            "{error}"
        );
    }
}

// A section whose probes are all of one class writes the other class's edge
// and mip count as 0 and 0, with empty regions.
#[test]
fn a_one_class_section_round_trips_with_the_other_class_empty() {
    let mut section = section();
    section.probes = vec![
        probe(7, 0, REFLECTION_PROBE_NO_TILE),
        probe(8, 1, REFLECTION_PROBE_NO_TILE),
    ];
    section.fluid_bindings[0].probe = 0;
    section.fluid_bindings[1].probe = 1;
    section.fluid_bindings[2].probe = 1;
    section.world_bindings.clear();
    section.world = ReflectionProbeClassTiles::EMPTY;
    section.world_pool_bound = 0;
    section.relation = ReflectionProbeRelation {
        offsets: vec![0, 1, 2],
        cells: vec![2, 5],
    };
    let decoded = ReflectionProbesSection::from_bytes(&section.to_bytes())
        .expect("a water-only section decodes");
    assert_eq!(decoded, section);
    assert_eq!(decoded.tile_count(ReflectionProbeClass::World), 0);
}

// S7: a section built before the relation (version 3) is refused, naming a
// rebuild, as version 2 is.
#[test]
fn versions_two_and_three_are_refused_naming_a_rebuild() {
    for version in [2u16, 3] {
        let error = ReflectionProbesSection::from_bytes(&with_version(version))
            .expect_err("an older version is refused");
        assert_eq!(
            error,
            ReflectionProbesError::VersionMismatch {
                version,
                expected: 4
            }
        );
        let message = error.to_string();
        assert!(
            message.starts_with(&format!(
                "ReflectionProbesVersionMismatch: version {version}, expected 4"
            )) && message.contains("re-bake the level"),
            "{message}"
        );
    }
}

// An ancient version names a re-bake; a later one names an engine older
// than the file, never a re-bake.
#[test]
fn a_later_or_ancient_version_is_refused_with_the_named_version_error() {
    for (version, remedy) in [
        (1u16, "re-bake the level"),
        (
            REFLECTION_PROBES_VERSION + 1,
            "this engine is older than the file; update the engine",
        ),
    ] {
        let message = ReflectionProbesSection::from_bytes(&with_version(version))
            .expect_err("another version is refused")
            .to_string();
        assert!(
            message.starts_with(&format!(
                "ReflectionProbesVersionMismatch: version {version}, expected 4"
            )) && message.ends_with(remedy),
            "{message}"
        );
        assert_eq!(
            message.contains("re-bake"),
            version < REFLECTION_PROBES_VERSION,
            "{message}"
        );
    }
}

#[test]
fn a_tile_index_past_its_region_is_refused_naming_the_section() {
    let mut water = section();
    water.probes[0].water_tile = 2;
    assert_eq!(
        refusal_error(&water),
        ReflectionProbesError::TileIndexPastRegion {
            class: ReflectionProbeClass::Water,
            probe: 0,
            tile: 2,
            count: 2,
        }
    );
    assert!(
        refusal(&water).starts_with(
            "ReflectionProbesTileIndexPastRegion: probe 0's water tile 2 is past the 2 water tiles"
        ),
        "{}",
        refusal(&water)
    );

    let mut world = section();
    world.probes[2].world_tile = 9;
    assert_eq!(
        refusal_error(&world),
        ReflectionProbesError::TileIndexPastRegion {
            class: ReflectionProbeClass::World,
            probe: 2,
            tile: 9,
            count: 2,
        }
    );
}

#[test]
fn a_tile_index_reused_within_a_class_is_refused() {
    let mut world = section();
    world.probes[2].world_tile = 1;
    assert_eq!(
        refusal_error(&world),
        ReflectionProbesError::TileIndexReused {
            class: ReflectionProbeClass::World,
            probe: 2,
            tile: 1,
        }
    );
    assert!(refusal(&world).starts_with("ReflectionProbesTileIndexReused:"));

    // The same index in two classes is two tiles, not a reuse.
    let shared = section();
    assert_eq!(shared.probes[1].water_tile, 0);
    assert_eq!(shared.probes[2].world_tile, 0);
    ReflectionProbesSection::from_bytes(&shared.to_bytes()).expect("one index per class loads");
}

// A record's class tiles and its bindings agree: a tile in a class it binds
// no face of would take a slot no reader uses, and a bound face without a
// tile would read nothing.
#[test]
fn a_tile_in_a_class_its_probe_binds_no_face_of_is_refused() {
    let mut extra = section();
    extra.probes[0].world_tile = 2;
    extra.world = class_tiles(WORLD_EDGE, WORLD_MIPS, 3, 7);
    assert!(
        refusal(&extra).contains("probe 0 holds a world tile but binds no world face"),
        "{}",
        refusal(&extra)
    );

    let mut missing = section();
    missing.world_bindings[1].probe = 0;
    assert!(
        refusal(&missing).contains("probe 0 binds a world face but holds no world tile"),
        "{}",
        refusal(&missing)
    );
}

// A record set naming more or fewer tiles than a region holds reads past it
// or leaves bytes behind; either names the section.
#[test]
fn class_tile_counts_not_matching_their_regions_are_refused() {
    let mut short = section();
    short.world.colour.truncate(short.world.colour.len() - 16);
    assert!(
        refusal(&short).contains("ReflectionProbesTruncated: truncated world"),
        "{}",
        refusal(&short)
    );

    let mut long = section();
    long.world.distances.extend_from_slice(&[0, 0]);
    assert!(
        refusal(&long).contains("trailing bytes"),
        "{}",
        refusal(&long)
    );

    let mut truncated = section().to_bytes();
    truncated.truncate(truncated.len() - 1);
    let message = ReflectionProbesSection::from_bytes(&truncated)
        .expect_err("a short last region is refused")
        .to_string();
    assert!(
        message.contains("ReflectionProbesTruncated: truncated world distance region"),
        "{message}"
    );
}

#[test]
fn a_relation_offset_table_not_monotone_or_not_ending_at_the_entries_is_refused() {
    let mut falling = section();
    falling.relation.offsets = vec![0, 3, 2, 6];
    let message = refusal(&falling);
    assert!(
        message.starts_with("ReflectionProbesRelationOffsets:")
            && message.contains("falls below its start"),
        "{message}"
    );

    let mut short = section();
    short.relation.offsets = vec![0, 2, 3, 5];
    let message = refusal(&short);
    assert!(
        message.starts_with("ReflectionProbesRelationOffsets:")
            && message.contains("ends at 5, not the 6 entries"),
        "{message}"
    );

    let mut late_start = section();
    late_start.relation.offsets = vec![1, 2, 3, 6];
    assert!(refusal(&late_start).contains("starts at 1, not 0"));
}

#[test]
fn a_probes_cells_not_strictly_ascending_are_refused() {
    let mut repeated = section();
    repeated.relation.cells = vec![2, 2, 5, 0, 1, 7];
    assert_eq!(
        refusal_error(&repeated),
        ReflectionProbesError::RelationCellOrder { probe: 0, cell: 2 }
    );

    let mut descending = section();
    descending.relation.cells = vec![2, 5, 5, 0, 7, 1];
    assert!(refusal(&descending).starts_with("ReflectionProbesRelationCellOrder: probe 2"));

    // Two probes may list one cell: only within a probe must cells ascend.
    let section = section();
    assert_eq!(
        section.relation.cells_of(0)[1],
        section.relation.cells_of(1)[0]
    );
    ReflectionProbesSection::from_bytes(&section.to_bytes()).expect("a shared cell loads");
}

#[test]
fn a_relation_cell_past_the_cell_count_is_refused_by_the_loader_check() {
    let section = section();
    section
        .validate_relation(8)
        .expect("cells 0..=7 lie inside 8");
    let error = section
        .validate_relation(7)
        .expect_err("cell 7 is past 7 cells");
    assert_eq!(
        error,
        ReflectionProbesError::RelationCellPastCount {
            probe: 2,
            cell: 7,
            cell_count: 7
        }
    );
    assert!(
        error
            .to_string()
            .starts_with("ReflectionProbesRelationCellPastCount: probe 2 names cell 7"),
        "{error}"
    );
    ReflectionProbeRelation::default()
        .check_cells(0)
        .expect("an empty relation names no cell");
}

#[test]
fn a_pool_bound_past_its_class_is_refused() {
    let mut bound = section();
    bound.world_pool_bound = 3;
    assert!(refusal(&bound).contains("world pool bound 3 is past the 2 world tiles"));
}

#[test]
fn a_colour_mip_count_of_zero_or_under_one_block_is_refused() {
    for count in [0, 6 + 1, 40] {
        let mut section = section();
        section.water.colour_mip_count = count;
        let error = refusal_error(&section);
        assert_eq!(
            error,
            ReflectionProbesError::ColourMipCount {
                count,
                tile_dimension: 128
            }
        );
        assert!(
            error
                .to_string()
                .starts_with("ReflectionProbesColourMipCount:"),
            "{error}"
        );
    }
    let mut world = section();
    world.world.colour_mip_count = 6;
    assert_eq!(
        refusal_error(&world),
        ReflectionProbesError::ColourMipCount {
            count: 6,
            tile_dimension: 64
        }
    );
    // 128 → 4 is six mips, the last one block.
    assert!(reflection_probe_colour_mips_valid(128, 6));
    assert!(!reflection_probe_colour_mips_valid(128, 7));
    // 12 halves to 6, not whole blocks.
    assert!(reflection_probe_colour_mips_valid(12, 1));
    assert!(!reflection_probe_colour_mips_valid(12, 2));
    assert!(!reflection_probe_colour_mips_valid(128, u32::MAX));
    assert!(!reflection_probe_colour_mips_valid(1024, 31));
}

#[test]
fn a_bc6h_capture_tile_at_the_engine_size_is_16_kib() {
    assert_eq!(
        reflection_probe_tile_bytes(IRRADIANCE_FORMAT_BC6H, REFLECTION_PROBE_TILE_DIMENSION),
        Some(16 * 1024)
    );
    assert_eq!(
        reflection_probe_tile_bytes(IRRADIANCE_FORMAT_RGBA16F, 4),
        Some(128)
    );
    assert_eq!(reflection_probe_tile_bytes(9, 128), None);
}

#[test]
fn a_share_entry_holding_the_reserved_value_loads() {
    let mut section = section();
    section.probes[0].lights =
        [ReflectionProbeLightShare::UNUSED; REFLECTION_PROBE_LIGHTS_PER_PROBE];
    let decoded = ReflectionProbesSection::from_bytes(&section.to_bytes()).expect("reserved loads");
    assert!(
        decoded.probes[0]
            .lights
            .iter()
            .all(|light| !light.is_used())
    );
}

#[test]
fn a_binding_past_the_probe_count_is_refused() {
    let mut fluid = section();
    fluid.fluid_bindings[2].probe = 3;
    assert_eq!(
        refusal_error(&fluid),
        ReflectionProbesError::BindingProbePastCount {
            list: BindingList::Fluid,
            index: 2,
            probe: 3,
            probe_count: 3
        }
    );
    assert!(refusal(&fluid).contains("fluid binding 2 names probe 3, past the 3 probes"));

    let mut world = section();
    world.world_bindings[1].probe = 7;
    assert_eq!(
        refusal_error(&world),
        ReflectionProbesError::BindingProbePastCount {
            list: BindingList::World,
            index: 1,
            probe: 7,
            probe_count: 3
        }
    );
}

#[test]
fn a_face_bound_twice_is_refused() {
    let mut fluid = section();
    fluid.fluid_bindings[2].face = 0;
    assert_eq!(
        refusal_error(&fluid),
        ReflectionProbesError::FluidFaceBoundTwice { volume: 3, face: 0 }
    );
    assert!(refusal(&fluid).contains("volume 3 face 0 is bound twice"));

    let mut world = section();
    world.world_bindings[2].face = 9;
    assert_eq!(
        refusal_error(&world),
        ReflectionProbesError::WorldFaceBoundTwice { face: 9 }
    );
}

#[test]
fn bindings_out_of_canonical_order_are_refused() {
    let mut fluid = section();
    fluid.fluid_bindings.swap(0, 1);
    assert_eq!(
        refusal_error(&fluid),
        ReflectionProbesError::FluidBindingOrder {
            index: 1,
            volume: 0,
            face: 2
        }
    );

    let mut world = section();
    world.world_bindings.swap(1, 2);
    assert_eq!(
        refusal_error(&world),
        ReflectionProbesError::WorldBindingOrder { index: 2, face: 9 }
    );
}

#[test]
fn a_section_binding_nothing_and_holding_no_tile_round_trips() {
    let mut section = section();
    section.fluid_bindings.clear();
    section.world_bindings.clear();
    for probe in &mut section.probes {
        probe.water_tile = REFLECTION_PROBE_NO_TILE;
        probe.world_tile = REFLECTION_PROBE_NO_TILE;
    }
    section.water.colour.clear();
    section.water.distances.clear();
    section.world = ReflectionProbeClassTiles::EMPTY;
    section.water_pool_bound = 0;
    section.world_pool_bound = 0;
    let decoded = ReflectionProbesSection::from_bytes(&section.to_bytes())
        .expect("a section binding nothing decodes");
    assert_eq!(decoded, section);
}

#[test]
fn a_world_face_past_the_geometry_face_count_is_refused_by_name() {
    let section = section();
    section
        .check_world_faces(11)
        .expect("faces 4, 9 and 10 lie inside 11");
    let error = section
        .check_world_faces(10)
        .expect_err("face 10 is past 10 faces");
    assert_eq!(
        error,
        ReflectionProbesError::WorldFacePastGeometry {
            index: 2,
            face: 10,
            face_count: 10
        }
    );
    assert!(
        error
            .to_string()
            .starts_with("ReflectionProbesWorldFacePastGeometry:"),
        "{error}"
    );
}

#[test]
fn malformed_headers_are_refused() {
    let mut zero_probes = section();
    zero_probes.probes.clear();
    zero_probes.fluid_bindings.clear();
    zero_probes.world_bindings.clear();
    zero_probes.water.colour.clear();
    zero_probes.water.distances.clear();
    zero_probes.world = ReflectionProbeClassTiles::EMPTY;
    zero_probes.water_pool_bound = 0;
    zero_probes.world_pool_bound = 0;
    zero_probes.relation = ReflectionProbeRelation::default();
    assert!(refusal(&zero_probes).contains("no probes"));

    let mut border = section();
    border.tile_border = 0;
    assert!(refusal(&border).contains("tile border 0"));

    let mut dimension = section();
    dimension.water.tile_dimension = 130;
    assert!(refusal(&dimension).contains("water tile dimension 130"));

    let mut world_dimension = section();
    world_dimension.world.tile_dimension = 0;
    assert!(
        refusal(&world_dimension).contains("world tile dimension 0"),
        "{}",
        refusal(&world_dimension)
    );

    let mut format = section();
    format.atlas_format = 9;
    assert!(refusal(&format).contains("unknown atlas format 9"));

    let mut negative = section();
    negative.reflection_distance = -1.0;
    assert!(refusal(&negative).contains("reflection distance -1 is negative"));

    let mut nan = section();
    nan.reflection_distance = f32::NAN;
    assert!(refusal(&nan).contains("reflection distance is not finite"));

    let mut bytes = section().to_bytes();
    // K sits after version, water dimension, border, atlas format, water
    // colour mip count and distance format.
    bytes[22..26].copy_from_slice(&5u32.to_le_bytes());
    let message = ReflectionProbesSection::from_bytes(&bytes)
        .expect_err("another K is refused")
        .to_string();
    assert!(message.contains("5 lights × 6 lobes"), "{message}");

    let mut bytes = section().to_bytes();
    bytes[26..30].copy_from_slice(&5u32.to_le_bytes());
    let message = ReflectionProbesSection::from_bytes(&bytes)
        .expect_err("five lobes are refused")
        .to_string();
    assert!(message.contains("4 lights × 5 lobes"), "{message}");
}

#[test]
fn malformed_probes_are_refused() {
    let mut outside = section();
    outside.probes[0].capture_point[1] = -1.5;
    assert!(refusal(&outside).contains("capture point lies outside its box"));

    let mut inverted = section();
    inverted.probes[0].box_min[0] = 5.0;
    assert!(refusal(&inverted).contains("box min exceeds max"));

    let mut share_range = section();
    share_range.probes[0].lights[0].shares[2][1] = 1.5;
    assert!(refusal(&share_range).contains("lobe 2 share lies outside 0..=1"));

    let mut stale = section();
    stale.probes[0].lights[3].reference = [1.0; 3];
    assert!(refusal(&stale).contains("light 3 is unused but carries values"));
}

// Two used entries naming one light would count its change twice in the
// ratio. The same light in two probes is ordinary: the fixture names lights
// 3 and 0 in every probe.
#[test]
fn a_light_named_twice_in_one_probe_is_refused() {
    let mut twice = section();
    twice.probes[1].lights[2] = share(3);
    let message = refusal(&twice);
    assert!(
        message.starts_with("ReflectionProbesInvalid:")
            && message.contains("probe 1 lights 0 and 2 both name animated light 3"),
        "{message}"
    );

    let shared = section();
    assert_eq!(shared.probes[0].lights[0].roster_index, 3);
    assert_eq!(shared.probes[1].lights[0].roster_index, 3);
    ReflectionProbesSection::from_bytes(&shared.to_bytes())
        .expect("one light shared by two probes loads");
}

#[test]
fn distance_tiles_round_trip_beside_each_classs_colour_tiles() {
    let mut section = section();
    let texels = |edge: u32| (edge * edge) as usize;
    // f16 bits from 0 (no surface) up through ordinary positive values.
    section.water.distances = (0..2 * texels(128))
        .flat_map(|i| ((i % 0x3C00) as u16).to_le_bytes())
        .collect();
    section.world.distances = (0..2 * texels(WORLD_EDGE))
        .flat_map(|i| ((i % 0x3000) as u16).to_le_bytes())
        .collect();
    let decoded = ReflectionProbesSection::from_bytes(&section.to_bytes())
        .expect("a section with distances decodes");
    assert_eq!(decoded, section);
    assert_eq!(
        decoded.distance_tile(ReflectionProbeClass::World, 1),
        &section.world.distances[2 * texels(WORLD_EDGE)..4 * texels(WORLD_EDGE)]
    );
}

#[test]
fn malformed_distance_payloads_are_refused() {
    let mut format = section();
    format.distance_format = 7;
    assert!(refusal(&format).contains("unknown distance format 7"));

    let mut negative = section();
    negative.water.distances[2..4].copy_from_slice(&0xBC00u16.to_le_bytes());
    assert!(
        refusal(&negative)
            .contains("water distance region holds a negative or non-finite value at texel 1")
    );

    let mut infinite = section();
    infinite.world.distances[0..2].copy_from_slice(&0x7C00u16.to_le_bytes());
    assert!(
        refusal(&infinite)
            .contains("world distance region holds a negative or non-finite value at texel 0")
    );
}

// The authored tile size does not move this: polished glossy faces read mip 1
// at the least, so they sharpen as the tile grows. Changing it changes every
// glossy face's blur at every tile size, and the world-face class's edge. The
// pin is exact on purpose, so the comparison is on bits.
#[test]
fn min_blur_mip_holds_its_pinned_value() {
    assert_eq!(REFLECTION_PROBE_MIN_BLUR_MIP.to_bits(), 1.0f32.to_bits());
    assert_eq!(REFLECTION_PROBE_WORLD_FIRST_MIP, 1);
}

// Owner ruling, 2026-12-09: 24 m "for the start", fading over 18–24 m. The
// compiler writes the distance into the header; the runtime reads it there.
#[test]
fn reflection_distance_holds_its_pinned_value() {
    assert_eq!(REFLECTION_DISTANCE_METRES.to_bits(), 24.0f32.to_bits());
    assert_eq!(
        REFLECTION_DISTANCE_METRES * REFLECTION_DISTANCE_FADE_START_FRACTION,
        18.0
    );
}

// A level may hold any number of probes: streaming serves a class past its
// pool's slot ceiling, so the decoder bounds neither the probe count by the
// old level cap nor a class's tiles by its ceiling (reflection-probe
// streaming, AC 15).
#[test]
fn more_probes_than_the_level_cap_and_each_ceiling_decode() {
    let water = WATER_PROBE_CEILING + 1;
    let world = WORLD_PROBE_CEILING + 1;
    assert!(water + world > LEVEL_PROBE_CAP);
    let probes: Vec<ReflectionProbeRecord> = (0..water)
        .map(|i| probe(1, i as u32, REFLECTION_PROBE_NO_TILE))
        .chain((0..world).map(|i| probe(0, REFLECTION_PROBE_NO_TILE, i as u32)))
        .collect();
    let section = ReflectionProbesSection {
        water: class_tiles(4, 1, water, 0),
        world: class_tiles(4, 1, world, 3),
        water_pool_bound: 3,
        world_pool_bound: 5,
        fluid_bindings: (0..water as u32)
            .map(|probe| ReflectionProbeFluidBinding {
                volume: 0,
                face: probe,
                probe,
            })
            .collect(),
        world_bindings: (0..world as u32)
            .map(|i| ReflectionProbeWorldBinding {
                face: i,
                probe: water as u32 + i,
            })
            .collect(),
        relation: ReflectionProbeRelation {
            offsets: (0..=(water + world) as u32).collect(),
            cells: vec![0; water + world],
        },
        probes,
        ..section()
    };
    let decoded = ReflectionProbesSection::from_bytes(&section.to_bytes())
        .expect("a section past the level cap and both ceilings decodes");
    assert_eq!(decoded.probes.len(), water + world);
    assert_eq!(decoded.tile_count(ReflectionProbeClass::Water), water);
    assert_eq!(decoded.tile_count(ReflectionProbeClass::World), world);
}
