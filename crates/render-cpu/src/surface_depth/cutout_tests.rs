use super::*;
use crate::surface_depth::{
    SURFACE_DEPTH_FADE_LOD_RANGE, SURFACE_DEPTH_FADE_LOD_START, SURFACE_DEPTH_HAS_DEPTH_BIT,
    SURFACE_DEPTH_MAX_STEPS, SurfaceDepthField, SurfaceDepthQuality, SurfaceDepthUniform,
    march_surface_depth, pack_surface_depth_march, surface_relief_from_surface_map,
    unpack_surface_depth_march,
};
use postretro_render_data::material::Material;

const EPS: f32 = 1.0e-5;

/// A cutout's texels: `None` is a hole cut to the floor, `Some` a bar at an
/// authored height.
struct Tile {
    size: [u32; 2],
    texels: Vec<Option<u8>>,
}

impl Tile {
    fn new(width: u32, height: u32, texel: impl Fn(u32, u32) -> Option<u8>) -> Self {
        Self {
            size: [width, height],
            texels: (0..height)
                .flat_map(|y| (0..width).map(move |x| (x, y)))
                .map(|(x, y)| texel(x, y))
                .collect(),
        }
    }

    fn diffuse(&self) -> Vec<u8> {
        self.texels
            .iter()
            .flat_map(|texel| [90, 90, 90, if texel.is_some() { 255 } else { 0 }])
            .collect()
    }

    /// Two channels, height stored inverted in the second.
    fn surface_map(&self) -> Vec<u8> {
        self.texels
            .iter()
            .flat_map(|texel| [0, 255 - texel.unwrap_or(0)])
            .collect()
    }

    fn holes(&self) -> CutoutHoles {
        let [width, height] = self.size;
        CutoutHoles::measure(
            (width, height, &self.diffuse()),
            (width, height, &self.surface_map()),
            2,
        )
    }

    /// The marches of a grid of view rays, each moving `travel` texels sideways
    /// per relief scale of descent, that end in a hole.
    fn rays_through(&self, levels: u32, travel: [f32; 2]) -> usize {
        const SCALE_METERS: f32 = 0.05;
        const OFFSETS: [f32; 3] = [0.01, 0.37, 0.83];
        let [width, height] = self.size;
        let map = self.surface_map();
        let relief = surface_relief_from_surface_map(&[(width, height, &map)], 2)
            .at(0)
            .quantized(levels as f32);
        let stored: Vec<f32> = map.chunks(2).map(|rg| f32::from(rg[1]) / 255.0).collect();
        let field = SurfaceDepthField {
            width: width as i32,
            height: height as i32,
            stored_g: &stored,
            quantize_levels: levels,
        };
        let size = self.size.map(|size| size as f32);
        let slope = [0, 1].map(|axis| travel[axis] / (size[axis] * SCALE_METERS));
        let mut through = 0;
        for y in 0..height {
            for x in 0..width {
                for (u, v) in OFFSETS.iter().flat_map(|&u| OFFSETS.map(|v| (u, v))) {
                    let hit = march_surface_depth(
                        &field,
                        [(x as f32 + u) / size[0], (y as f32 + v) / size[1]],
                        slope,
                        SCALE_METERS,
                        relief,
                        f32::INFINITY,
                        SURFACE_DEPTH_MAX_STEPS,
                    );
                    assert!(!hit.starved, "the step cap must not end a proof's ray");
                    let [at_x, at_y] =
                        [0, 1].map(|axis| (hit.uv[axis] * size[axis]).floor() as i32);
                    let at = at_y.rem_euclid(height as i32) * width as i32
                        + at_x.rem_euclid(width as i32);
                    through += usize::from(self.texels[at as usize].is_none());
                }
            }
        }
        through
    }
}

/// The playtest grate: bars three texels wide around holes of five, at a height
/// three terraces round to a third.
fn grate() -> Tile {
    Tile::new(16, 16, |x, y| (x % 8 < 3 || y % 8 < 3).then_some(171))
}

fn grate_closing() -> CutoutClosing {
    grate().holes().closing(3.0)
}

