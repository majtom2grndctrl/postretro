//! Light through see-through brushes, end to end: a room with a cutout grate
//! over its floor and a glass pane across it bakes what the room without them
//! bakes, while both faces receive light of their own. The same brushes forced
//! opaque block it, so every check has its control.
//! See: context/lib/build_pipeline.md §Compiler pipeline, §Ray traversal

mod coloured_bounce_support;
#[path = "see_through_light_compile/movers.rs"]
mod movers;

use coloured_bounce_support::fixtures::{
    box_brush, box_brush_sides, with_worldspawn_key, write_texture,
};
use coloured_bounce_support::{Bake, FOUR_SHADOW_SAMPLES, Fixture, current_compiler, write_png};
use glam::Vec3;
use postretro_level_compiler::bc6h::decode_bc6h_block;
use postretro_level_format::SectionId;
use postretro_level_format::bvh::{
    BVH_NODE_FLAG_LEAF, BVH_NODE_FLAG_NO_SHADOW, BvhLeaf, BvhSection,
};
use postretro_level_format::geometry::GeometrySection;
use postretro_level_format::lightmap::{IRRADIANCE_FORMAT_RGBA16F, LightmapSection};
use postretro_level_format::navmesh::NavMeshSection;
use postretro_level_format::probe_depth_tiles::f16_bits_to_f32;
use postretro_level_format::reflection_probes::{ReflectionProbeClass, ReflectionProbesSection};
use postretro_level_format::surface_class::{SurfaceClass, SurfaceClassSection};
use postretro_level_loader::load_prl;
use postretro_render_cpu::shadow_reach::ShadowReachIndex;
use postretro_sim::nav::{NavGraph, find_path};

/// Quake map units to engine metres.
const UNIT: f32 = 0.0254;
const WHITE: &str = "bounce/white";
/// Alpha holes: a cutout unless `materials.toml` says otherwise.
const GRATE: &str = "bounce/grate";
/// Opaque texels: translucent only where `materials.toml` says so.
const PANE: &str = "bounce/pane";

const UP: Vec3 = Vec3::Y;

/// The two see-through brushes of [`room`]. The grate wears the wall texture
/// on its east side; the pane's south end is buried in the wall at y = -128.
const GRATE_BOX: [[i32; 3]; 2] = [[-40, -64, 60], [104, 64, 64]];
const PANE_BOX: [[i32; 3]; 2] = [[-60, -136, 0], [-56, 100, 96]];

/// What stands in the room for the grate and the pane.
#[derive(Clone, Copy, PartialEq)]
enum Panels {
    SeeThrough,
    /// The same brushes and textures, classed opaque.
    Opaque,
    Deleted,
}

/// A map-space point (Z up, map units) in engine metres.
fn engine([x, y, z]: [f32; 3]) -> Vec3 {
    Vec3::new(-y, z, -x) * UNIT
}

fn entity(classname: &str, keys: &str, brushes: &[String]) -> String {
    format!(
        "{{\n\"classname\" \"{classname}\"\n{keys}{}\n}}\n",
        brushes.join("\n")
    )
}

fn light(origin: &str, keys: &str) -> String {
    entity(
        "light",
        &format!(
            "\"origin\" \"{origin}\"\n\"light\" \"1200\"\n\"_falloff_range\" \"512\"\n\
             \"_light_size\" \"0\"\n{keys}"
        ),
        &[],
    )
}

/// Six slabs, 16 units thick, sealing the space from `min` to `max`.
fn shell([x0, y0, z0]: [i32; 3], [x1, y1, z1]: [i32; 3]) -> Vec<String> {
    let w = 16;
    [
        ([x0 - w, y0 - w, z0 - w], [x1 + w, y1 + w, z0]),
        ([x0 - w, y0 - w, z1], [x1 + w, y1 + w, z1 + w]),
        ([x0 - w, y0 - w, z0], [x0, y1 + w, z1]),
        ([x1, y0 - w, z0], [x1 + w, y1 + w, z1]),
        ([x0, y0 - w, z0], [x1, y0, z1]),
        ([x0, y1, z0], [x1, y1 + w, z1]),
    ]
    .into_iter()
    .map(|(min, max)| box_brush(min, max, WHITE))
    .collect()
}

