//! Sunlight through a sky ceiling in the baked sections of a real compile: the
//! lightmap, the shadow mask, a scripted sun's weight maps, billboard scatter
//! and reflection captures say the same of each room. The probe and chunk-list
//! tracers are read at points in `src/sky_sun_tests.rs`.
//! See: context/lib/build_pipeline.md §Ray traversal

mod coloured_bounce_support;
#[allow(dead_code)] // The unit suite uses the rest.
#[path = "../src/sky_sun_test_fixtures.rs"]
mod room;

use std::collections::BTreeSet;

use coloured_bounce_support::fixtures::{box_brush, box_brush_sides, write_texture};
use coloured_bounce_support::{Bake, FOUR_SHADOW_SAMPLES, Fixture, current_compiler, write_png};
use glam::Vec3;
use postretro_level_compiler::bc6h::decode_bc6h_block;
use postretro_level_format::SectionId;
use postretro_level_format::animated_light_chunks::AnimatedLightChunksSection;
use postretro_level_format::animated_light_weight_maps::AnimatedLightWeightMapsSection;
use postretro_level_format::billboard_direct_scatter_volume::BillboardDirectScatterVolumeSection;
use postretro_level_format::geometry::GeometrySection;
use postretro_level_format::lightmap::{IRRADIANCE_FORMAT_RGBA16F, LightmapSection};
use postretro_level_format::probe_depth_tiles::f16_bits_to_f32;
use postretro_level_format::reflection_probes::{ReflectionProbeClass, ReflectionProbesSection};
use postretro_level_format::shadowmask_atlas::{
    NO_FACE_OWNERS, ShadowmaskAtlasSection, ShadowmaskOwnerBounds,
};
use room::{
    CEILING, COVERED, LOW, OPEN, POINT_ABOVE, ROOF, Rooms, SHADED, SUN, UNDER_A_ROOM, WHITE,
};

/// Quake map units to engine metres.
const UNIT: f32 = 0.0254;
const FENCE: &str = "bounce/fence";

const SKY_TOML: &str = "[\"bounce/roof\"]\nsky = \"rooftop\"\n";
const SKIES: &str = r#"
import { defineSky } from "postretro/sky";
const rooftop = defineSky({
  zenith: [0.01, 0.02, 0.03], horizon: [0.1, 0.04, 0.02], wind: 0,
  moon: { angles: [-40, 200, 0], color: [0.1, 0.16, 0.17] },
  cityGlow: { color: [0.62, 0.2, 0.075], strength: 1 },
  layers: [],
});
export default [rooftop];
"#;
/// The same mod with its one sky gone: the ceiling is a wall.
const NO_SKIES: &str = "export default [];";

const STAYS_OUT: &str = "has _shadow_type sdf, so its shadows trace in play";
const MIXED: &str =
    "wears the sky texture 'bounce/roof' and the see-through texture 'bounce/fence'";

/// Animates every light tagged `flip` at level load, which is the one way a
/// sun is animated.
const FLIP_SCRIPT: &str = r#"import { defineReaction, getMapEntities } from "postretro";

export function setupLevel(_ctx: unknown) {
  const lights = getMapEntities("light", { tag: "flip" });
  return {
    reactions: [
      defineReaction("levelLoad", {
        sequence: lights.flatMap((light) =>
          light.pulse({ min: 0.2, max: 1.0, periodMs: 1000 }),
        ),
      }),
    ],
  };
}
"#;

const SCRIPTED: &str = "\"data_script\" \"flip.ts\"\n";

/// One static light of `classname`, the same light scripted, and a pool whose
/// capture looks about the main room.
fn lights_and_pool(classname: &str) -> String {
    let pool = box_brush([-120, -32, 0], [-72, 32, 12], "bounce/water");
    format!(
        "{}{}{{\n\"classname\" \"fluid_volume\"\n\"fluid\" \"water\"\n{pool}\n}}\n",
        room::light(classname, ""),
        room::light(classname, "\"_tags\" \"flip\"\n"),
    )
}

/// `map` under a mod whose one sky [`ROOF`] shows.
fn fixture(map: &str) -> Fixture {
    let mut fixture = Fixture::new(map, true);
    fixture.reach_verify = false;
    for name in ["roof", "open", "shaded"] {
        write_texture(fixture.root(), name, [255, 255, 255]);
    }
    write_png(&fixture.texture("fence"), |texel| {
        [180, 180, 180, if texel % 4 == 0 { 0 } else { 255 }]
    });
    for (name, text) in [
        ("materials.toml", SKY_TOML),
        ("skies.ts", SKIES),
        ("maps/flip.ts", FLIP_SCRIPT),
    ] {
        std::fs::write(fixture.root().join(name), text).unwrap();
    }
    fixture
}

