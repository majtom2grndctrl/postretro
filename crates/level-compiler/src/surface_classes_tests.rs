// The class rule on written textures and on the brushes that wear them.
// See: context/lib/testing_guide.md

use std::path::Path;

use log::Level;
use postretro_test_log_capture::LogCapture;

use super::*;
use crate::diffuse_alpha::DIFFUSE_ALPHA_STAGE_ID;
use crate::map_data::{KinematicMoveMode, MapKinematicMover};
use crate::map_format::MapFormat;

/// Write `name` under `root` with every texel opaque but one, of `alpha`.
fn paint(root: &Path, name: &str, alpha: u8) {
    let path = root.join(format!("{name}.png"));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut image = image::RgbaImage::from_pixel(8, 8, image::Rgba([90, 90, 90, 255]));
    image.get_pixel_mut(5, 2).0[3] = alpha;
    image.save(path).unwrap();
}

/// A map of one worldspawn brush per entry of `textures`: its top wears the
/// texture and its other sides `test/wall`.
fn map_of(textures: &[&str]) -> MapData {
    let brushes: String = textures
        .iter()
        .enumerate()
        .map(|(index, texture)| {
            let (x0, x1) = (index * 128, index * 128 + 64);
            format!(
                "{{\n\
                 ( {x0} 0 0 ) ( {x0} 1 0 ) ( {x0} 0 1 ) test/wall 0 0 0 1 1\n\
                 ( {x0} 0 0 ) ( {x0} 0 1 ) ( {x1} 0 0 ) test/wall 0 0 0 1 1\n\
                 ( {x0} 0 0 ) ( {x1} 0 0 ) ( {x0} 1 0 ) test/wall 0 0 0 1 1\n\
                 ( {x1} 64 64 ) ( {x0} 64 64 ) ( {x1} 65 64 ) {texture} 0 0 0 1 1\n\
                 ( {x1} 64 64 ) ( {x1} 64 65 ) ( {x0} 64 64 ) test/wall 0 0 0 1 1\n\
                 ( {x1} 64 64 ) ( {x1} 64 65 ) ( {x1} 65 64 ) test/wall 0 0 0 1 1\n\
                 }}\n"
            )
        })
        .collect();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("classes.map");
    std::fs::write(
        &path,
        format!("{{\n\"classname\" \"worldspawn\"\n{brushes}}}\n"),
    )
    .unwrap();
    let map = crate::parse::parse_map_file(&path, MapFormat::IdTech2).expect("the map parses");
    assert!(map.brush_volumes.iter().all(|brush| brush.sides.len() == 6));
    map
}

fn mover(brush_volumes: Vec<BrushVolume>) -> MapKinematicMover {
    MapKinematicMover {
        mover_id: 0,
        name: "gate".to_string(),
        tags: Vec::new(),
        origin: glam::DVec3::ZERO,
        authored_origin: None,
        nodes: Vec::new(),
        speed: 1.0,
        wait_ms: 0.0,
        spin_axis: [0.0; 3],
        spin_speed_deg_s: 0.0,
        spin_accel_deg_s2: 0.0,
        carry_yaw: false,
        block_policy: "displace".to_string(),
        crush_damage: 0.0,
        crush_interval_ms: 0.0,
        auto_close_ms: None,
        open_event: None,
        close_event: None,
        blocked_event: None,
        crush_event: None,
        open_sound: None,
        close_sound: None,
        blocked_sound: None,
        crush_sound: None,
        move_mode: KinematicMoveMode::Once,
        start_on_spawn: false,
        brush_volumes,
        crush_damage_type: None,
        light_ramp_start: 0.0,
        light_ramp_end: 1.0,
        light_bounces: None,
        light_poses: None,
    }
}

const TOML: &str = "mod/materials.toml";

/// Class `map` over the textures under `root`, with no cache.
fn classes_of(map: &MapData, root: &Path, toml: &str) -> SurfaceClasses {
    classes_through(None, map, root, toml)
}

