//! A room under a sky face through the real compiler: what the level carries,
//! what it keeps from a level with no sky, what the build says, and what the
//! loader hands back.
//!
//! The byte-identity test is opt-in: set `POSTRETRO_SKY_BASELINE_PRL_BUILD` to
//! a `prl-build` built from before skies (engine source `144f68efc`) by the same
//! Rust toolchain as this one. Without it that test is ignored, and fails if
//! asked for by name.
//!
//! See: context/lib/build_pipeline.md §Compiler pipeline

mod coloured_bounce_support;

use std::collections::BTreeSet;
use std::path::PathBuf;

use coloured_bounce_support::fixtures::{
    Appearance, box_brush, box_brush_sides, mover_entity, room_map, without_fluid,
};
use coloured_bounce_support::{Bake, Fixture, Run, cache_tally, current_compiler, write_png};
use postretro_level_format::cells::CellsSection;
use postretro_level_format::level_load_cost::{
    LevelLoad, LevelLoadSections, LevelModels, LoadTerm,
};
use postretro_level_format::portals::PortalsSection;
use postretro_level_format::sky::{
    ORDER_OUTSIDE, SKIP_SOLID, SkyAtlases, SkyImage, SkyLayerKind, SkySection,
};
use postretro_level_format::surface_class::{SurfaceClassSection, TextureSurface};
use postretro_level_format::{SectionId, read_container};
use postretro_level_loader::{decode_skies, load_prl};

const BASELINE_ENV: &str = "POSTRETRO_SKY_BASELINE_PRL_BUILD";

const ROOF: &str = "bounce/roof";
const WALL: &str = "bounce/white";
const FENCE: &str = "bounce/fence";

const SKY_TOML: &str = "[\"bounce/roof\"]\nsky = \"rooftop\"\n";
const MISSING: &str = "sky = \"rooftop\" names no sky the mod lists";
const MIXED: &str =
    "wears the sky texture 'bounce/roof' and the see-through texture 'bounce/fence'";

/// One sky of one overhead layer and one ring, the ring shared with a second
/// sky no face wears.
const SKIES: &str = r#"
// The mod's skies.
import { defineSky, defineSkyControl, drivenBy, horizonLayer, overheadLayer } from "postretro/sky";
import { night } from "./skies/tokens";

const tower = defineSkyControl();
const rooftop = defineSky({
  zenith: night.zenith, horizon: [0.1, 0.04, 0.02], wind: 90,
  moon: { angles: [-40, 200, 0], color: [0.1, 0.16, 0.17] },
  cityGlow: { color: [0.62, 0.2, 0.075], strength: 1 },
  layers: [
    overheadLayer({ image: "skies/clouds", height: 300, texel: 4.5, speed: 8 }),
    horizonLayer({ image: "skies/city", arc: 180,
      visible: drivenBy(tower, { order: "skies/city_order" }) }),
  ],
});
const unworn = defineSky({ layers: "not a list" } as any);
export default [rooftop, unworn];
"#;

const TOKENS: &str = "export const night = { zenith: [0.01, 0.02, 0.03] } as const;\n";
/// The room, lit by one point light, under `ceiling`.
fn room(ceiling: &str) -> String {
    let brick = box_brush([-144, -144, 128], [144, 144, 144], WALL);
    let room = without_fluid(room_map(Appearance::RedWall, true, false));
    assert!(room.contains(&brick));
    room.replacen(&brick, ceiling, 1)
}

/// One ceiling brush whose underside is the sky.
fn sky_ceiling() -> String {
    let sides = [WALL, WALL, WALL, WALL, ROOF, WALL];
    box_brush_sides([-144, -144, 128], [144, 144, 144], sides)
}