fn set_skies(fixture: &Fixture, skies: &str) {
    std::fs::write(fixture.root().join("skies.ts"), skies).unwrap();
}

fn compile(fixture: &Fixture, label: &str, cache: &[&str]) -> Bake {
    let mut flags = vec!["--jobs", "2", "--whole-load-sh"];
    flags.extend(FOUR_SHADOW_SAMPLES);
    flags.extend(cache);
    fixture.bake(&current_compiler(), label, "info", &flags)
}

fn cold(fixture: &Fixture, label: &str) -> Bake {
    compile(fixture, label, &["--no-cache"])
}

fn warned(bake: &Bake, warning: &str) -> usize {
    bake.log
        .lines()
        .filter(|line| line.starts_with("[WARN") && line.contains(warning))
        .count()
}

/// Whether each bake puts light on the floor's west half, and on its east half
/// under the blocker.
#[derive(Debug, PartialEq)]
struct Halves {
    lightmap: [bool; 2],
    shadow_mask: [bool; 2],
    scripted_weights: [bool; 2],
    billboard_scatter: [bool; 2],
}

impl Halves {
    fn all(halves: [bool; 2]) -> Self {
        Self {
            lightmap: halves,
            shadow_mask: halves,
            scripted_weights: halves,
            billboard_scatter: halves,
        }
    }
}

const WEST_LIT: [bool; 2] = [true, false];
const DARK: [bool; 2] = [false, false];

/// Boxes of air in map space: low over each half of the main room's floor, and
/// inside the rooms beside and above.
const LOW_WEST: [[f32; 3]; 2] = [[-120.0, -120.0, 2.0], [-24.0, 120.0, 62.0]];
const LOW_EAST: [[f32; 3]; 2] = [[2.0, -120.0, 2.0], [126.0, 120.0, 62.0]];
const BESIDE: [[f32; 3]; 2] = [[146.0, -126.0, 2.0], [270.0, 126.0, 126.0]];
const ABOVE: [[f32; 3]; 2] = [[-126.0, -126.0, 146.0], [126.0, 126.0, 270.0]];

struct Level {
    bake: Bake,
    geometry: GeometrySection,
}

impl Level {
    fn of(bake: Bake) -> Self {
        let geometry = GeometrySection::from_bytes(bake.section(SectionId::Geometry)).unwrap();
        Self { bake, geometry }
    }

    fn held(&self, id: SectionId) -> Option<&[u8]> {
        self.bake.sections.get(&(id as u32)).map(Vec::as_slice)
    }

    fn faces_wearing(&self, texture: &str) -> Vec<usize> {
        let names = self.bake.names();
        let index = names.iter().position(|name| name == texture);
        let index = index.unwrap_or_else(|| panic!("no texture `{texture}`")) as u32;
        let faces: Vec<usize> = (0..self.geometry.faces.len())
            .filter(|&face| self.geometry.faces[face].texture_index == index)
            .collect();
        assert!(!faces.is_empty(), "`{texture}` is drawn");
        faces
    }

    fn lightmap(&self) -> LightmapSection {
        let lightmap = LightmapSection::from_bytes(self.bake.section(SectionId::Lightmap)).unwrap();
        // An unlit level's placeholder names the default format.
        assert!(
            lightmap.blocks.is_empty() || lightmap.irradiance_format == IRRADIANCE_FORMAT_RGBA16F
        );
        lightmap
    }

    /// The red irradiance of the texel at map point `at` on the up-facing
    /// static face there; 0 for a face with no chart.
    fn floor_light(&self, at: [f32; 3]) -> f32 {
        let [x, y, z] = at;
        let point = Vec3::new(-y, z, -x) * UNIT;
        for triangle in self.geometry.indices.as_chunks::<3>().0 {
            let vertices = triangle.map(|index| &self.geometry.vertices[index as usize]);
            let [a, b, c] = vertices.map(|vertex| Vec3::from(vertex.position));
            let scaled = (b - a).cross(c - a);
            if scaled.normalize_or_zero().y < 0.999 || (point.y - a.y).abs() > 1.0e-3 {
                continue;
            }
            let weight = |p: Vec3, q: Vec3| {
                (p - point).cross(q - point).dot(scaled) / scaled.length_squared()
            };
            let weights = [weight(b, c), weight(c, a), weight(a, b)];
            if weights.iter().any(|&w| w < -1.0e-4) {
                continue;
            }
            let Some(block) = vertices[0].lightmap_block.checked_sub(1) else {
                return 0.0;
            };
            let lightmap = self.lightmap().decoded().unwrap();
            let block = &lightmap.blocks[block as usize];
            let [u, v] = [0, 1].map(|axis| {
                let size = [block.width, block.height][axis];
                let uv: f32 = (0..3)
                    .map(|k| weights[k] * vertices[k].decode_lightmap_uv()[axis])
                    .sum();
                ((uv * f32::from(size)) as usize).min(usize::from(size) - 1)
            });
            let texel = (v * usize::from(block.width) + u) * 8;
            return f16_bits_to_f32(u16::from_le_bytes([
                block.irradiance[texel],
                block.irradiance[texel + 1],
            ]));
        }
        panic!("no floor at {at:?}");
    }