fn classes_through(
    cache: Option<&StageCache>,
    map: &MapData,
    root: &Path,
    toml: &str,
) -> SurfaceClasses {
    SurfaceClasses::of_map(
        map,
        &TextureIndex::of_root(root),
        &MaterialsToml::parse(TOML.into(), toml),
        cache,
    )
}

/// `name`'s class, shots and sight.
fn read(classes: &SurfaceClasses, name: &str) -> (SurfaceClass, SurfaceRule, SurfaceRule) {
    let surface = classes.surface(name);
    (surface.class(), surface.shots(), surface.sight())
}

#[test]
fn a_texture_is_cutout_when_one_texel_falls_under_half_alpha() {
    let root = tempfile::tempdir().unwrap();
    paint(root.path(), "test/wall", 255);
    paint(root.path(), "test/half", 128);
    paint(root.path(), "test/hole", 127);
    let map = map_of(&["test/half", "test/hole"]);
    let classes = classes_of(&map, root.path(), "");

    assert_eq!(classes.surface("test/half").class(), SurfaceClass::Opaque);
    let hole = classes.surface("test/hole");
    assert_eq!(hole.class(), SurfaceClass::Cutout);
    assert_eq!(
        (hole.shots(), hole.sight()),
        (SurfaceRule::Pass, SurfaceRule::Pass)
    );
    assert_eq!(
        classes.see_through_brushes(&map.brush_volumes),
        [false, true],
        "one see-through side makes its brush see-through"
    );
}

#[test]
fn every_spelling_of_a_texture_takes_its_class() {
    let root = tempfile::tempdir().unwrap();
    paint(root.path(), "test/hole", 0);
    let map = map_of(&["textures/Test/HOLE", "test/hole"]);
    let classes = classes_of(&map, root.path(), "");

    assert_eq!(
        classes.see_through_brushes(&map.brush_volumes),
        [true, true]
    );
    let names = ["test/hole", "test/wall", "TEXTURES\\test\\hole"].map(str::to_owned);
    let table = classes.section(&names).textures;
    let see_through: Vec<bool> = table.iter().map(|entry| entry.is_see_through()).collect();
    assert_eq!(see_through, [true, false, true], "in texture name order");
}

#[test]
fn a_diffuse_that_is_missing_or_does_not_decode_reads_opaque() {
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(root.path().join("test")).unwrap();
    std::fs::write(root.path().join("test/broken.png"), b"not a png").unwrap();
    let map = map_of(&["test/broken", "test/absent"]);
    let logs = LogCapture::start();
    let classes = classes_of(&map, root.path(), "");

    assert_eq!(
        classes.see_through_brushes(&map.brush_volumes),
        [false, false]
    );
    logs.assert_nothing_above(Level::Info);
}

#[test]
fn a_mover_only_texture_is_classed_with_the_rest() {
    let root = tempfile::tempdir().unwrap();
    paint(root.path(), "test/hole", 0);
    let mut map = map_of(&["test/wall"]);
    map.kinematic_movers = vec![mover(map_of(&["test/hole"]).brush_volumes)];
    let classes = classes_of(&map, root.path(), "");

    assert_eq!(classes.surface("test/hole").class(), SurfaceClass::Cutout);
    assert_eq!(classes.see_through_brushes(&map.brush_volumes), [false]);
}

#[test]
fn light_meets_every_mover_without_its_see_through_brushes() {
    // Each brush wears its texture on top and `test/wall` on its other sides,
    // so a pane takes its opaque sides with it.
    let of = |mover_id, textures: &[&str]| MapKinematicMover {
        mover_id,
        ..mover(map_of(textures).brush_volumes)
    };
    let movers = [
        of(0, &["test/wall", "test/pane", "test/trim"]),
        of(1, &["test/pane"]),
        of(2, &["test/wall"]),
    ];
    let classes = SurfaceClasses::for_test(&[("test/pane", SurfaceClass::Translucent)]);

    let blocking = classes.light_blocking_movers(&movers);
    let ids: Vec<u32> = blocking.iter().map(|mover| mover.mover_id).collect();
    assert_eq!(
        ids,
        [0, 1, 2],
        "a mover that blocks nothing keeps its place"
    );
    let tops: Vec<Vec<&str>> = blocking
        .iter()
        .map(|mover| {
            let tops = mover.brush_volumes.iter().map(|brush| {
                let top = brush.sides.iter().find(|side| side.normal.y > 0.5);
                top.expect("a brush has a top").texture.as_str()
            });
            tops.collect()
        })
        .collect();
    assert_eq!(
        tops,
        [vec!["test/wall", "test/trim"], vec![], vec!["test/wall"]]
    );

    let fence_elsewhere = SurfaceClasses::for_test(&[("test/hole", SurfaceClass::Cutout)]);
    assert!(
        matches!(
            fence_elsewhere.light_blocking_movers(&movers),
            Cow::Borrowed(_)
        ),
        "opaque movers are not copied"
    );
}