/// A room of x and y in ±128, z 0..128. A static light and an animated
/// SDF-shadowed one hang over the grate; a pool lies past the pane, so its
/// probe looks through the glass at the lit half of the room. The pane is
/// marked `always` captured: only its class can keep it out of a capture. SH
/// stores every probe, so a comparison reads each one.
fn room(panels: Panels) -> String {
    let world = entity("worldspawn", "", &shell([-128, -128, 0], [128, 128, 128]));
    let [min, max] = GRATE_BOX;
    let grate = box_brush_sides(min, max, [GRATE, WHITE, GRATE, GRATE, GRATE, GRATE]);
    let [min, max] = PANE_BOX;
    let pane = box_brush(min, max, PANE);
    let pool = box_brush([-120, -32, 0], [-72, 32, 12], "bounce/water");
    let mut map = world;
    if panels != Panels::Deleted {
        map += &entity(
            "func_group",
            "\"_reflection_capture\" \"always\"\n",
            &[grate, pane],
        );
    }
    with_worldspawn_key(&map, "_sh_coarsen", "0")
        + &entity("player_spawn", "\"origin\" \"64 100 32\"\n", &[])
        + &light("32 0 112", "")
        + &light("32 0 112", "\"style\" \"10\"\n\"_shadow_type\" \"sdf\"\n")
        + &entity("fluid_volume", "\"fluid\" \"water\"\n", &[pool])
}

/// `map` under a content root holding every texture these maps wear, with
/// `materials` as its `materials.toml`.
fn fixture(map: &str, materials: &str) -> Fixture {
    let fixture = Fixture::new(map, true);
    write_png(&fixture.texture("grate"), |texel| {
        if (texel % 16).is_multiple_of(4) || (texel / 16).is_multiple_of(4) {
            [180, 180, 180, 255]
        } else {
            [0, 0, 0, 0]
        }
    });
    write_texture(fixture.root(), "pane", [200, 220, 255]);
    std::fs::write(fixture.root().join("materials.toml"), materials).unwrap();
    fixture
}

/// `materials.toml` giving [`GRATE`] and [`PANE`] the class `panels` names.
fn materials(panels: Panels) -> String {
    match panels {
        Panels::Opaque => {
            format!("[\"{GRATE}\"]\nsurface = \"opaque\"\n[\"{PANE}\"]\nsurface = \"opaque\"\n")
        }
        Panels::SeeThrough | Panels::Deleted => {
            format!("[\"{PANE}\"]\nsurface = \"translucent\"\n")
        }
    }
}

/// One bake and the sections its checks read.
struct Level {
    /// Holds the compiled PRL on disk while the level is read.
    _fixture: Fixture,
    bake: Bake,
    names: Vec<String>,
    geometry: GeometrySection,
    bvh: BvhSection,
    lightmap: LightmapSection,
}

fn compile(map: &str, materials: &str, flags: &[&str]) -> Level {
    let mut all = vec!["--jobs", "2", "--no-cache", "--whole-load-sh"];
    all.extend(FOUR_SHADOW_SAMPLES);
    all.extend(flags);
    bake(fixture(map, materials), &all)
}

fn bake(fixture: Fixture, flags: &[&str]) -> Level {
    let bake = fixture.bake(&current_compiler(), "level", "info", flags);
    let lightmap = LightmapSection::from_bytes(bake.section(SectionId::Lightmap)).unwrap();
    // An unlit level's placeholder names the default format.
    assert!(lightmap.blocks.is_empty() || lightmap.irradiance_format == IRRADIANCE_FORMAT_RGBA16F);
    Level {
        names: bake.names(),
        geometry: GeometrySection::from_bytes(bake.section(SectionId::Geometry)).unwrap(),
        bvh: BvhSection::from_bytes(bake.section(SectionId::Bvh)).unwrap(),
        lightmap: lightmap.decoded().unwrap(),
        bake,
        _fixture: fixture,
    }
}

fn compile_room(panels: Panels) -> Level {
    compile(&room(panels), &materials(panels), &[])
}

impl Level {
    fn bucket(&self, texture: &str) -> u32 {
        self.names
            .iter()
            .position(|name| name == texture)
            .unwrap_or_else(|| panic!("no texture `{texture}` in {:?}", self.names)) as u32
    }

    fn leaves_wearing(&self, texture: &str) -> Vec<&BvhLeaf> {
        let bucket = self.bucket(texture);
        self.bvh
            .leaves
            .iter()
            .filter(|leaf| leaf.material_bucket_id == bucket)
            .collect()
    }