/// The march fields of a material carrying `cutout`.
fn march(cutout: CutoutClosing) -> SurfaceDepthMarch {
    SurfaceDepthMarch {
        max_steps: 32,
        base_mip: 0,
        has_depth: true,
        shadow_light_budget: 2,
        cutout,
    }
}

const RELIEF: SurfaceRelief = SurfaceRelief {
    peak_raise: 0.5,
    trough: -1.0,
};

// -- Reach --

#[test]
fn grate_measures_its_holes_bars_and_reach() {
    let holes = grate().holes();
    assert_eq!(holes.extent, [5, 5]);
    assert!((holes.coverage - 39.0 / 64.0).abs() < EPS);
    assert!((holes.bar_floor - 43.0 / 128.0).abs() < EPS);
    assert!((holes.hole_floor + 1.0).abs() < EPS);
    // Five texels over a drop of 4/3 is 3.75, up to the next half texel.
    assert_eq!(
        grate_closing(),
        CutoutClosing {
            reach_half_texels: [8, 8],
            coverage_eighths: 5,
        }
    );
    assert_eq!(grate_closing().reach(), [4.0, 4.0]);
}

// Holes meet across the tile's edge, so the measure must not depend on where
// the tile was cut.
#[test]
fn hole_split_by_the_tile_edge_measures_whole() {
    let shifted = Tile::new(16, 16, |x, y| {
        ((x + 5) % 8 < 3 || (y + 6) % 8 < 3).then_some(171)
    });
    assert_eq!(shifted.holes(), grate().holes());
}

#[test]
fn slot_running_round_the_tile_closes_only_across_itself() {
    let slots = Tile::new(8, 8, |x, _| (x % 4 < 2).then_some(128));
    assert_eq!(slots.holes().extent, [2, 0]);
    assert_eq!(slots.holes().closing(0.0).reach_half_texels, [4, 0]);
}

#[test]
fn diagonal_slots_never_close() {
    // Each runs up and round both axes, so a ray along it sees through.
    let slots = Tile::new(12, 12, |x, y| ((x + y) % 6 < 3).then_some(128));
    assert_eq!(slots.holes().extent, [0, 0]);
    assert_eq!(slots.holes().closing(0.0), CutoutClosing::NONE);
}

// A ray may pass exactly through the corner two holes share.
#[test]
fn holes_joined_at_a_corner_measure_as_one() {
    let pair = Tile::new(8, 8, |x, y| {
        (!matches!((x, y), (2, 2) | (3, 3))).then_some(128)
    });
    assert_eq!(pair.holes().extent, [2, 2]);
}

#[test]
fn texture_with_nothing_to_close_reaches_nothing() {
    // Bars no higher than the holes: a fence with no height map.
    let flat = Tile::new(8, 8, |x, _| (x % 4 < 2).then_some(0));
    assert_eq!(flat.holes().closing(3.0), CutoutClosing::NONE);
    let solid = Tile::new(8, 8, |_, _| Some(200));
    assert_eq!(solid.holes(), CutoutHoles::NONE);
    let gone = Tile::new(8, 8, |_, _| None);
    assert_eq!(gone.holes(), CutoutHoles::NONE);
    // A hole too wide for the packed field stays open rather than wrapping.
    let wide = Tile::new(64, 64, |x, y| (x < 2 || y < 2).then_some(128));
    assert_eq!(wide.holes().extent, [62, 62]);
    assert_eq!(wide.holes().closing(0.0), CutoutClosing::NONE);
}

#[test]
fn maps_of_two_sizes_reach_nothing() {
    let (grate, small) = (grate(), Tile::new(8, 8, |_, _| Some(171)));
    let holes = CutoutHoles::measure((16, 16, &grate.diffuse()), (8, 8, &small.surface_map()), 2);
    assert_eq!(holes, CutoutHoles::NONE);
}

