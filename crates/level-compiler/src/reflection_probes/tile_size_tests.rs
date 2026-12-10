// Authored tile size: a compiled section at every menu size decodes with its header's size, and the size keys the stage.
// See: context/lib/resource_management.md §5 · build_pipeline.md §Compiler pipeline step 14

use postretro_level_format::lightmap::IRRADIANCE_FORMAT_BC6H;
use postretro_level_format::reflection_probes::{
    REFLECTION_PROBE_DISTANCE_F16_INVERSE_L1, ReflectionProbeClass, ReflectionProbeClassTiles,
    ReflectionProbesSection, reflection_probe_colour_chain_bytes,
    reflection_probe_distance_tile_bytes,
};

use super::tests::{lit_floor_room, pool, with_inputs_at};
use super::tile::ProbeTile;
use super::*;

/// The pool room's section captured at `tile`.
fn bake_at(tile: ProbeTile) -> ReflectionProbesSection {
    let room = lit_floor_room([200, 40, 40, 255]);
    with_inputs_at(&room, &pool(), tile, |inputs| {
        bake_or_load_reflection_probes(inputs, None, &BakeControl::unrestricted())
            .unwrap()
            .section
            .expect("the pool keeps its probe")
    })
}

#[test]
fn a_compiled_section_decodes_with_its_header_size_at_each_tile() {
    for edge in ProbeTile::AUTHORED {
        let tile = ProbeTile::authored(edge).expect("a menu size");
        let section = bake_at(tile);
        assert_eq!(section.water.tile_dimension, edge);
        let decoded = ReflectionProbesSection::from_bytes(&section.to_bytes())
            .unwrap_or_else(|e| panic!("{edge}²: {e}"));
        assert_eq!(
            decoded.water.tile_dimension, edge,
            "the header carries the size"
        );
        // The pool binds only water: mip 0 alone, and no world-face class.
        assert_eq!(decoded.water.colour_mip_count, 1);
        assert_eq!(decoded.world, ReflectionProbeClassTiles::EMPTY);
        let probes = decoded.tile_count(ReflectionProbeClass::Water);
        assert_eq!(probes, decoded.probes.len());
        assert_eq!(
            decoded.water.colour.len(),
            probes * reflection_probe_colour_chain_bytes(IRRADIANCE_FORMAT_BC6H, edge, 1).unwrap(),
            "{edge}²: colour tiles at the header's size"
        );
        assert_eq!(
            decoded.water.distances.len(),
            probes
                * reflection_probe_distance_tile_bytes(
                    REFLECTION_PROBE_DISTANCE_F16_INVERSE_L1,
                    edge
                )
                .unwrap(),
            "{edge}²: distance tiles at the header's size"
        );
        assert_eq!(decoded, section);
    }
}

#[test]
fn the_tile_size_keys_the_stage() {
    let room = lit_floor_room([200, 40, 40, 255]);
    let keys: Vec<String> = ProbeTile::AUTHORED
        .into_iter()
        .map(|edge| {
            with_inputs_at(
                &room,
                &pool(),
                ProbeTile::authored(edge).unwrap(),
                super::tests::probe_key_of,
            )
        })
        .collect();
    assert_ne!(keys[0], keys[1]);
    assert_ne!(keys[1], keys[2]);
    assert_ne!(keys[0], keys[2]);
}

#[test]
fn the_menu_holds_128_256_and_512_and_cycles_both_ways() {
    assert_eq!(ProbeTile::AUTHORED, [128, 256, 512]);
    assert_eq!(ProbeTile::DEFAULT.dimension(), 128);
    for edge in [0, 4, 64, 127, 129, 1024, 2048] {
        assert_eq!(ProbeTile::authored(edge), None, "{edge}");
    }
    let tile = ProbeTile::DEFAULT;
    assert_eq!(tile.cycle(1).dimension(), 256);
    assert_eq!(tile.cycle(2).dimension(), 512);
    assert_eq!(tile.cycle(3).dimension(), 128);
    assert_eq!(tile.cycle(-1).dimension(), 512);
}