    /// Whether some light owns a mask channel on a face wearing `texture`.
    fn masked(&self, texture: &str) -> bool {
        let Some(bytes) = self.held(SectionId::ShadowmaskAtlas) else {
            return false;
        };
        let bounds = ShadowmaskOwnerBounds::from_section_header(bytes).unwrap();
        let index = self.lightmap().index();
        let mask = ShadowmaskAtlasSection::from_bytes(bytes, &index, bounds).unwrap();
        let faces = self.faces_wearing(texture);
        faces
            .iter()
            .any(|&face| mask.owners[face] != NO_FACE_OWNERS)
    }

    /// Whether an animated light weighs on a texel of a face wearing `texture`.
    fn weighed(&self, texture: &str) -> bool {
        let sections = [
            SectionId::AnimatedLightChunks,
            SectionId::AnimatedLightWeightMaps,
        ];
        let [Some(chunks), Some(maps)] = sections.map(|id| self.held(id)) else {
            return false;
        };
        let chunks = AnimatedLightChunksSection::from_bytes(chunks).unwrap();
        let maps = AnimatedLightWeightMapsSection::from_bytes(maps).unwrap();
        assert_eq!(chunks.chunks.len(), maps.chunk_rects.len());
        let faces = self.faces_wearing(texture);
        chunks
            .chunks
            .iter()
            .zip(&maps.chunk_rects)
            .filter(|(chunk, _)| faces.contains(&(chunk.face_index as usize)))
            .any(|(_, rect)| {
                let first = rect.texel_offset as usize;
                maps.offset_counts[first..first + (rect.width * rect.height) as usize]
                    .iter()
                    .any(|texel| texel.count > 0)
            })
    }

    /// Whether a probe inside the map-space box scatters light to billboards.
    fn scattered(&self, [min, max]: [[f32; 3]; 2]) -> bool {
        let Some(bytes) = self.held(SectionId::BillboardDirectScatterVolume) else {
            return false;
        };
        let volume = BillboardDirectScatterVolumeSection::from_bytes(bytes).unwrap();
        let [nx, ny, nz] = volume.grid_dimensions.map(|n| n as usize);
        let mut inside = 0;
        let mut lit = false;
        for probe in 0..nx * ny * nz {
            let cell = [probe % nx, probe / nx % ny, probe / nx / ny];
            let [x, y, z] = [0, 1, 2].map(|axis| {
                (volume.grid_origin[axis] + cell[axis] as f32 * volume.cell_size[axis]) / UNIT
            });
            let at = [-z, -x, y];
            if (0..3).all(|axis| (min[axis]..=max[axis]).contains(&at[axis])) {
                inside += 1;
                lit |= volume.scatter_rgba[probe * 4..probe * 4 + 3] != [0; 3];
            }
        }
        assert!(inside > 0, "no probe in {min:?}..{max:?}");
        lit
    }

    fn halves(&self) -> Halves {
        Halves {
            lightmap: [
                self.floor_light([-64.0, 0.0, 0.0]) > 0.0,
                self.floor_light([64.0, 0.0, 0.0]) > 0.0,
            ],
            shadow_mask: [self.masked(OPEN), self.masked(SHADED)],
            scripted_weights: [self.weighed(OPEN), self.weighed(SHADED)],
            billboard_scatter: [self.scattered(LOW_WEST), self.scattered(LOW_EAST)],
        }
    }

    /// Whether the pool's capture holds any light.
    fn captured(&self) -> bool {
        let bytes = self.bake.section(SectionId::ReflectionProbes);
        let section = ReflectionProbesSection::from_bytes(bytes).unwrap();
        assert_eq!(section.probes.len(), 1);
        section
            .colour_tile(ReflectionProbeClass::Water, 0, 0)
            .as_chunks::<16>()
            .0
            .iter()
            .flat_map(|block| decode_bc6h_block(block).unwrap())
            .flatten()
            .any(|value| value > 0.0)
    }
}

