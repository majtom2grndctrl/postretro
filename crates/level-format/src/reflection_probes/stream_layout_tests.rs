use super::super::*;
use crate::lightmap::IRRADIANCE_FORMAT_BC6H;

fn record(water_tile: u32, world_tile: u32) -> ReflectionProbeRecord {
    ReflectionProbeRecord {
        source_entity: 0,
        box_min: [-1.0; 3],
        box_max: [1.0; 3],
        capture_point: [0.0; 3],
        water_tile,
        world_tile,
        lights: [ReflectionProbeLightShare::UNUSED; REFLECTION_PROBE_LIGHTS_PER_PROBE],
    }
}

fn tiles(dimension: u32, mips: u32, count: usize, seed: u8) -> ReflectionProbeClassTiles {
    let chain = reflection_probe_colour_chain_bytes(IRRADIANCE_FORMAT_BC6H, dimension, mips)
        .expect("a whole BC6H chain");
    ReflectionProbeClassTiles {
        tile_dimension: dimension,
        colour_mip_count: mips,
        colour: (0..count * chain)
            .map(|i| (i as u8).wrapping_add(seed))
            .collect(),
        distances: (0..count * (dimension * dimension) as usize)
            .flat_map(|i| (0x3800u16 + (i % 64) as u16).to_le_bytes())
            .collect(),
    }
}

/// Probe 0 water-only, 1 water and world, 2 world-only: two tiles a class.
fn section() -> ReflectionProbesSection {
    ReflectionProbesSection {
        tile_border: REFLECTION_PROBE_TILE_BORDER,
        atlas_format: IRRADIANCE_FORMAT_BC6H,
        distance_format: REFLECTION_PROBE_DISTANCE_F16_INVERSE_L1,
        water: tiles(16, 1, 2, 3),
        world: tiles(8, 2, 2, 101),
        water_pool_bound: 1,
        world_pool_bound: 2,
        reflection_distance: REFLECTION_DISTANCE_METRES,
        probes: vec![
            record(1, REFLECTION_PROBE_NO_TILE),
            record(0, 1),
            record(REFLECTION_PROBE_NO_TILE, 0),
        ],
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
        world_bindings: vec![
            ReflectionProbeWorldBinding { face: 3, probe: 1 },
            ReflectionProbeWorldBinding { face: 5, probe: 2 },
        ],
        relation: ReflectionProbeRelation {
            offsets: vec![0, 1, 3, 4],
            cells: vec![0, 0, 1, 2],
        },
    }
}

fn split(bytes: &[u8]) -> (&[u8], u64) {
    let len = ReflectionProbesSection::records_prefix_len(&bytes[..REFLECTION_PROBE_HEADER_BYTES])
        .expect("prefix length") as usize;
    (&bytes[..len], bytes.len() as u64)
}

// The records prefix decodes to the whole section's records, bindings and
// relation with no tile byte, and its layout reads back every tile exactly
// as the whole-section decode stores it: the read a stream route makes.
#[test]
fn the_records_prefix_decodes_everything_but_the_tiles_and_locates_each_tile() {
    let whole = section();
    let bytes = whole.to_bytes();
    let (prefix, section_len) = split(&bytes);
    let (records, layout) =
        ReflectionProbesSection::from_records_prefix(prefix, section_len).expect("prefix decodes");
    assert_eq!(records.probes, whole.probes);
    assert_eq!(records.fluid_bindings, whole.fluid_bindings);
    assert_eq!(records.world_bindings, whole.world_bindings);
    assert_eq!(records.relation, whole.relation);
    assert_eq!(records.water_pool_bound, 1);
    assert_eq!(records.world_pool_bound, 2);
    for class in ReflectionProbeClass::ALL {
        let held = records.class_tiles(class);
        assert!(
            held.colour.is_empty() && held.distances.is_empty(),
            "{class}"
        );
        assert_eq!(held.tile_dimension, whole.class_tiles(class).tile_dimension);
        assert_eq!(
            held.colour_mip_count,
            whole.class_tiles(class).colour_mip_count
        );
    }
    assert_eq!(layout.tiles_start(), prefix.len() as u64);
    assert_eq!(layout.tiles_end(), section_len);
    for class in ReflectionProbeClass::ALL {
        let region = layout.region(class);
        assert_eq!(region.count, 2);
        let mips = whole.class_tiles(class).colour_mip_count;
        for tile in 0..2u32 {
            let (colour, distance) = region.tile_ranges(tile).expect("in region");
            let chain = &bytes[colour.start as usize..colour.end as usize];
            let stored: Vec<u8> = (0..mips)
                .flat_map(|mip| whole.colour_tile(class, tile as usize, mip).to_vec())
                .collect();
            assert_eq!(chain, stored.as_slice(), "{class} tile {tile} colour");
            assert_eq!(
                &bytes[distance.start as usize..distance.end as usize],
                whole.distance_tile(class, tile as usize),
                "{class} tile {tile} distance"
            );
            assert!(reflection_probe_distance_tile_valid(
                whole.distance_tile(class, tile as usize)
            ));
        }
        assert_eq!(region.tile_ranges(2), None, "past the region");
    }
}

// The prefix decoder refuses what the whole decoder refuses before the
// tiles, and regions that do not fill the section exactly.
#[test]
fn the_records_prefix_refuses_a_bad_header_and_regions_off_the_section_length() {
    let bytes = section().to_bytes();
    let (prefix, section_len) = split(&bytes);
    for wrong in [section_len - 1, section_len + 1] {
        let error = ReflectionProbesSection::from_records_prefix(prefix, wrong)
            .expect_err("regions off the length");
        assert!(error.to_string().contains("tile regions end"), "{error}");
    }
    let mut v3 = prefix.to_vec();
    v3[0..2].copy_from_slice(&3u16.to_le_bytes());
    assert!(matches!(
        ReflectionProbesSection::from_records_prefix(&v3, section_len),
        Err(ReflectionProbesError::VersionMismatch { version: 3, .. })
    ));
    assert!(
        ReflectionProbesSection::from_records_prefix(&prefix[..prefix.len() - 4], section_len)
            .is_err(),
        "a short prefix is truncated"
    );
}

#[test]
fn a_negative_or_non_finite_distance_texel_fails_the_tile_check() {
    let good = 0x3C00u16.to_le_bytes();
    assert!(reflection_probe_distance_tile_valid(&[good, good].concat()));
    for bad in [0x8000u16, 0xBC00, 0x7C00, 0x7E00] {
        assert!(
            !reflection_probe_distance_tile_valid(&[good, bad.to_le_bytes()].concat()),
            "{bad:#06x}"
        );
    }
}