/// `map` over a holed roof texture and a holed fence, with the sky's images.
fn fixture(map: &str) -> Fixture {
    let mut fixture = Fixture::new(map, true);
    fixture.reach_verify = false;
    let holed = |texel| [40, 60, 90, if texel == 37 { 0 } else { 255 }];
    write_png(&fixture.texture("roof"), holed);
    write_png(&fixture.texture("fence"), holed);
    let skies = fixture.root().join("textures/skies");
    std::fs::create_dir_all(&skies).unwrap();
    write_png(&skies.join("clouds.png"), |texel| {
        [texel as u8, 20, 30, 128]
    });
    write_png(&skies.join("city.png"), |texel| {
        [7, texel as u8, 9, if texel < 64 { 0 } else { 255 }]
    });
    write_png(&skies.join("city_order.png"), |texel| [texel as u8; 4]);
    write(&fixture, "materials.toml", SKY_TOML);
    write(&fixture, "skies.ts", SKIES);
    write(&fixture, "skies/tokens.ts", TOKENS);
    fixture
}

fn write(fixture: &Fixture, name: &str, text: &str) {
    let path = fixture.root().join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn run(fixture: &Fixture, label: &str, flags: &[&str]) -> Run {
    let mut all = vec!["--jobs", "2", "--soft-shadow-samples", "4"];
    all.extend(flags);
    fixture.run(&current_compiler(), label, "info", &all)
}

/// A build that a leak would fail.
fn sealed(fixture: &Fixture, label: &str) -> Bake {
    run(fixture, label, &["--no-cache", "--fail-on-leak"]).into_bake()
}

fn warned(log: &str, warning: &str) -> usize {
    log.lines()
        .filter(|line| line.starts_with("[WARN") && line.contains(warning))
        .count()
}

fn surface(bake: &Bake, name: &str) -> TextureSurface {
    let table = SurfaceClassSection::from_bytes(bake.section(SectionId::SurfaceClass)).unwrap();
    let index = bake.names().iter().position(|held| held == name);
    table.texture(index.unwrap_or_else(|| panic!("no texture `{name}`")))
}

fn sky(bake: &Bake) -> Option<SkySection> {
    let bytes = bake.sections.get(&(SectionId::Sky as u32))?;
    Some(SkySection::from_bytes(bytes.clone()).expect("a sound section"))
}

/// Whether a chain of portals joins the room's west half to its east half.
fn halves_join(bake: &Bake) -> bool {
    const UNIT: f32 = 0.0254;
    let cells = CellsSection::from_bytes(bake.section(SectionId::Cells)).unwrap();
    let portals = PortalsSection::from_bytes(bake.section(SectionId::Portals)).unwrap();
    // The open cells holding a point 64 units up, by its map-space x.
    let cells_at = |x: f32| -> Vec<u32> {
        let at = [0.0, 64.0 * UNIT, -x * UNIT];
        let ids = 0..cells.cells.len() as u32;
        let found: Vec<u32> = ids
            .filter(|&id| {
                let cell = &cells.cells[id as usize];
                !cell.is_solid()
                    && !cell.is_exterior()
                    && (0..3).all(|axis| {
                        (cell.bounds_min[axis]..=cell.bounds_max[axis]).contains(&at[axis])
                    })
            })
            .collect();
        assert!(!found.is_empty(), "no open cell at x {x}");
        found
    };
    let (mut reached, far) = (cells_at(-64.0), cells_at(64.0));
    let mut next = 0;
    while next < reached.len() {
        for portal in &portals.portals {
            let sides = [portal.front_leaf, portal.back_leaf];
            if sides.contains(&reached[next]) {
                for side in sides {
                    if !reached.contains(&side) {
                        reached.push(side);
                    }
                }
            }
        }
        next += 1;
    }
    far.iter().any(|cell| reached.contains(cell))
}

/// The sections the two bakes disagree on.
fn unlike(a: &Bake, b: &Bake) -> BTreeSet<u32> {
    let ids = a.sections.keys().chain(b.sections.keys()).copied();
    ids.filter(|id| a.sections.get(id) != b.sections.get(id))
        .collect()
}

fn ids(ids: &[SectionId]) -> BTreeSet<u32> {
    ids.iter().map(|&id| id as u32).collect()
}

fn decoded(section: &SkySection) -> Vec<SkyImage> {
    let mut images = Vec::new();
    decode_skies(section, |_, image| images.push(image));
    images
}

/// The RGBA texels of one of the fixture's skies' PNGs.
fn authored(fixture: &Fixture, name: &str) -> Vec<u8> {
    let path = fixture.root().join(format!("textures/skies/{name}.png"));
    image::open(path).unwrap().to_rgba8().into_raw()
}

/// Copies the files of `from`, and of the folders in it, into `to`.
fn copy_folder(from: &std::path::Path, to: &std::path::Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap().map(Result::unwrap) {
        let (path, copy) = (entry.path(), to.join(entry.file_name()));
        if path.is_dir() {
            copy_folder(&path, &copy);
        } else {
            std::fs::copy(&path, &copy).unwrap();
        }
    }
}

// The dev mod's own scripts and images, as every capture of its rooftop has
// them. `tools/measure_sky.py` picks layers by their place in this list.
#[test]
fn the_dev_mods_rooftop_builds_whole_with_only_its_tower_free_to_fall() {
    const TILES_ACROSS: usize = 96;
    // Where the tower is painted, in the near skyline's texels.
    const TOWER: std::ops::RangeInclusive<usize> = 404..=437;
    let fixture = fixture(&room(&sky_ceiling()));
    let dev = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../content/dev");
    for folder in ["skies", "textures/skies"] {
        copy_folder(&dev.join(folder), &fixture.root().join(folder));
    }
    std::fs::copy(dev.join("skies.ts"), fixture.root().join("skies.ts")).unwrap();

    let bake = sealed(&fixture, "dev-rooftop");
    assert_eq!(warned(&bake.log, "sky"), 0, "{}", bake.log);
    let section = sky(&bake).expect("the level has a sky");
    let names: Vec<&str> = section.controls.iter().map(|held| &*held.name).collect();
    assert_eq!(
        BTreeSet::from_iter(names),
        BTreeSet::from(["power", "clouds", "tower", "dust", "strike", "storm"])
    );
    let layers = &section.skies[0].layers;
    let kinds: Vec<_> = layers
        .iter()
        .map(|layer| match layer.kind {
            SkyLayerKind::Overhead { height, .. } => ("over", height),
            SkyLayerKind::Horizon { distance, .. } => ("round", distance.unwrap_or(0.0)),
        })
        .collect();
    let (over, round) = (|height| ("over", height), |distance| ("round", distance));
    assert_eq!(
        kinds,
        [
            over(2000.0),
            over(780.0),
            over(300.0),
            round(900.0),
            round(0.0),
            round(0.0),
            round(240.0),
            round(240.0),
            round(0.0),
            round(0.0),
            round(200.0),
        ]
    );

    let near_city = &layers[6];
    let tiles: Vec<&[u8]> = near_city.skip.chunks(TILES_ACROSS).collect();
    let feet = tiles.last().expect("the skyline has rows");
    let solid = feet.iter().filter(|&&class| class == SKIP_SOLID).count();
    assert!(solid > 64, "{solid} solid tiles along the skyline's feet");
    assert!(tiles[8][51..54].iter().all(|&class| class != SKIP_SOLID));
    let falls = &decoded(&section)[usize::from(near_city.visible[0].orders[0])];
    let mut painted = 0;
    for (at, &place) in falls.bytes.iter().enumerate() {
        if place != ORDER_OUTSIDE {
            assert!(TOWER.contains(&(at % falls.width as usize)), "texel {at}");
            painted += 1;
        }
    }
    assert!(painted > 0, "the tower falls");
}

#[test]
fn a_room_under_a_sky_face_is_the_room_under_a_wall_that_reflects_nothing() {
    let fixture = fixture(&room(&sky_ceiling()));
    let under_sky = sealed(&fixture, "sky");
    assert_eq!(warned(&under_sky.log, "sky"), 0, "{}", under_sky.log);
    assert_eq!(surface(&under_sky, ROOF), TextureSurface::Sky);
    assert_eq!(surface(&under_sky, WALL), TextureSurface::Opaque);

    // The loader reads the section back equal, and its images texel for texel.
    let section = sky(&under_sky).expect("the level carries its sky");
    let world = load_prl(under_sky.prl.to_str().unwrap()).expect("the level loads");
    assert_eq!(world.sky.as_ref(), Some(&section));
    assert_eq!(section.skies.len(), 1, "the unworn sky is not in the level");
    let rooftop = &section.skies[0];
    // The ceiling's underside, 128 units up and centred on the origin.
    for (axis, middle) in [(0, 0.0), (1, 128.0 * 0.0254), (2, 0.0)] {
        let off = (rooftop.anchor[axis] - middle).abs();
        assert!(off < 1.0e-3, "{:?}", rooftop.anchor);
    }
    let images = decoded(&section);
    let of = |index: u16| &images[usize::from(index)];
    let [clouds, city] = rooftop.layers.as_slice() else {
        panic!("two layers: {:?}", rooftop.layers);
    };
    assert_eq!(of(clouds.colour).bytes, authored(&fixture, "clouds"));
    assert_eq!(of(city.colour).bytes, authored(&fixture, "city"));

    for line in [
        "Skies: 1 sky(s), 3 image(s) of ",
        "rooftop: 2 layer(s), 1 control(s), images 2304 bytes decoded and ",
        "; 0 layer(s) dropped; 1 face(s)",
    ] {
        assert!(under_sky.log.contains(line), "{line}\n{}", under_sky.log);
    }

    // With its sky missing the texture is a wall: one warning, no section, and
    // the room's shape and the lamp's own light as they were. Only what the
    // ceiling throws back changes, since a sky face throws nothing back.
    write(&fixture, "skies.ts", "export default [];");
    let without = sealed(&fixture, "missing");
    assert_eq!(warned(&without.log, MISSING), 1, "{}", without.log);
    assert_eq!(surface(&without, ROOF), TextureSurface::Opaque);
    let changed = unlike(&under_sky, &without);
    let marked = ids(&[SectionId::Sky, SectionId::SurfaceClass]);
    assert!(changed.is_superset(&marked), "{changed:?}");
    let bounce = ids(&[SectionId::OctahedralShVolume, SectionId::ClusterShPayloads]);
    assert!(!changed.is_disjoint(&bounce), "{changed:?}");
    let kept = ids(&[
        SectionId::Geometry,
        SectionId::TextureNames,
        SectionId::Bvh,
        SectionId::Cells,
        SectionId::Portals,
        SectionId::CellVisibility,
        SectionId::NavMesh,
        SectionId::Lightmap,
        SectionId::ShadowmaskAtlas,
        SectionId::ChunkLightList,
        SectionId::BillboardDirectScatterVolume,
        SectionId::SdfAtlas,
    ]);
    let touched: Vec<_> = changed.intersection(&kept).collect();
    assert!(touched.is_empty(), "{touched:?}");
    assert!(under_sky.sidecars == without.sidecars);

    // That wall is the one an author gets by asking for an opaque texture, so
    // the PNG's clear texel makes no hole.
    write(
        &fixture,
        "materials.toml",
        "[\"bounce/roof\"]\nsurface = \"opaque\"\n",
    );
    let opaque = sealed(&fixture, "opaque");
    assert_eq!(unlike(&without, &opaque), BTreeSet::new());
    assert!(without.sidecars == opaque.sidecars);
}

// The build's share, the built file and the loaded level each hand their price
// the same sky, so no window or load beside another level leaves it out.
#[test]
fn a_seamless_seams_share_counts_the_levels_sky_images() {
    let door = format!(
        "{{\n\"classname\" \"level_seam\"\n\"name\" \"door\"\n\"target\" \"next\"\n\
         \"mode\" \"seamless\"\n{}\n}}\n",
        box_brush([-16, -16, 0], [16, 16, 64], WALL)
    );
    let fixture = fixture(&format!("{}{door}", room(&sky_ceiling())));
    let flags = ["--jobs", "2", "--soft-shadow-samples", "4", "--no-cache"];
    let bake = fixture.bake(&current_compiler(), "seam", "info,seam_share=debug", &flags);
    let held = SkyAtlases::of(&sky(&bake).expect("the ceiling wears one")).bytes();
    let label = LoadTerm::SkyImages.label();
    let line = format!("Level load, {label}: {held} bytes");
    assert!(
        held > 0 && bake.log.contains(&line),
        "`{line}` in\n{}",
        bake.log
    );

    let priced = |load: LevelLoad<'_>| SkyAtlases::of(load.sky.expect("its sky")).bytes();
    let file = std::fs::read(&bake.prl).unwrap();
    let meta = read_container(&mut &file[..]).unwrap();
    let sections = LevelLoadSections::from_prl(&file, &meta).unwrap();
    assert_eq!(priced(sections.load()), held);
    let world = load_prl(bake.prl.to_str().unwrap()).unwrap();
    assert_eq!(priced(world.priced_load(LevelModels::default())), held);
}

#[test]
fn a_raw_and_a_zstd_build_hold_the_same_sky() {
    let fixture = fixture(&room(&sky_ceiling()));
    let [raw, zstd] = ["raw", "zstd"].map(|codec| {
        let bake = run(&fixture, codec, &["--no-cache", "--section-codec", codec]).into_bake();
        sky(&bake).expect("a sky")
    });
    assert_ne!(raw.images, zstd.images, "stored apart");
    assert_eq!(decoded(&raw), decoded(&zstd));
    let records = |section: &SkySection| {
        (
            section.controls.clone(),
            section.skies.clone(),
            section.textures.clone(),
        )
    };
    assert_eq!(records(&raw), records(&zstd));
}

#[test]
fn a_sky_and_a_fence_on_one_brush_seal_nothing_until_split() {
    // A partition from wall to wall and floor to ceiling, its west side the sky.
    let divided = |partition: &str| {
        let ceiling = box_brush([-144, -144, 128], [144, 144, 144], WALL);
        room(&format!("{ceiling}\n{partition}"))
    };
    let faced = |max: [i32; 3], others: &str| {
        let sides = [ROOF, others, others, others, others, others];
        box_brush_sides([-8, -128, 0], max, sides)
    };
    let fixture = fixture(&divided(&faced([8, 128, 128], FENCE)));
    let mixed = sealed(&fixture, "mixed");
    assert_eq!(warned(&mixed.log, MIXED), 1, "{}", mixed.log);
    assert!(halves_join(&mixed), "it seals nothing");
    assert_eq!(surface(&mixed, ROOF), TextureSurface::Sky);
    assert!(surface(&mixed, FENCE).is_see_through());
    assert!(sky(&mixed).is_some());

    let split = format!(
        "{}\n{}",
        faced([0, 128, 128], WALL),
        box_brush([0, -128, 0], [8, 128, 128], FENCE),
    );
    std::fs::write(&fixture.map, divided(&split)).unwrap();
    let split = sealed(&fixture, "split");
    assert_eq!(warned(&split.log, MIXED), 0, "{}", split.log);
    assert!(!halves_join(&split), "the sky's brush seals");
    assert_eq!(surface(&split, ROOF), TextureSurface::Sky);
    assert!(sky(&split).is_some());
}

#[test]
fn a_sky_on_a_mover_or_beside_another_key_warns_and_builds() {
    let map = format!(
        "{}{}",
        without_fluid(room_map(Appearance::RedWall, true, false)),
        mover_entity(ROOF)
    );
    let fixture = fixture(&map);
    write(
        &fixture,
        "materials.toml",
        "[\"bounce/roof\"]\nsky = \"rooftop\"\nsurface = \"translucent\"\n",
    );
    let bake = sealed(&fixture, "mover");
    for warning in [
        "kinematic_mover 'lift' wears sky texture(s) 'bounce/roof'",
        "sky wins over surface, which it ignores",
    ] {
        assert_eq!(warned(&bake.log, warning), 1, "{warning}\n{}", bake.log);
    }
    assert!(sky(&bake).is_none(), "no drawn static face wears it");
    assert_eq!(surface(&bake, ROOF), TextureSurface::Opaque);
}

#[test]
fn a_warm_build_serves_the_sky_and_an_edit_rebuilds_it_alone() {
    let fixture = fixture(&room(&sky_ceiling()));
    let cache = fixture.root().join("cache").to_string_lossy().into_owned();
    let cached = |fixture: &Fixture| run(fixture, "cached", &["--cache-dir", &cache]).into_bake();
    let tally = |bake: &Bake| cache_tally(&bake.log);
    cached(&fixture);
    let warm = cached(&fixture);
    assert_eq!(tally(&warm).get("sky"), Some(&(1, 0)), "{}", warm.log);

    // A comment, and a sky no face wears: nothing bakes again.
    for skies in [
        format!("// Edited.\n{SKIES}"),
        SKIES.replace("\"not a list\"", "\"still not a list\""),
    ] {
        write(&fixture, "skies.ts", &skies);
        let same = cached(&fixture);
        assert_eq!(unlike(&warm, &same), BTreeSet::new(), "{skies}");
        assert_eq!(tally(&same), tally(&warm), "{}", same.log);
    }

    write(&fixture, "skies/tokens.ts", &TOKENS.replace("0.03", "0.3"));
    let turned = cached(&fixture);
    assert_eq!(unlike(&warm, &turned), ids(&[SectionId::Sky]));
    let mut expected = tally(&warm);
    expected.insert("sky".into(), (0, 1));
    assert_eq!(tally(&turned), expected, "no other stage bakes again");
}

#[test]
fn what_is_wrong_with_one_layer_is_named_and_costs_that_layer_alone() {
    let fixture = fixture(&room(&sky_ceiling()));
    write(
        &fixture,
        "skies.ts",
        r#"
        import { defineSky, defineSkyLayer, overheadLayer } from "postretro/sky";
        const cloud = { image: "skies/clouds", height: 300, texel: 4.5 };
        const broken = defineSkyLayer(() => { throw new Error("no clouds"); });
        const rooftop = defineSky({
          zenith: [0, 0, 0], horizon: [0, 0, 0], wind: 0,
          moon: { angles: [-40, 200, 0], color: [0.1, 0.1, 0.1] },
          cityGlow: { color: [0.6, 0.2, 0.1], strength: 1 },
          layers: [
            overheadLayer(cloud),
            broken(),
            { kind: "dome", image: "skies/clouds" } as any,
            overheadLayer({ ...cloud, image: "skies/nowhere" }),
            overheadLayer({ ...cloud, height: -1 }),
          ],
        });
        export default [rooftop];
        "#,
    );
    let built = sealed(&fixture, "layers");
    assert_eq!(surface(&built, ROOF), TextureSurface::Sky);
    assert_eq!(sky(&built).expect("a sky").skies[0].layers.len(), 1);
    for named in [
        "sky 'rooftop', layer 2 'broken': the function that makes it failed: ",
        "sky 'rooftop', layer 3 (skies/clouds), `kind`: ",
        "skies/nowhere",
        "sky 'rooftop', layer 5 (skies/clouds), `height`: ",
    ] {
        assert!(warned(&built.log, named) >= 1, "{named}\n{}", built.log);
    }

    // A sky takes its `const`'s name, so renaming only that unnames the texture.
    let renamed = SKIES
        .replace("const rooftop", "const roof")
        .replace("[rooftop, unworn]", "[roof, unworn]");
    write(&fixture, "skies.ts", &renamed);
    let unnamed = sealed(&fixture, "renamed");
    assert_eq!(warned(&unnamed.log, MISSING), 1, "{}", unnamed.log);
}

/// The sky module is evaluated alone, and a fault in it costs the sky, never
/// the build.
#[test]
fn a_broken_start_script_leaves_the_sky_and_a_broken_sky_module_leaves_a_wall() {
    let fixture = fixture(&room(&sky_ceiling()));
    write(
        &fixture,
        "start-script.ts",
        "throw new Error(\"broken mod\");",
    );
    let skied = sealed(&fixture, "broken-start");
    assert_eq!(warned(&skied.log, "sky"), 0, "{}", skied.log);
    assert_eq!(surface(&skied, ROOF), TextureSurface::Sky);
    assert!(sky(&skied).is_some());

    write(&fixture, "skies.ts", "throw new Error(\"no sky today\");");
    let walled = sealed(&fixture, "broken-sky");
    assert_eq!(surface(&walled, ROOF), TextureSurface::Opaque);
    assert!(sky(&walled).is_none());
    assert_eq!(warned(&walled.log, MISSING), 1, "{}", walled.log);
    assert_eq!(
        warned(&walled.log, "cannot read the mod's skies"),
        1,
        "{}",
        walled.log
    );

    // The same sky from Luau, which a mod writes instead.
    std::fs::remove_file(fixture.root().join("skies.ts")).unwrap();
    write(&fixture, "skies.luau", "return { { name = \"rooftop\" } }");
    let named = sealed(&fixture, "luau");
    assert_eq!(warned(&named.log, MISSING), 0, "{}", named.log);
}

/// What a mod says of skies reaches no level that shows none: neither its bytes
/// nor what it caches.
#[test]
fn a_level_with_no_sky_keeps_no_trace_of_its_mods_skies() {
    let fixture = fixture(&without_fluid(room_map(Appearance::RedWall, true, false)));
    // A module that would warn if the build ran it.
    write(&fixture, "skies.ts", "throw new Error(\"sky module ran\");");
    let bake = |label: &str| {
        let cache = fixture.root().join(format!("{label}-cache"));
        run(&fixture, label, &["--cache-dir", cache.to_str().unwrap()]).into_bake()
    };
    let beside = bake("beside");
    std::fs::remove_file(fixture.root().join("skies.ts")).unwrap();
    std::fs::remove_file(fixture.root().join("materials.toml")).unwrap();
    let without = bake("without");

    assert_eq!(unlike(&beside, &without), BTreeSet::new());
    assert!(beside.sidecars == without.sidecars);
    assert!(sky(&beside).is_none());
    let tally = cache_tally(&beside.log);
    assert!(!tally.contains_key("sky"), "{tally:?}");
    assert_eq!(tally, cache_tally(&without.log));
    for bake in [&beside, &without] {
        assert_eq!(warned(&bake.log, "sky"), 0, "{}", bake.log);
        assert!(!bake.log.contains("Skies"), "{}", bake.log);
    }
}

/// The level with no sky, by the compiler before skies and by this one, cold
/// and warm. A bake that asks how a ray meets a sky face answers under a new
/// tracer epoch, so nothing traced is served across the two; what each compiler
/// serves from its own cache is the same.
#[test]
#[ignore = "opt-in comparison: set POSTRETRO_SKY_BASELINE_PRL_BUILD to the prl-build from before skies"]
fn a_level_with_no_sky_bakes_and_warms_as_before() {
    let before = PathBuf::from(std::env::var(BASELINE_ENV).expect(BASELINE_ENV));
    let mut fixture = Fixture::new(&room_map(Appearance::RedWall, true, true), true);
    fixture.reach_verify = false;
    let bake = |compiler: &PathBuf, label: &str| {
        let cache = fixture.root().join(format!("{label}-cache"));
        let cache = cache.to_string_lossy();
        let flags = ["--soft-shadow-samples", "4", "--cache-dir", &*cache];
        fixture.bake(compiler, label, "info", &flags)
    };
    let old = bake(&before, "before");
    let old_warm = bake(&before, "before");
    bake(&current_compiler(), "after");
    let new_warm = bake(&current_compiler(), "after");
    let cold = ["--soft-shadow-samples", "4", "--no-cache"];
    let new_cold = fixture.bake(&current_compiler(), "cold", "info", &cold);

    for new in [&new_warm, &new_cold] {
        assert_eq!(unlike(&old, new), ids(&[SectionId::SurfaceClass]));
        assert!(old.sidecars == new.sidecars);
        // Only the version word differs.
        let table = SectionId::SurfaceClass;
        assert_eq!(old.section(table)[2..], new.section(table)[2..]);
        assert!(!new.log.contains("Skies:"), "{}", new.log);
    }
    println!(
        "{} sections, {} sidecars; {:?}",
        old.sections.len(),
        old.sidecars.len(),
        cache_tally(&new_warm.log)
    );
    assert_eq!(cache_tally(&new_warm.log), cache_tally(&old_warm.log));
}