/// `rooms` under a static and a scripted light of `classname`.
fn lit_room(rooms: Rooms, classname: &str, skies: &str) -> Level {
    let fixture = fixture(&room::map(rooms, SCRIPTED, &lights_and_pool(classname)));
    set_skies(&fixture, skies);
    let bake = cold(&fixture, "level");
    assert_eq!(warned(&bake, STAYS_OUT), 0, "{}", bake.log);
    Level::of(bake)
}

#[test]
fn every_bake_lets_the_sun_in_by_a_sky_ceiling_as_far_as_the_blocker() {
    let level = lit_room(LOW, SUN, SKIES);
    assert_eq!(level.halves(), Halves::all(WEST_LIT));
    assert!(level.captured(), "the pool sees the lit floor");
    assert_eq!(level.floor_light([208.0, 0.0, 0.0]), 0.0);
    assert!(!level.scattered(BESIDE), "the room beside stays dark");
}

// Under any ceiling, a gather ray that lands on a wall within 2 mm of it starts
// its shadow ray past it, so a scripted light outside leaves a trace of bounce.
// One ray does so here. A sky must add nothing to that trace, so the scripted
// bounce is held to that of a sun every bake blocks, and the capture, which
// reads it, to black with no light scripted.
#[test]
fn every_bake_keeps_the_sun_out_of_a_brick_ceiling() {
    let level = lit_room(LOW, SUN, NO_SKIES);
    assert_eq!(level.halves(), Halves::all(DARK));

    let brick = |keys: &str, entities: &str| {
        let fixture = fixture(&room::map(LOW, keys, entities));
        set_skies(&fixture, NO_SKIES);
        Level::of(cold(&fixture, "level"))
    };
    let blocked = room::light(SUN, "\"_tags\" \"flip\"\n\"_shadow_type\" \"sdf\"\n");
    let blocked = brick(SCRIPTED, &blocked);
    let bounce = |level: &Level| level.held(SectionId::DeltaShVolumes).map(<[u8]>::to_vec);
    assert!(bounce(&level).is_some());
    assert!(bounce(&level) == bounce(&blocked), "the scripted bounce");

    let unscripted = brick("", &lights_and_pool(SUN));
    assert_eq!(unscripted.halves(), Halves::all(DARK));
    assert!(!unscripted.captured());
}

#[test]
fn a_brush_under_the_whole_sky_keeps_the_sun_off_the_whole_floor() {
    let level = lit_room(COVERED, SUN, SKIES);
    assert_eq!(level.halves(), Halves::all(DARK));
    assert!(!level.captured());
}

#[test]
fn a_room_built_above_the_sky_neither_shades_the_floor_nor_gains_light() {
    let level = lit_room(UNDER_A_ROOM, SUN, SKIES);
    assert_eq!(level.halves(), Halves::all(WEST_LIT));
    assert!(level.captured());
    for (floor, room) in [([40.0, 64.0, 144.0], ABOVE), ([208.0, 0.0, 0.0], BESIDE)] {
        assert_eq!(level.floor_light(floor), 0.0, "{floor:?}");
        assert!(!level.scattered(room), "{room:?}");
    }
}

#[test]
fn a_point_light_beyond_the_sky_lights_only_its_own_room() {
    let level = lit_room(UNDER_A_ROOM, POINT_ABOVE, SKIES);
    assert_eq!(level.halves(), Halves::all(DARK));
    assert!(!level.captured());
    assert!(level.floor_light([40.0, 64.0, 144.0]) > 0.0);
    assert!(level.scattered(ABOVE));
}

/// Each section the two bakes disagree on.
fn unlike(a: &Bake, b: &Bake) -> BTreeSet<u32> {
    let ids = a.sections.keys().chain(b.sections.keys()).copied();
    ids.filter(|id| a.sections.get(id) != b.sections.get(id))
        .collect()
}