/// The authoring example modders are shown, comments and all.
const EXAMPLE: &str = r#"
# Glass. Class must be declared: alpha alone never makes a texture translucent.
["windows/glass_cracked"]
surface = "translucent"     # "opaque" | "translucent"; absent: opaque, or cutout if the alpha has holes

# A perforated plate: cut by its alpha, but too solid to shoot through.
["grates/metal_perforated"]
shots = "stop"              # "pass" | "stop"; default: cutout pass, translucent stop

# Frosted glass enemies cannot see through.
["windows/glass_frosted"]
surface = "translucent"
sight = "stop"              # "pass" | "stop"; default: pass for both see-through classes

# A texture whose alpha holes should be ignored.
["trim/metal_edge"]
surface = "opaque"
"#;

#[test]
fn the_authoring_example_yields_each_commented_class_and_rules_silently() {
    use SurfaceRule::{Pass, Stop};
    let root = tempfile::tempdir().unwrap();
    for (name, alpha) in [
        ("windows/glass_cracked", 140),
        ("windows/glass_frosted", 200),
        ("grates/metal_perforated", 0),
        ("trim/metal_edge", 0),
    ] {
        paint(root.path(), name, alpha);
    }
    let map = map_of(&[
        "windows/glass_cracked",
        "grates/metal_perforated",
        "windows/glass_frosted",
        "trim/metal_edge",
    ]);
    let logs = LogCapture::start();
    let classes = classes_of(&map, root.path(), EXAMPLE);

    for (name, expected) in [
        (
            "windows/glass_cracked",
            (SurfaceClass::Translucent, Stop, Pass),
        ),
        (
            "grates/metal_perforated",
            (SurfaceClass::Cutout, Stop, Pass),
        ),
        (
            "windows/glass_frosted",
            (SurfaceClass::Translucent, Stop, Stop),
        ),
        ("trim/metal_edge", (SurfaceClass::Opaque, Stop, Stop)),
    ] {
        assert_eq!(read(&classes, name), expected, "{name}");
    }
    assert_eq!(
        classes.see_through_brushes(&map.brush_volumes),
        [true, true, true, false]
    );
    logs.assert_nothing_above(Level::Info);
}

#[test]
fn partial_alpha_without_a_hole_or_a_surface_key_warns_once_and_stays_opaque() {
    let root = tempfile::tempdir().unwrap();
    paint(root.path(), "windows/pane", 128);
    paint(root.path(), "windows/smoked", 254);
    paint(root.path(), "windows/kept", 128);
    let map = map_of(&[
        "windows/pane",
        "textures/Windows/PANE",
        "windows/smoked",
        "windows/kept",
    ]);
    let logs = LogCapture::start();
    let classes = classes_of(
        &map,
        root.path(),
        "[\"windows/kept\"]\nsurface = \"opaque\"\n\
         [\"windows/smoked\"]\nemissive = 1\n",
    );

    assert_eq!(classes.see_through_brushes(&map.brush_volumes), [false; 4]);
    for (name, alpha) in [("windows/pane", 128), ("windows/smoked", 254)] {
        logs.assert_logged_once(
            Level::Warn,
            &format!(
                "texture '{name}' is partly clear (lowest alpha {alpha} of 255) but has no hole, \
                 so it compiles opaque. Set surface = \"translucent\" for it in {TOML}"
            ),
        );
    }
    logs.assert_not_logged(Level::Warn, "windows/kept");
    assert_eq!(warnings(&logs), 2, "one per texture, not per spelling");
}

