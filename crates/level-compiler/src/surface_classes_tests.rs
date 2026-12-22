// The class rule on written textures and on the brushes that wear them.
// See: context/lib/testing_guide.md

use std::path::Path;

use postretro_level_format::surface_class::SurfaceRule;

use super::*;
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
        path: "closed".to_string(),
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

#[test]
fn a_texture_is_cutout_when_one_texel_falls_under_half_alpha() {
    let root = tempfile::tempdir().unwrap();
    paint(root.path(), "test/wall", 255);
    paint(root.path(), "test/half", 128);
    paint(root.path(), "test/hole", 127);
    let map = map_of(&["test/half", "test/hole"]);
    let classes = SurfaceClasses::of_map(&map, &TextureIndex::of_root(root.path()));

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
    let classes = SurfaceClasses::of_map(&map, &TextureIndex::of_root(root.path()));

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
    let logs = postretro_test_log_capture::LogCapture::start();
    let classes = SurfaceClasses::of_map(&map, &TextureIndex::of_root(root.path()));

    assert_eq!(
        classes.see_through_brushes(&map.brush_volumes),
        [false, false]
    );
    logs.assert_nothing_above(log::Level::Info);
}

#[test]
fn a_mover_only_texture_is_classed_with_the_rest() {
    let root = tempfile::tempdir().unwrap();
    paint(root.path(), "test/hole", 0);
    let mut map = map_of(&["test/wall"]);
    map.kinematic_movers = vec![mover(map_of(&["test/hole"]).brush_volumes)];
    let classes = SurfaceClasses::of_map(&map, &TextureIndex::of_root(root.path()));

    assert_eq!(classes.surface("test/hole").class(), SurfaceClass::Cutout);
    assert_eq!(classes.see_through_brushes(&map.brush_volumes), [false]);
}