    fn corners(&self, triangle: &[u32; 3]) -> [Vec3; 3] {
        triangle.map(|index| Vec3::from(self.geometry.vertices[index as usize].position))
    }

    fn triangles(&self, leaf: &BvhLeaf) -> &[[u32; 3]] {
        let start = leaf.index_offset as usize;
        self.geometry.indices[start..start + leaf.index_count as usize]
            .as_chunks::<3>()
            .0
    }

    /// Total area the BVH draws in `texture`, in square map units.
    fn drawn_area(&self, texture: &str) -> f32 {
        self.leaves_wearing(texture)
            .into_iter()
            .flat_map(|leaf| self.triangles(leaf))
            .map(|triangle| {
                let [a, b, c] = self.corners(triangle);
                (b - a).cross(c - a).length() / 2.0 / (UNIT * UNIT)
            })
            .sum()
    }

    /// The lightmap's red irradiance at map point `at` of the face wearing
    /// `texture` and facing `normal`, bilinear as the runtime samples it. It
    /// finds the texel through the face, so it reads one world point whatever
    /// chart placement a bake chose.
    fn light_on(&self, texture: &str, normal: Vec3, at: [f32; 3]) -> f32 {
        let point = engine(at);
        for leaf in self.leaves_wearing(texture) {
            for triangle in self.triangles(leaf) {
                let [a, b, c] = self.corners(triangle);
                let scaled = (b - a).cross(c - a);
                let facing = scaled.normalize_or_zero();
                if facing.dot(normal) < 0.999 || (point - a).dot(facing).abs() > 1.0e-3 {
                    continue;
                }
                let weight = |p: Vec3, q: Vec3| {
                    (p - point).cross(q - point).dot(scaled) / scaled.length_squared()
                };
                let weights = [weight(b, c), weight(c, a), weight(a, b)];
                if weights.iter().any(|&w| w < -1.0e-4) {
                    continue;
                }
                let vertices = triangle.map(|index| &self.geometry.vertices[index as usize]);
                let uv = [0, 1].map(|axis| {
                    (0..3)
                        .map(|k| weights[k] * vertices[k].decode_lightmap_uv()[axis])
                        .sum::<f32>()
                });
                let block = vertices[0]
                    .lightmap_block
                    .checked_sub(1)
                    .unwrap_or_else(|| panic!("the {texture} face at {at:?} holds no chart"));
                return self.sample(block as usize, uv);
            }
        }
        panic!("no {texture} face at {at:?} facing {normal}");
    }

    fn sample(&self, block: usize, uv: [f32; 2]) -> f32 {
        let block = &self.lightmap.blocks[block];
        let extent = [block.width as usize, block.height as usize];
        let texel = |x: usize, y: usize| {
            let at = (y * extent[0] + x) * 8;
            f16_bits_to_f32(u16::from_le_bytes([
                block.irradiance[at],
                block.irradiance[at + 1],
            ]))
        };
        let at = [0, 1].map(|k| (uv[k] * extent[k] as f32 - 0.5).max(0.0));
        let low = at.map(|v| v as usize);
        let high = [0, 1].map(|k| (low[k] + 1).min(extent[k] - 1));
        let part = [0, 1].map(|k| at[k] - low[k] as f32);
        let row = |y: usize| texel(low[0], y) * (1.0 - part[0]) + texel(high[0], y) * part[0];
        row(low[1]) * (1.0 - part[1]) + row(high[1]) * part[1]
    }

    /// Whether each leaf's node is flagged to cast no dynamic shadow, by leaf
    /// slot.
    fn unshadowed(&self) -> Vec<bool> {
        let mut flagged = vec![false; self.bvh.leaves.len()];
        for node in &self.bvh.nodes {
            if node.flags & BVH_NODE_FLAG_NO_SHADOW != 0 {
                assert_ne!(node.flags & BVH_NODE_FLAG_LEAF, 0, "only a leaf is flagged");
                flagged[node.left_child_or_leaf_index as usize] = true;
            }
        }
        flagged
    }

    fn probes(&self) -> ReflectionProbesSection {
        ReflectionProbesSection::from_bytes(self.bake.section(SectionId::ReflectionProbes)).unwrap()
    }
}

