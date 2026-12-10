// Section assembly tests: class slicing, tile indices and the world-face distance downsample.
// See: context/lib/testing_guide.md

use postretro_level_format::lightmap::f32_to_f16_bits;
use postretro_level_format::octahedral::irradiance_tile_source_texel;
use postretro_level_format::reflection_probes::{
    REFLECTION_PROBE_NO_TILE, ReflectionProbeClass, ReflectionProbesSection,
};

use postretro_level_format::reflection_probes::ReflectionProbeLightShare;

use super::*;
use crate::reflection_probes::facing::Facing;
use crate::reflection_probes::share::ShareReport;

fn no_shares() -> ProbeShares {
    ProbeShares {
        entries: [ReflectionProbeLightShare::UNUSED; 4],
        report: ShareReport {
            animated_lights: 0,
            covered: 0.0,
            totals: [0.0; 4],
        },
    }
}

fn placed(fluid: bool, world: bool) -> PlacedProbe {
    PlacedProbe {
        source_entity: 3,
        authored: true,
        box_min: [-1.0; 3],
        box_max: [1.0; 3],
        capture_point: [0.0; 3],
        facing: Facing::Up,
        bound_area: 1.0,
        fluid_faces: if fluid { vec![(0, 0)] } else { Vec::new() },
        world_faces: if world { vec![7] } else { Vec::new() },
    }
}

/// A chain of `mips` mips at `tile`, each mip's bytes its own index.
fn chain(tile: ProbeTile, mips: u32) -> Vec<u8> {
    (0..mips)
        .flat_map(|mip| {
            let bytes =
                reflection_probe_tile_bytes(IRRADIANCE_FORMAT_BC6H, tile.mip_dimension(mip))
                    .expect("BC6H");
            std::iter::repeat_n(mip as u8 + 1, bytes)
        })
        .collect()
}

/// An authored distance tile at `tile` whose every texel is `value(x, y)`
/// over the bordered tile, as f16.
fn distance(tile: ProbeTile, value: impl Fn(u32, u32) -> f32) -> Vec<u8> {
    let edge = tile.dimension();
    (0..edge)
        .flat_map(|y| (0..edge).map(move |x| (x, y)))
        .flat_map(|(x, y)| {
            let [ix, iy] = irradiance_tile_source_texel(x, y, edge, 1);
            f32_to_f16_bits(value(ix, iy)).to_le_bytes()
        })
        .collect()
}

fn f16_at(tile: &[u8], edge: u32, x: u32, y: u32) -> f32 {
    let at = ((y * edge + x) * 2) as usize;
    f16_bits_to_f32(u16::from_le_bytes([tile[at], tile[at + 1]]))
}

fn assemble(probes: &[PlacedProbe], tile: ProbeTile) -> ReflectionProbesSection {
    let mut assembly = SectionAssembly::new(probes, tile);
    for probe in probes {
        let colour = chain(tile, probe_colour_mip_count(probe, tile));
        assembly.push(probe, &colour, &distance(tile, |_, _| 0.25));
    }
    let shares = vec![no_shares(); probes.len()];
    assembly.finish(probes, &shares)
}

// AC 11: water-only probes on a glossy level store mip 0 alone; a probe
// binding a world face carries the whole chain its class slices.
#[test]
fn a_water_only_probe_captures_mip_0_alone_even_beside_a_glossy_probe() {
    let tile = ProbeTile::DEFAULT;
    assert_eq!(probe_colour_mip_count(&placed(true, false), tile), 1);
    assert_eq!(probe_colour_mip_count(&placed(true, true), tile), 6);
    assert_eq!(probe_colour_mip_count(&placed(false, true), tile), 6);
}

// AC 11: the world-face class's edge is the authored edge halved per
// minimum-blur mip, its chain the authored chain from that mip down; water
// keeps the authored edge at one mip.
#[test]
fn each_class_takes_its_edge_and_mips_from_the_authored_tile() {
    for (edge, world_edge, world_mips) in [(128, 64, 5), (256, 128, 6), (512, 256, 7)] {
        let tile = ProbeTile::authored(edge).expect("on the menu");
        let section = assemble(&[placed(true, false), placed(false, true)], tile);
        assert_eq!(
            (section.water.tile_dimension, section.water.colour_mip_count),
            (edge, 1)
        );
        assert_eq!(
            (section.world.tile_dimension, section.world.colour_mip_count),
            (world_edge, world_mips),
            "authored {edge}"
        );
        ReflectionProbesSection::from_bytes(&section.to_bytes()).expect("the section decodes");
    }
}

#[test]
fn a_level_without_world_faces_writes_an_empty_world_class() {
    let section = assemble(&[placed(true, false)], ProbeTile::DEFAULT);
    assert_eq!(section.world, ReflectionProbeClassTiles::EMPTY);
    assert_eq!(section.water.tile_dimension, 128);
    assert!(section.relation.is_empty());
    assert_eq!((section.water_pool_bound, section.world_pool_bound), (0, 0));
    assert_eq!(section.reflection_distance, REFLECTION_DISTANCE_METRES);
}