#[test]
fn a_pane_that_passes_shots_is_still_glass() {
    let root = tempfile::tempdir().unwrap();
    paint(root.path(), "windows/pane", 128);
    let map = map_of(&["windows/pane"]);
    let logs = LogCapture::start();
    let classes = classes_of(
        &map,
        root.path(),
        "[\"windows/pane\"]\nsurface = \"translucent\"\nshots = \"pass\"\n",
    );
    assert_eq!(
        read(&classes, "windows/pane"),
        (
            SurfaceClass::Translucent,
            SurfaceRule::Pass,
            SurfaceRule::Pass
        )
    );
    assert_eq!(warnings(&logs), 0);
}

fn warnings(logs: &LogCapture) -> usize {
    logs.records()
        .iter()
        .filter(|record| record.level <= Level::Warn)
        .count()
}

#[test]
fn a_rule_on_an_opaque_texture_warns_once_each_and_changes_nothing() {
    let root = tempfile::tempdir().unwrap();
    paint(root.path(), "trim/solid", 255);
    paint(root.path(), "trim/filled", 0);
    let map = map_of(&["trim/solid", "trim/solid", "trim/filled"]);
    let logs = LogCapture::start();
    let classes = classes_of(
        &map,
        root.path(),
        "[\"trim/solid\"]\nshots = \"pass\"\nsight = \"pass\"\n\
         [\"trim/filled\"]\nsurface = \"opaque\"\nshots = \"pass\"\n",
    );

    let names = ["trim/solid", "trim/filled"].map(str::to_owned);
    assert_eq!(classes.section(&names), SurfaceClassSection::opaque(2));
    for warning in [
        "mod/materials.toml:2: [\"trim/solid\"] shots is ignored: the texture is opaque",
        "mod/materials.toml:3: [\"trim/solid\"] sight is ignored: the texture is opaque",
        "mod/materials.toml:6: [\"trim/filled\"] shots is ignored: the texture is opaque",
    ] {
        logs.assert_logged_once(Level::Warn, warning);
    }
    assert_eq!(warnings(&logs), 3);
}

#[test]
fn a_bad_surface_value_reads_as_the_key_absent() {
    let root = tempfile::tempdir().unwrap();
    paint(root.path(), "grates/holed", 0);
    paint(root.path(), "windows/pane", 200);
    let map = map_of(&["grates/holed", "windows/pane"]);
    let logs = LogCapture::start();
    let classes = classes_of(
        &map,
        root.path(),
        "[\"grates/holed\"]\nsurface = \"solid\"\nshots = \"block\"\n\
         [\"windows/pane\"]\nsurface = \"cutout\"\n",
    );

    assert_eq!(
        read(&classes, "grates/holed"),
        (SurfaceClass::Cutout, SurfaceRule::Pass, SurfaceRule::Pass),
        "its alpha and the class's defaults decide"
    );
    assert_eq!(
        classes.surface("windows/pane").class(),
        SurfaceClass::Opaque
    );
    logs.assert_logged_once(
        Level::Warn,
        "mod/materials.toml:5: [\"windows/pane\"] surface must be",
    );
    logs.assert_logged_once(Level::Warn, "texture 'windows/pane' is partly clear");
    assert_eq!(warnings(&logs), 4, "three bad values and the partial alpha");
}

#[test]
fn a_missing_diffuse_stays_opaque_and_silent_whatever_materials_toml_says() {
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(root.path().join("windows")).unwrap();
    let map = map_of(&["windows/absent"]);
    let logs = LogCapture::start();
    let classes = classes_of(
        &map,
        root.path(),
        "[\"windows/absent\"]\nsurface = \"translucent\"\nshots = \"pass\"\n",
    );
    assert_eq!(classes.surface("windows/absent"), TextureSurface::Opaque);
    logs.assert_nothing_above(Level::Info);
}