/// Whether `leaf`'s box lies within the map-space box `min`..`max`.
fn leaf_in(leaf: &BvhLeaf, [min, max]: [[i32; 3]; 2]) -> bool {
    let (a, b) = (engine(min.map(|v| v as f32)), engine(max.map(|v| v as f32)));
    let (lo, hi) = (a.min(b) - 1.0e-3, a.max(b) + 1.0e-3);
    Vec3::from(leaf.aabb_min).cmpge(lo).all() && Vec3::from(leaf.aabb_max).cmple(hi).all()
}

fn assert_near(got: f32, want: f32, relative: f32, what: &str) {
    assert!(
        (got - want).abs() <= relative * want.abs().max(1.0e-3),
        "{what}: {got} vs {want}"
    );
}

/// Room points one opaque panel keeps dark: on the floor under the grate, and
/// on the wall at x = -128, whose light comes through the pane alone. Map +x
/// is engine -z.
const SHADED: [(Vec3, [f32; 3]); 6] = [
    (UP, [0.0, -40.0, 0.0]),
    (UP, [32.0, 0.0, 0.0]),
    (UP, [80.0, 40.0, 0.0]),
    (UP, [20.0, 48.0, 0.0]),
    (Vec3::NEG_Z, [-128.0, 60.0, 60.0]),
    (Vec3::NEG_Z, [-128.0, -60.0, 50.0]),
];

#[test]
fn a_grate_and_a_pane_bake_the_light_of_the_room_without_them() {
    let [see_through, opaque, deleted] =
        [Panels::SeeThrough, Panels::Opaque, Panels::Deleted].map(compile_room);
    let classes =
        SurfaceClassSection::from_bytes(see_through.bake.section(SectionId::SurfaceClass)).unwrap();
    for (texture, class) in [
        (GRATE, SurfaceClass::Cutout),
        (PANE, SurfaceClass::Translucent),
    ] {
        assert_eq!(
            classes
                .texture(see_through.bucket(texture) as usize)
                .class(),
            class
        );
    }

    // Texels, by world point.
    for (normal, at) in SHADED {
        let open = deleted.light_on(WHITE, normal, at);
        assert!(open > 0.0, "the open room is lit at {at:?}");
        assert_near(
            see_through.light_on(WHITE, normal, at),
            open,
            0.01,
            &format!("texel at {at:?}"),
        );
        assert!(
            opaque.light_on(WHITE, normal, at) < 0.1 * open,
            "an opaque panel shades {at:?}"
        );
    }

    // Every probe and every distance-field sample. Both grids span the room,
    // and the panels lie inside it, so the sections line up sample for sample.
    for id in [
        SectionId::OctahedralShVolume,
        SectionId::DirectShVolume,
        SectionId::ProbeDepthTiles,
        SectionId::SdfAtlas,
    ] {
        assert!(
            see_through.bake.section(id) == deleted.bake.section(id),
            "{id:?} differs from the room without the panels"
        );
        assert!(
            opaque.bake.section(id) != deleted.bake.section(id),
            "{id:?} misses the opaque panels"
        );
    }

    // The faces receive the light they pass on.
    for at in [[0.0, -40.0, 64.0], [32.0, 0.0, 64.0], [90.0, 50.0, 64.0]] {
        let lit = see_through.light_on(GRATE, UP, at);
        assert!(lit > 0.0, "the grate is lit at {at:?}");
        assert_near(
            lit,
            opaque.light_on(GRATE, UP, at),
            0.01,
            &format!("grate at {at:?}"),
        );
    }
    let pane = see_through.light_on(PANE, Vec3::NEG_Z, [-56.0, 80.0, 80.0]);
    assert!(pane > 0.0, "the pane is lit");

    // The pool's probe looks through the pane.
    let [see_through, opaque, deleted] = [&see_through, &opaque, &deleted].map(Level::probes);
    assert_eq!(see_through.probes.len(), 1);
    let (probe, open) = (see_through.probes[0], deleted.probes[0]);
    assert_eq!(probe.capture_point, open.capture_point);
    assert_eq!((probe.box_min, probe.box_max), (open.box_min, open.box_max));
    assert!(
        see_through.water.distances == deleted.water.distances,
        "the capture meets the surfaces behind the glass"
    );
    assert!(opaque.water.distances != deleted.water.distances);
    let colour = |section: &ReflectionProbesSection| -> Vec<f32> {
        section
            .colour_tile(ReflectionProbeClass::Water, 0, 0)
            .as_chunks::<16>()
            .0
            .iter()
            .flat_map(|block| decode_bc6h_block(block).unwrap())
            .flatten()
            .collect()
    };
    let (seen, open) = (colour(&see_through), colour(&deleted));
    let mean = open.iter().sum::<f32>() / open.len() as f32;
    assert!(mean > 0.0, "the capture sees lit walls");
    for (seen, open) in seen.iter().zip(&open) {
        assert!(
            (seen - open).abs() <= 0.05 * mean.max(*open),
            "captured {seen} vs {open}, mean {mean}"
        );
    }
}