// Water's tile is the chain's mip 0 byte for byte, and the world class's
// chain is the authored chain's mips from the minimum blur down byte for
// byte: the glossy colour the overlay reads is unchanged.
#[test]
fn classes_slice_the_captured_chain_byte_for_byte() {
    let tile = ProbeTile::DEFAULT;
    let probes = [placed(true, true)];
    let colour = chain(tile, 6);
    let mut assembly = SectionAssembly::new(&probes, tile);
    assembly.push(&probes[0], &colour, &distance(tile, |_, _| 0.5));
    let section = assembly.finish(&probes, &[no_shares()]);
    assert_eq!(section.water.colour, colour[..16384]);
    assert_eq!(section.world.colour, colour[16384..]);
    assert!(
        section
            .colour_tile(ReflectionProbeClass::World, 0, 0)
            .iter()
            .all(|&b| b == 2)
    );
    assert!(
        section
            .colour_tile(ReflectionProbeClass::World, 0, 4)
            .iter()
            .all(|&b| b == 6)
    );
}

#[test]
fn tile_indices_permute_over_each_classs_probes_in_record_order() {
    let mut probes = [
        placed(false, true),
        placed(true, false),
        placed(true, true),
        placed(false, true),
        placed(true, false),
    ];
    // Each probe binds faces of its own.
    for (n, probe) in (0u32..).zip(probes.iter_mut()) {
        probe.fluid_faces.iter_mut().for_each(|face| face.1 = n);
        probe.world_faces.iter_mut().for_each(|face| *face = n);
    }
    let section = assemble(&probes, ProbeTile::DEFAULT);
    let indices: Vec<(u32, u32)> = section
        .probes
        .iter()
        .map(|probe| (probe.water_tile, probe.world_tile))
        .collect();
    let none = REFLECTION_PROBE_NO_TILE;
    assert_eq!(
        indices,
        [(none, 0), (0, none), (1, 1), (none, 2), (2, none)]
    );
    assert_eq!(section.tile_count(ReflectionProbeClass::Water), 3);
    assert_eq!(section.tile_count(ReflectionProbeClass::World), 3);
    let decoded =
        ReflectionProbesSection::from_bytes(&section.to_bytes()).expect("the section decodes");
    assert_eq!(decoded, section);
}

#[test]
fn every_footprint_sums_to_one_and_aligned_grids_take_the_2x2_mean() {
    for (source, target) in [(126, 62), (254, 126), (510, 254), (8, 4)] {
        for i in 0..target {
            let weights = footprint(i, source, target);
            let sum: f64 = weights.iter().map(|(_, w)| w).sum();
            assert!((sum - 1.0).abs() < 1e-12, "{source} → {target}, texel {i}");
        }
    }
    assert_eq!(footprint(1, 8, 4), [(2, 0.5), (3, 0.5)]);
}

#[test]
fn a_uniform_distance_tile_keeps_its_value_at_the_world_edge() {
    let tile = ProbeTile::DEFAULT;
    let world = world_distance_tile(&distance(tile, |_, _| 0.125), tile);
    assert_eq!(world.len(), 64 * 64 * 2);
    for y in 0..64 {
        for x in 0..64 {
            assert_eq!(f16_at(&world, 64, x, y), 0.125, "texel ({x}, {y})");
        }
    }
}

// A capture miss stores 0; a world texel whose footprint the capture saw
// nothing across stays a miss, and any hit in it keeps a positive value.
#[test]
fn a_footprint_of_misses_stays_0_and_one_hit_keeps_it_positive() {
    let tile = ProbeTile::DEFAULT;
    let authored = distance(tile, |x, y| if (x, y) == (10, 10) { 1.0e-4 } else { 0.0 });
    let world = world_distance_tile(&authored, tile);
    // Authored interior 10 lies in world interior 4 (spanning 8.13..10.16).
    assert!(f16_at(&world, 64, 1 + 4, 1 + 4) > 0.0);
    assert_eq!(f16_at(&world, 64, 1 + 20, 1 + 20), 0.0);
}

// The border wraps by the octahedral rule at the world edge, so bilinear
// taps at the interior's rim read across the fold as the authored tile's do.
#[test]
fn the_world_distance_tiles_border_wraps_by_the_octahedral_rule() {
    let tile = ProbeTile::DEFAULT;
    let world = world_distance_tile(
        &distance(tile, |x, y| (1 + x + 126 * y) as f32 * 1e-3),
        tile,
    );
    for y in 0..64 {
        for x in 0..64 {
            let [ix, iy] = irradiance_tile_source_texel(x, y, 64, 1);
            assert_eq!(
                f16_at(&world, 64, x, y).to_bits(),
                f16_at(&world, 64, ix + 1, iy + 1).to_bits(),
                "border ({x}, {y})"
            );
        }
    }
}

// Inverse L1 distance is affine across an octant on a plane; the footprint
// mean of an affine field is its value at the footprint's centre, so a wall
// the authored tile reconstructs stays on the same plane at the world edge.
#[test]
fn an_affine_distance_field_keeps_its_value_at_each_world_texel_centre() {
    let tile = ProbeTile::DEFAULT;
    let field = |u: f64, v: f64| 0.2 + 0.1 * u + 0.05 * v;
    let authored = distance(tile, |x, y| {
        field((x as f64 + 0.5) / 126.0, (y as f64 + 0.5) / 126.0) as f32
    });
    let world = world_distance_tile(&authored, tile);
    for (x, y) in [(0, 0), (13, 40), (61, 61), (31, 7)] {
        let expected = field((x as f64 + 0.5) / 62.0, (y as f64 + 0.5) / 62.0);
        let got = f64::from(f16_at(&world, 64, x + 1, y + 1));
        // f16 holds about three decimal digits.
        assert!(
            (got - expected).abs() < 5e-4,
            "({x}, {y}): {got} vs {expected}"
        );
    }
}