#[test]
fn a_texture_no_brush_wears_is_opaque_and_unread() {
    let root = tempfile::tempdir().unwrap();
    paint(root.path(), "fluid/surface", 0);
    paint(root.path(), "fluid/film", 200);
    let map = map_of(&["test/wall"]);
    let logs = LogCapture::start();
    let classes = classes_of(
        &map,
        root.path(),
        "[\"fluid/surface\"]\nsurface = \"translucent\"\n",
    );
    let names = ["fluid/surface", "fluid/film"].map(str::to_owned);
    assert_eq!(classes.section(&names), SurfaceClassSection::opaque(2));
    logs.assert_nothing_above(Level::Info);
}

#[test]
fn summary_lines_name_class_source_rules_and_wearers_in_name_order() {
    let root = tempfile::tempdir().unwrap();
    paint(root.path(), "windows/pane", 140);
    paint(root.path(), "fences/chain", 0);
    let mut map = map_of(&["windows/pane", "fences/chain", "textures/Fences/Chain"]);
    // Two spellings on one brush count it once.
    map.brush_volumes[1].sides[0].texture = "textures/fences/chain".to_owned();
    map.kinematic_movers = vec![
        mover(map_of(&["fences/chain", "test/wall"]).brush_volumes),
        mover(map_of(&["windows/pane"]).brush_volumes),
    ];
    let classes = classes_of(
        &map,
        root.path(),
        "[\"windows/pane\"]\nsurface = \"translucent\"\nsight = \"stop\"\n",
    );
    assert_eq!(
        classes.lines(),
        [
            "See-through textures: 2 texture(s)",
            "  fences/chain: cutout, from alpha holes; shots pass, sight pass; \
             2 static brush(es), 1 mover brush(es)",
            "  windows/pane: translucent, from materials.toml; shots stop, sight stop; \
             1 static brush(es), 1 mover brush(es)",
        ]
    );
    let opaque = classes_of(&map_of(&["test/wall"]), root.path(), "");
    assert_eq!(opaque.lines(), ["See-through textures: none"]);
}

/// Hits and misses the class pass made in `cache` since the last call.
fn cache_use(cache: &StageCache) -> (usize, usize) {
    let access = cache.test_access(DIFFUSE_ALPHA_STAGE_ID);
    cache.clear_test_accesses();
    (access.read_hits, access.read_attempts - access.read_hits)
}

#[test]
fn a_warm_pass_decodes_nothing_and_each_edit_misses_only_what_it_changed() {
    let root = tempfile::tempdir().unwrap();
    paint(root.path(), "windows/pane", 200);
    paint(root.path(), "fences/chain", 0);
    let map = map_of(&["windows/pane", "fences/chain"]);
    let cache = StageCache::new(root.path().join("cache")).unwrap();
    // Warm must equal cold: every step is checked against an uncached pass.
    let step = |toml: &str, expected: (usize, usize), what: &str| {
        let logs = LogCapture::start();
        let warm = classes_through(Some(&cache), &map, root.path(), toml);
        let warm_warnings = warnings(&logs);
        assert_eq!(cache_use(&cache), expected, "{what}: (hits, misses)");
        logs.clear();
        let cold = classes_of(&map, root.path(), toml);
        assert_eq!(warm.lines(), cold.lines(), "{what}");
        assert_eq!(warm_warnings, warnings(&logs), "{what}: warnings repeat");
        warm
    };

    step("", (0, 2), "a cold cache");
    step("", (2, 0), "nothing changed");
    let glass = "[\"windows/pane\"]\nsurface = \"translucent\"\n";
    let classes = step(glass, (2, 0), "the class in materials.toml");
    assert!(classes.surface("windows/pane").is_see_through());
    let armoured = "[\"fences/chain\"]\nshots = \"stop\"\n";
    let classes = step(armoured, (2, 0), "a rule in materials.toml");
    assert_eq!(classes.surface("fences/chain").shots(), SurfaceRule::Stop);

    // Not the fence's alpha: the same bytes under two names share an entry.
    paint(root.path(), "windows/pane", 1);
    let classes = step("", (1, 1), "one repainted diffuse");
    assert_eq!(
        classes.surface("windows/pane").class(),
        SurfaceClass::Cutout
    );
    paint(root.path(), "windows/pane", 200);
    let classes = step("", (2, 0), "the first diffuse restored");
    assert!(!classes.surface("windows/pane").is_see_through());
}