// The map and its pixels stay, and only the class changes. Every stage's key
// must see it, both ways, or a warm build ships the other class's light. The
// flip re-cuts the geometry here too, so the digest tests hold it still to
// prove the class alone misses.
#[test]
fn a_class_flip_over_a_warm_cache_bakes_what_a_cold_build_does() {
    let map = room(Panels::SeeThrough);
    let mut warm = fixture(&map, &materials(Panels::Opaque));
    // Verify mode reads no lightmap cache, so a stale entry would hide.
    warm.reach_verify = false;
    let cache = warm.root().join("cache").to_string_lossy().into_owned();
    let mut flags = vec!["--jobs", "2", "--whole-load-sh", "--cache-dir", &cache];
    flags.extend(FOUR_SHADOW_SAMPLES);
    let build = |panels: Panels| {
        std::fs::write(warm.root().join("materials.toml"), materials(panels)).unwrap();
        warm.bake(&current_compiler(), "warm", "info", &flags)
            .sections
    };
    build(Panels::Opaque);
    for panels in [Panels::SeeThrough, Panels::Opaque] {
        let (warm, cold) = (build(panels), compile_room(panels).bake.sections);
        assert_eq!(
            warm.keys().collect::<Vec<_>>(),
            cold.keys().collect::<Vec<_>>()
        );
        let differing: Vec<_> = warm
            .iter()
            .filter(|&(id, bytes)| cold[id] != *bytes)
            .map(|(id, _)| SectionId::from_u32(*id))
            .collect();
        assert!(differing.is_empty(), "stale: {differing:?}");
    }
}

#[test]
fn every_face_of_a_see_through_brush_leaves_the_dynamic_shadow_draws() {
    for panels in [Panels::SeeThrough, Panels::Opaque] {
        let level = compile_room(panels);
        let unshadowed = level.unshadowed();
        let on_a_panel: Vec<bool> = level
            .bvh
            .leaves
            .iter()
            .map(|leaf| leaf_in(leaf, GRATE_BOX) || leaf_in(leaf, PANE_BOX))
            .collect();
        let trim = level.bucket(WHITE);
        assert!(
            level
                .bvh
                .leaves
                .iter()
                .zip(&on_a_panel)
                .any(|(leaf, &panel)| panel && leaf.material_bucket_id == trim),
            "the grate's trim draws in the walls' texture"
        );
        if panels == Panels::SeeThrough {
            assert_eq!(unshadowed, on_a_panel, "the whole brush, trim included");
        } else {
            assert!(!unshadowed.contains(&true), "an opaque brush casts");
        }

        // What the renderer builds each light's draw ranges from.
        let world = load_prl(&level.bake.prl.to_string_lossy());
        let bvh = match &world {
            Ok(world) => &world.bvh,
            Err(error) => panic!("the level loads: {error}"),
        };
        let index = ShadowReachIndex::new(&bvh.nodes, &bvh.leaves);
        let mut drawn = vec![false; level.geometry.indices.len()];
        for cell in 0..index.cell_count() as u32 {
            for range in index.cell_ranges(cell) {
                drawn[range.start as usize..range.end as usize].fill(true);
            }
        }
        for (leaf, unshadowed) in level.bvh.leaves.iter().zip(unshadowed) {
            let start = leaf.index_offset as usize;
            assert!(
                drawn[start..start + leaf.index_count as usize]
                    .iter()
                    .all(|&drawn| drawn != unshadowed),
                "bucket {} at {start}",
                leaf.material_bucket_id
            );
        }
    }
}

/// Whether any lightmap texel holds light.
fn any_texel_lit(level: &Level) -> bool {
    level.lightmap.blocks.iter().any(|block| {
        block
            .irradiance
            .as_chunks::<8>()
            .0
            .iter()
            .any(|texel| texel[..6].iter().any(|&byte| byte != 0))
    })
}