// The claim the fill rests on, against the march itself: past the reach on
// either axis, whatever the other does, every ray strikes a bar.
#[test]
fn no_ray_past_the_reach_ends_in_a_hole() {
    let mut state = 0x02F6_E2B1u32;
    let mut noise = move || {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state
    };
    let mut tiles = vec![
        (grate(), 3),
        (Tile::new(8, 8, |x, _| (x % 4 < 2).then_some(150)), 0),
    ];
    for levels in [0, 2, 3, 6] {
        for _ in 0..4 {
            let texels: Vec<u32> = (0..144).map(|_| noise()).collect();
            let texel = |x: u32, y: u32| {
                let bits = texels[(y * 12 + x) as usize];
                (!bits.is_multiple_of(5)).then_some(128 + (bits >> 8) as u8 % 128)
            };
            tiles.push((Tile::new(12, 12, texel), levels));
        }
    }
    let mut closed = 0;
    for (index, (tile, levels)) in tiles.iter().enumerate() {
        let reach = tile.holes().closing(*levels as f32).reach();
        for axis in 0..2 {
            if reach[axis] <= 0.0 {
                continue;
            }
            closed += 1;
            for along in [-1.0, 1.0] {
                for across in [0.0, 0.31, -1.0, 2.7] {
                    let mut travel = [0.0; 2];
                    travel[axis] = along * reach[axis] * 1.001;
                    travel[1 - axis] = across * reach[axis];
                    assert_eq!(
                        tile.rays_through(*levels, travel),
                        0,
                        "tile {index}, axis {axis}, travel {travel:?}"
                    );
                }
            }
        }
    }
    assert!(closed >= 20, "only {closed} axes close");
    // Control: well short of the reach the grate is open.
    assert!(grate().rays_through(3, [1.5, 0.0]) > 0);
}

// -- The packed word --

#[test]
fn closing_round_trips_beside_every_other_march_field() {
    for cutout in [
        CutoutClosing::NONE,
        grate_closing(),
        CutoutClosing {
            reach_half_texels: [CUTOUT_REACH_MASK, 0],
            coverage_eighths: CUTOUT_COVERAGE_MASK,
        },
        CutoutClosing {
            reach_half_texels: [0, CUTOUT_REACH_MASK],
            coverage_eighths: 1,
        },
    ] {
        for has_depth in [false, true] {
            let fields = SurfaceDepthMarch {
                max_steps: 0xA5,
                base_mip: 9,
                has_depth,
                shadow_light_budget: 6,
                cutout,
            };
            let packed = pack_surface_depth_march(fields);
            assert_eq!(unpack_surface_depth_march(packed), fields);
            assert_eq!(packed & SURFACE_DEPTH_HAS_DEPTH_BIT != 0, has_depth);
        }
    }
}

#[test]
fn material_with_no_cutout_packs_the_word_it_always_did() {
    assert_eq!(
        pack_surface_depth_march(march(CutoutClosing::NONE)),
        32 | SURFACE_DEPTH_HAS_DEPTH_BIT | (2 << 16)
    );
}

#[test]
fn uniform_carries_a_closing_only_where_it_marches_the_measured_level() {
    let tile = grate();
    let relief = surface_relief_from_surface_map(&[(16, 16, &tile.surface_map())], 2);
    let resolve = |quality: SurfaceDepthQuality, base_mip: u32| {
        SurfaceDepthUniform::resolve(
            Material::Grate.surface_depth(),
            quality,
            true,
            5,
            base_mip,
            crate::surface_depth::SurfaceReliefLevels::splat(relief.at(0)),
        )
        .with_cutout(tile.holes())
    };
    assert_ne!(
        resolve(SurfaceDepthQuality::On, 0).cutout.reach_half_texels,
        [0, 0]
    );
    // A coarser base level's texels are not the ones measured.
    assert_eq!(
        resolve(SurfaceDepthQuality::On, 1).cutout,
        CutoutClosing::NONE
    );
    let off = resolve(SurfaceDepthQuality::Off, 0);
    assert_eq!(off, SurfaceDepthUniform::FLAT);
    assert_eq!(off.march_word(), 0);
}

// -- The fill and what it changes --