#[test]
fn a_diffuse_that_does_not_decode_is_never_remembered() {
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(root.path().join("test")).unwrap();
    std::fs::write(root.path().join("test/broken.png"), b"not a png").unwrap();
    let map = map_of(&["test/broken"]);
    let cache = StageCache::new(root.path().join("cache")).unwrap();
    for _ in 0..2 {
        let classes = classes_through(Some(&cache), &map, root.path(), "");
        assert!(!classes.surface("test/broken").is_see_through());
        assert_eq!(cache_use(&cache), (0, 1));
    }
    assert!(
        cache
            .test_written_entries(DIFFUSE_ALPHA_STAGE_ID)
            .is_empty()
    );
}

#[test]
fn a_sky_key_wins_over_the_textures_alpha_and_over_its_other_keys() {
    let root = tempfile::tempdir().unwrap();
    paint(root.path(), "test/wall", 255);
    paint(root.path(), "sky/roof", 0);
    paint(root.path(), "sky/glass", 0);
    let map = map_of(&["sky/roof", "textures/Sky/ROOF", "sky/glass"]);
    let logs = LogCapture::start();
    let classes = classes_of(
        &map,
        root.path(),
        "[\"sky/roof\"]\nsky = \"rooftop\"\n\
         [\"sky/glass\"]\nsurface = \"translucent\"\nshots = \"pass\"\nsight = \"pass\"\n\
         sky = \"rooftop\"\n",
    );

    for name in ["sky/roof", "textures/Sky/ROOF", "sky/glass"] {
        assert_eq!(classes.surface(name), TextureSurface::Opaque, "{name}");
    }
    assert_eq!(classes.see_through_brushes(&map.brush_volumes), [false; 3]);
    let named: Vec<_> = classes.skies().keys().map(String::as_str).collect();
    assert_eq!(named, ["sky/glass", "sky/roof"]);
    logs.assert_logged_once(
        Level::Warn,
        "mod/materials.toml:7: [\"sky/glass\"] sky wins over surface, shots, sight, which it \
         ignores",
    );
    assert_eq!(warnings(&logs), 1);
}

#[test]
fn a_brush_of_sky_and_glass_seals_nothing_and_warns_once_naming_both() {
    let root = tempfile::tempdir().unwrap();
    paint(root.path(), "test/wall", 0);
    paint(root.path(), "sky/roof", 0);
    paint(root.path(), "test/brick", 255);
    // Each brush's other five sides wear the holed `test/wall`.
    let mixed = map_of(&["sky/roof", "test/brick"]);
    let toml = "[\"sky/roof\"]\nsky = \"rooftop\"\n";
    let classes = classes_of(&mixed, root.path(), toml);
    assert_eq!(classes.see_through_brushes(&mixed.brush_volumes), [true; 2]);
    let logs = LogCapture::start();
    classes.warn_see_through_skies(&mixed.brush_volumes, &mixed.brush_source_labels);
    logs.assert_logged_once(
        Level::Warn,
        "wears the sky texture 'sky/roof' and the see-through texture 'test/wall'",
    );
    assert_eq!(warnings(&logs), 1, "none for the brush with no sky side");
}

#[test]
fn a_mover_wearing_a_sky_texture_warns_that_it_draws_its_png() {
    let root = tempfile::tempdir().unwrap();
    paint(root.path(), "test/wall", 255);
    paint(root.path(), "sky/roof", 0);
    let mut map = map_of(&["test/wall"]);
    map.kinematic_movers = vec![mover(map_of(&["sky/roof"]).brush_volumes)];
    let toml = "[\"sky/roof\"]\nsky = \"rooftop\"\n";
    let classes = classes_of(&map, root.path(), toml);
    let logs = LogCapture::start();
    classes.warn_sky_movers(&map.kinematic_movers);
    logs.assert_logged_once(
        Level::Warn,
        "kinematic_mover 'gate' wears sky texture(s) 'sky/roof', but a mover cannot show a sky",
    );
    assert_eq!(warnings(&logs), 1);
}