#[test]
fn a_light_inside_a_grate_lights_the_room_and_inside_an_opaque_brush_none() {
    let [min, max] = GRATE_BOX;
    let mut world = shell([-128, -128, 0], [128, 128, 128]);
    world.push(box_brush(min, max, GRATE));
    let map = entity("worldspawn", "", &world)
        + &entity("player_spawn", "\"origin\" \"64 100 32\"\n", &[])
        + &light("32 0 62", "");
    let [see_through, opaque] =
        [Panels::SeeThrough, Panels::Opaque].map(|panels| compile(&map, &materials(panels), &[]));

    for (normal, at) in [(UP, [0.0, -40.0, 0.0]), (Vec3::NEG_Y, [32.0, 20.0, 128.0])] {
        let lit = see_through.light_on(WHITE, normal, at);
        assert!(lit > 0.0, "light leaves the grate for {at:?}");
    }
    let buried = "Light inside solid geometry";
    assert!(!see_through.bake.log.contains(buried));
    assert!(opaque.bake.log.contains(buried));
    assert!(!any_texel_lit(&opaque), "a buried light lights nothing");
}

/// A corridor 896 units long, inside one cell, lit from above a grate
/// catwalk, with a pane standing along its wall.
fn corridor(panels: Panels) -> String {
    let mut world = shell([-448, -16, 0], [448, 16, 64]);
    if panels != Panels::Deleted {
        world.push(box_brush([-440, -12, 40], [440, 10, 44], GRATE));
        world.push(box_brush([-440, 12, 4], [440, 14, 36], PANE));
    }
    entity("worldspawn", "", &world)
        + &entity("player_spawn", "\"origin\" \"0 0 8\"\n", &[])
        + &light("0 0 58", "")
}

#[test]
fn an_oversize_pane_and_catwalk_are_cut_and_still_pass_light() {
    // 2276 texels of 0.01 m along the corridor: past one 2048 pool layer.
    let cut = |panels| {
        compile(
            &corridor(panels),
            &materials(panels),
            &["--lightmap-density", "0.01"],
        )
    };
    let [see_through, opaque, deleted] =
        [Panels::SeeThrough, Panels::Opaque, Panels::Deleted].map(cut);
    assert!(
        see_through.bake.log.contains("oversize lightmap face(s)"),
        "the cut runs"
    );
    // Six sides each, more once the cut splits the long ones.
    for (texture, area) in [
        (GRATE, 2 * (880 * 22 + 880 * 4 + 22 * 4)),
        (PANE, 2 * (880 * 32 + 880 * 2 + 32 * 2)),
    ] {
        let leaves = see_through.leaves_wearing(texture);
        assert!(leaves.len() > 6, "{texture}: the cut split its long sides");
        let bucket = see_through.bucket(texture);
        assert_eq!(
            leaves.len(),
            see_through
                .geometry
                .faces
                .iter()
                .filter(|face| face.texture_index == bucket)
                .count(),
            "{texture}: every face the cut left draws in its bucket"
        );
        assert_near(
            see_through.drawn_area(texture),
            area as f32,
            1.0e-3,
            texture,
        );
        let flagged = see_through
            .bvh
            .leaves
            .iter()
            .zip(see_through.unshadowed())
            .filter(|(leaf, flagged)| *flagged && leaf.material_bucket_id == bucket)
            .count();
        assert_eq!(flagged, leaves.len(), "{texture}: every piece is flagged");
    }
    for x in [-300.0, -150.0, -10.0, 10.0, 150.0, 300.0] {
        let at = [x, 0.0, 0.0];
        let open = deleted.light_on(WHITE, UP, at);
        assert!(open > 0.0, "the open floor is lit at {at:?}");
        assert_near(
            see_through.light_on(WHITE, UP, at),
            open,
            0.01,
            &format!("floor at {at:?}"),
        );
        assert!(opaque.light_on(WHITE, UP, at) < 0.1 * open);
        assert!(see_through.light_on(GRATE, UP, [x, 0.0, 44.0]) > 0.0);
    }
    load_prl(&see_through.bake.prl.to_string_lossy()).expect("the cut level loads");
}