#[test]
fn closed_hole_blends_in_from_two_to_four_texels_a_pixel() {
    let march = march(grate_closing());
    let past = [6.0, 0.0];
    for (lod, amount) in [
        (-3.0, 0.0),
        (1.0, 0.0),
        (1.25, 0.25),
        (2.0, 1.0),
        (9.0, 1.0),
    ] {
        let fill = cutout_fill(march, RELIEF, lod, past);
        assert!((fill.amount - amount).abs() < EPS, "lod {lod}: {fill:?}");
    }
    // Struck by 4/6 of the way down, on average half as far, over a 1.5 band.
    let fill = cutout_fill(march, RELIEF, 2.0, past);
    assert!((fill.wall_drop - 0.5).abs() < EPS);
    // The nearer of two bounds decides.
    let steeper = cutout_fill(march, RELIEF, 2.0, [6.0, 12.0]);
    assert!((steeper.wall_drop - 0.25).abs() < EPS);
}

#[test]
fn open_hole_never_fills() {
    let closes = march(grate_closing());
    for travel in [[0.0, 0.0], [3.9, 3.9], [f32::NAN, 0.0]] {
        assert_eq!(
            cutout_fill(closes, RELIEF, 5.0, travel),
            CutoutFill::OPEN,
            "travel {travel:?}"
        );
    }
    assert_eq!(
        cutout_fill(closes, RELIEF, f32::NAN, [6.0, 6.0]),
        CutoutFill::OPEN
    );
    // No reach, at any slant.
    assert_eq!(
        cutout_fill(march(CutoutClosing::NONE), RELIEF, 5.0, [1.0e6, 1.0e6]),
        CutoutFill::OPEN
    );
    // An axis with none does not close on the other's.
    let across = march(CutoutClosing {
        reach_half_texels: [4, 0],
        coverage_eighths: 4,
    });
    assert_eq!(
        cutout_fill(across, RELIEF, 5.0, [1.9, 1.0e6]),
        CutoutFill::OPEN
    );
}

#[test]
fn relief_stays_whole_under_a_blend_and_leaves_under_a_whole_fill() {
    assert_eq!(cutout_lod_fade(1.5, 0.5), 1.0);
    assert_eq!(cutout_lod_fade(2.0, 1.0), 0.0);
}

// Flattening a wall uncovers what is behind it, so every cutout keeps some
// relief until eight texels share a pixel, well after a solid's has gone. One
// whose holes no wall is proven to close has nothing else to keep them shut, so
// the fade asks nothing about the closing.
#[test]
fn relief_of_an_open_hole_outlasts_a_solids() {
    for (lod, fade) in [(0.0, 1.0), (1.0, 1.0), (2.0, 0.5), (3.0, 0.0)] {
        assert!((cutout_lod_fade(lod, 0.0) - fade).abs() < EPS, "lod {lod}");
    }
    let solid_gone = SURFACE_DEPTH_FADE_LOD_START + SURFACE_DEPTH_FADE_LOD_RANGE;
    assert!(cutout_lod_fade(solid_gone, 0.0) > 0.5);
}

#[test]
fn filled_hole_shades_as_the_average_of_bars_and_walls() {
    let march = march(grate_closing());
    let bars = 5.0 / 8.0;
    let fill = CutoutFill {
        amount: 1.0,
        wall_drop: 0.5,
    };
    assert!((cutout_lit_share(march, fill) - bars).abs() < EPS);
    let walls = 1.0 - SURFACE_DEPTH_AO_STRENGTH * 0.5;
    let settled = bars + (1.0 - bars) * walls;
    // What the march found no longer counts.
    for marched in [0.2, 1.0] {
        assert!((cutout_indirect_ao(march, marched, fill, true) - settled).abs() < EPS);
        assert!((cutout_indirect_ao(march, marched, fill, false) - 1.0).abs() < EPS);
    }
    let half = CutoutFill {
        amount: 0.5,
        ..fill
    };
    assert!((cutout_lit_share(march, half) - (1.0 + bars) * 0.5).abs() < EPS);
    // Nothing filled changes nothing, to the last bit.
    assert_eq!(cutout_lit_share(march, CutoutFill::OPEN), 1.0);
    assert_eq!(cutout_indirect_ao(march, 0.7, CutoutFill::OPEN, true), 0.7);
}

#[test]
fn travel_grows_with_slope_and_relief_and_drops_its_sign() {
    let travel = cutout_travel([40.0, -80.0], 0.05);
    assert!((travel[0] - 2.0).abs() < EPS);
    assert!((travel[1] - 4.0).abs() < EPS);
}