// The room is dark either way, so any light the sun leaked in, by any bake,
// bounce included, is a section that differs. The probes' distances match too:
// a light probe stores how far off a sky face is, as it does a wall.
#[test]
fn a_sun_whose_shadows_trace_in_play_stays_out_and_the_build_says_so() {
    let sun = room::light(SUN, "\"_shadow_type\" \"sdf\"\n");
    let fixture = fixture(&room::map(LOW, "", &sun));
    let under_sky = cold(&fixture, "sky");
    assert_eq!(warned(&under_sky, STAYS_OUT), 1, "{}", under_sky.log);
    set_skies(&fixture, NO_SKIES);
    let under_wall = cold(&fixture, "wall");
    assert_eq!(warned(&under_wall, STAYS_OUT), 0, "{}", under_wall.log);
    assert!(
        under_sky
            .sections
            .contains_key(&(SectionId::ProbeDepthTiles as u32))
    );
    assert_eq!(
        unlike(&under_sky, &under_wall),
        BTreeSet::from([SectionId::Sky, SectionId::SurfaceClass].map(|id| id as u32))
    );
}

// A see-through ceiling holds nothing back, so a room stands on it to keep the
// void out, and a collar closes the gap its edges leave.
#[test]
fn a_sky_side_of_a_see_through_brush_admits_no_sun_until_the_brush_is_split() {
    let under = |ceiling: &[String]| {
        let mut brushes = room::brushes(UNDER_A_ROOM);
        brushes.splice(CEILING..=CEILING, ceiling.iter().cloned());
        brushes.extend(room::walls([-128, -128], [128, 128], [128, 144]));
        room::with_brushes(&brushes, SCRIPTED, &lights_and_pool(SUN))
    };
    let slab = |low: i32, high: i32, under: &str, rest: &str| {
        let sides = [rest, rest, rest, rest, under, rest];
        box_brush_sides([-144, -144, low], [144, 144, high], sides)
    };
    let fixture = fixture(&under(&[slab(128, 144, ROOF, FENCE)]));
    let mixed = cold(&fixture, "mixed");
    assert_eq!(warned(&mixed, MIXED), 1, "{}", mixed.log);
    assert!(mixed.sections.contains_key(&(SectionId::Sky as u32)));
    let mixed = Level::of(mixed);
    assert_eq!(mixed.halves(), Halves::all(DARK));
    assert!(!mixed.captured());

    let split = [slab(128, 136, ROOF, WHITE), slab(136, 144, FENCE, FENCE)];
    std::fs::write(&fixture.map, under(&split)).unwrap();
    let split = cold(&fixture, "split");
    assert_eq!(warned(&split, MIXED), 0, "{}", split.log);
    let split = Level::of(split);
    assert_eq!(split.halves(), Halves::all(WEST_LIT));
    assert!(split.captured());
}

/// A platform in the sun, which rises 32 units.
fn lift() -> String {
    let brush = box_brush([-100, 60, 0], [-68, 92, 16], WHITE);
    format!(
        "{{\n\"classname\" \"kinematic_mover\"\n\"name\" \"lift\"\n\"path\" \"lift_a\"\n\
         \"speed\" \"1\"\n\"move_mode\" \"ping_pong\"\n{brush}\n}}\n\
         {{\n\"classname\" \"kinematic_waypoint\"\n\"name\" \"lift_a\"\n\"next\" \"lift_b\"\n\
         \"origin\" \"-84 76 0\"\n}}\n\
         {{\n\"classname\" \"kinematic_waypoint\"\n\"name\" \"lift_b\"\n\"origin\" \"-84 76 32\"\n}}\n"
    )
}

// The map and its pixels stay, and only whether the ceiling's texture shows a
// sky changes. Every stage's key must see it, both ways, or a warm build ships
// the other ceiling's light.
#[test]
fn a_ceiling_gaining_or_losing_its_sky_over_a_warm_cache_bakes_what_a_cold_build_does() {
    let entities = format!("{}{}", lights_and_pool(SUN), lift());
    let fixture = fixture(&room::map(LOW, SCRIPTED, &entities));
    let cache = fixture.root().join("cache").to_string_lossy().into_owned();
    let warm = |skies: &str| {
        set_skies(&fixture, skies);
        compile(&fixture, "warm", &["--cache-dir", &cache])
    };
    let first = warm(SKIES);
    assert!(
        first
            .sections
            .contains_key(&(SectionId::MoverProbeChannel as u32)),
        "the lift shades probes the sun lights"
    );
    let mut lit = Vec::new();
    for skies in [NO_SKIES, SKIES] {
        let warm = warm(skies);
        let cold = cold(&fixture, "cold");
        let stale: Vec<_> = unlike(&warm, &cold)
            .into_iter()
            .map(SectionId::from_u32)
            .collect();
        assert!(stale.is_empty(), "stale: {stale:?}");
        lit.push(Level::of(cold).halves().lightmap);
    }
    assert_eq!(lit, [DARK, WEST_LIT]);
}