#[test]
fn a_grate_catwalk_is_walkable_and_a_path_crosses_it() {
    let map = |catwalk: &[String]| {
        let mut world = shell([-128, -128, 0], [128, 128, 128]);
        // Wide enough to keep a strip past the agent radius off every edge.
        world.push(box_brush([-128, -64, 0], [-48, 64, 48], WHITE));
        world.push(box_brush([48, -64, 0], [128, 64, 48], WHITE));
        world.extend_from_slice(catwalk);
        entity("worldspawn", "", &world)
            + &entity("player_spawn", "\"origin\" \"-96 0 72\"\n", &[])
            + &light("0 0 112", "")
    };
    let path = |catwalk: &[String]| {
        let level = compile(&map(catwalk), &materials(Panels::SeeThrough), &[]);
        let section = NavMeshSection::from_bytes(level.bake.section(SectionId::NavMesh)).unwrap();
        find_path(
            &NavGraph::from_section(&section),
            engine([-88.0, 0.0, 49.0]),
            engine([88.0, 0.0, 49.0]),
        )
    };
    let catwalk = box_brush([-48, -48, 44], [48, 48, 48], GRATE);
    let crossing = path(&[catwalk]).expect("the grate joins the platforms");
    for point in crossing.iter() {
        assert!(
            (point.y - 48.0 * UNIT).abs() < 0.1,
            "the path stays up on the catwalk: {point}"
        );
    }
    assert!(path(&[]).is_none(), "nothing else joins the platforms");
}

/// Whether the navmesh joins the regions holding two points, in engine metres.
fn joined(section: &NavMeshSection, from: Vec3, to: Vec3) -> bool {
    let region_at = |point: Vec3| {
        let column = |at: f32, origin: f32| ((at - origin) / section.cell_size) as u32;
        let (x, z) = (
            column(point.x, section.origin[0]),
            column(point.z, section.origin[2]),
        );
        section
            .regions
            .iter()
            .position(|r| (r.x0..r.x1).contains(&x) && (r.z0..r.z1).contains(&z))
            .expect("the point stands on the navmesh") as u32
    };
    let (from, to) = (region_at(from), region_at(to));
    let mut reached = vec![from];
    let mut next = 0;
    while let Some(&region) = reached.get(next) {
        next += 1;
        for portal in &section.portals {
            for (a, b) in [
                (portal.region_a, portal.region_b),
                (portal.region_b, portal.region_a),
            ] {
                if a == region && !reached.contains(&b) {
                    reached.push(b);
                }
            }
        }
    }
    reached.contains(&to)
}

// 4 units is thinner than a nav cell and straddles no column centre here. The
// joined regions are the claim, not `find_path`, whose corner clearance fails
// at the free end of an opaque wall in this room too.
#[test]
fn a_full_height_pane_parts_the_navmesh_except_at_a_gap_beside_it() {
    let bake = |thickness: i32, north: i32| {
        let half = thickness / 2;
        let mut world = shell([-128, -128, 0], [128, 128, 128]);
        world.push(box_brush([-half, -128, 0], [half, north, 128], PANE));
        let map = entity("worldspawn", "", &world)
            + &entity("player_spawn", "\"origin\" \"-96 0 32\"\n", &[])
            + &light("64 0 112", "");
        let level = compile(&map, &materials(Panels::SeeThrough), &[]);
        NavMeshSection::from_bytes(level.bake.section(SectionId::NavMesh)).unwrap()
    };
    let ends = [engine([-88.0, -64.0, 1.0]), engine([88.0, -64.0, 1.0])];
    for thickness in [4, 16] {
        // The gap runs from y = 32 to the north wall.
        let section = bake(thickness, 32);
        assert!(joined(&section, ends[0], ends[1]), "the gap is open");
        // Map north is engine -x, and the pane stands at engine z = 0.
        let edge = |cell: u32, axis: usize| section.origin[axis] + cell as f32 * section.cell_size;
        for region in &section.regions {
            let over_the_line = edge(region.z0, 2) < 0.0 && edge(region.z1, 2) > 0.0;
            assert!(
                !over_the_line || edge(region.x1, 0) <= -32.0 * UNIT,
                "{thickness} units thick: a region runs through the pane: {region:?}"
            );
        }

        assert!(
            !joined(&bake(thickness, 128), ends[0], ends[1]),
            "{thickness} units thick: the pane parts the room"
        );
    }
}
#[test]
fn a_see_through_area_light_lights_the_wall_it_faces() {
    const GLOW: &str = "bounce/glow";
    // Free-standing: clear of the wall behind it.
    let panel = box_brush([-112, -32, 32], [-108, 32, 96], GLOW);
    let map = entity("worldspawn", "", &shell([-128, -128, 0], [128, 128, 128]))
        + &entity("player_spawn", "\"origin\" \"0 0 32\"\n", &[])
        + &entity(
            "light_area",
            "\"light\" \"600\"\n\"_falloff_range\" \"512\"\n",
            &[panel],
        );
    // A diffuse with holes, or solid; the one `_e` map either way. Without a
    // `surface` line the holes make it a cutout.
    let lit_by = |holes: bool, surface: Option<&str>| {
        let materials = surface.map_or_else(String::new, |surface| {
            format!("[\"{GLOW}\"]\nsurface = \"{surface}\"\n")
        });
        let fixture = fixture(&map, &materials);
        write_png(&fixture.texture("glow"), |texel| {
            let hole = holes && texel.is_multiple_of(4);
            [255, 255, 255, if hole { 0 } else { 255 }]
        });
        write_texture(fixture.root(), "glow_e", [255, 255, 255]);
        bake(fixture, &["--jobs", "2", "--no-cache"])
    };
    // One control for both: forced opaque, holes and all.
    let opaque = lit_by(true, Some("opaque"));
    assert!(!opaque.unshadowed().contains(&true));
    for (panel, see_through) in [
        ("translucent", lit_by(false, Some("translucent"))),
        ("cutout", lit_by(true, None)),
    ] {
        assert!(see_through.unshadowed().contains(&true), "{panel}");
        // The wall at x = 128 faces map -x, engine +z.
        for at in [[128.0, 0.0, 64.0], [128.0, 60.0, 30.0]] {
            let lit = see_through.light_on(WHITE, Vec3::Z, at);
            assert!(lit > 0.0, "{panel}: the wall is lit at {at:?}");
            assert_near(
                lit,
                opaque.light_on(WHITE, Vec3::Z, at),
                0.02,
                &format!("{panel}: wall at {at:?}"),
            );
        }
    }
}

#[test]
fn a_cutout_plate_derives_the_probe_an_opaque_one_does_and_a_translucent_none() {
    // One unit thick on the wall at x = 128: a cutout's capture box reaches
    // the wall through it, an opaque plate's stops at its face. Only its
    // front is glossy, or each thin edge would take a probe of its own.
    let plate = box_brush_sides(
        [127, -64, 16],
        [128, 64, 112],
        [GRATE, WHITE, WHITE, WHITE, WHITE, WHITE],
    );
    let mut world = shell([-128, -128, 0], [128, 128, 128]);
    world.push(plate);
    let map = entity("worldspawn", "", &world)
        + &entity("player_spawn", "\"origin\" \"0 0 32\"\n", &[])
        + &light("0 0 96", "");
    let probes = |materials: &str| {
        let fixture = fixture(&map, materials);
        write_texture(fixture.root(), "grate_s", [255, 255, 255]);
        write_texture(fixture.root(), "grate_p", [200, 200, 200]);
        bake(fixture, &["--jobs", "2", "--no-cache"])
    };
    let cutout = probes("");
    let opaque = probes(&format!("[\"{GRATE}\"]\nsurface = \"opaque\"\n"));
    let translucent = probes(&format!("[\"{GRATE}\"]\nsurface = \"translucent\"\n"));

    for level in [&cutout, &opaque] {
        let section = level.probes();
        assert_eq!(section.probes.len(), 1, "one probe for the plate");
        assert_eq!(section.tile_count(ReflectionProbeClass::World), 1);
        let bucket = level.bucket(GRATE);
        assert!(!section.world_bindings.is_empty());
        for binding in &section.world_bindings {
            let face = &level.geometry.faces[binding.face as usize];
            assert_eq!(face.texture_index, bucket, "only the plate reflects");
        }
    }
    let (seen, want) = (cutout.probes().probes[0], opaque.probes().probes[0]);
    let near = |a: [f32; 3], b: [f32; 3], what: &str| {
        let gap = (Vec3::from(a) - Vec3::from(b)).length();
        assert!(gap <= 1.1 * UNIT, "{what}: {a:?} vs {b:?}");
    };
    near(seen.capture_point, want.capture_point, "capture point");
    near(seen.box_min, want.box_min, "box minimum");
    near(seen.box_max, want.box_max, "box maximum");

    let none = translucent
        .bake
        .sections
        .get(&(SectionId::ReflectionProbes as u32))
        .map(|bytes| ReflectionProbesSection::from_bytes(bytes).unwrap());
    assert!(
        none.is_none_or(|section| section.probes.is_empty()),
        "a translucent plate derives no probe"
    );
}
