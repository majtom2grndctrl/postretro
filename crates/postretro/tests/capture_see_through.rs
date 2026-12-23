// GPU capture proof of the cutout depth sweep: the `see-through-fence` dev map
// seen from its green room, through the fence, into its blue one, and the
// free-standing cutouts of `see-through-cutouts` against its blue north wall.
// See: context/lib/rendering_pipeline.md §7.2, §7.8
//
// Positions are map units (TrenchBroom, Z up). Each camera looks straight
// along +y at its cutout's near face, so a point on that face projects by
// similar triangles. The captures stay in the test target's tmpdir to look at.

use std::fs;
use std::path::Path;

use image::RgbaImage;

mod capture_support;

use capture_support::{capture_command, compile_dev_map, load_capture_rgba, workspace_root};

/// TrenchBroom unit in metres.
const UNIT: f32 = 0.0254;
const FOV_DEG: f32 = 60.0;
const WIDTH: u32 = 640;
const HEIGHT: u32 = 360;

/// The fence of `see-through-fence`: its near face across +y at 260. Points on
/// that face, by the texture's lattice at 4 units a texel: a bar on every
/// texel under 3 of its 8, counted east from x 96 and down from z 96. The
/// upper holes also show the far ceiling, so their points sit low, on the wall.
const FENCE: Look = Look {
    name: "see-through-fence",
    eye: [128.0, 160.0, 48.0],
    face_y: 260.0,
};
const HOLES: [[f32; 2]; 4] = [[118.0, 69.0], [142.0, 69.0], [118.0, 42.0], [142.0, 42.0]];
const BARS: [[f32; 2]; 4] = [[102.0, 74.0], [134.0, 74.0], [134.0, 42.0], [118.0, 58.0]];

/// The cutouts of `see-through-cutouts`, each eye level with a hole's middle.
const SHADED_FENCE: Look = Look {
    name: "see-through-cutouts-fence",
    eye: [182.0, 20.0, 42.0],
    face_y: 200.0,
};
const SWITCH: Look = Look {
    name: "see-through-cutouts-switch",
    eye: [310.0, 20.0, 74.0],
    face_y: 120.0,
};
const PANEL: Look = Look {
    name: "see-through-cutouts-panel",
    eye: [54.0, 20.0, 74.0],
    face_y: 120.0,
};
const NORTH_WALL_Y: f32 = 512.0;

/// A camera looking along +y at a cutout whose near face lies at `face_y`.
struct Look {
    name: &'static str,
    eye: [f32; 3],
    face_y: f32,
}

impl Look {
    /// The pixel that shows the point at `[x, z]` of the plane at `y`.
    fn pixel_at(&self, frame: &RgbaImage, y: f32, [x, z]: [f32; 2]) -> [u8; 3] {
        let focal = WIDTH as f32 * 0.5 / (FOV_DEG.to_radians() * 0.5).tan();
        let scale = focal / (y - self.eye[1]);
        let column = WIDTH as f32 * 0.5 + (x - self.eye[0]) * scale;
        let row = HEIGHT as f32 * 0.5 - (z - self.eye[2]) * scale;
        let [r, g, b, _] = frame.get_pixel(column as u32, row as u32).0;
        [r, g, b]
    }

    /// The pixel that shows the near face's point at `[x, z]`.
    fn pixel(&self, frame: &RgbaImage, point: [f32; 2]) -> [u8; 3] {
        self.pixel_at(frame, self.face_y, point)
    }

    /// One capture of the compiled `map` from here.
    fn capture(&self, workspace: &Path, map: &Path) -> RgbaImage {
        let scratch = Path::new(env!("CARGO_TARGET_TMPDIR"));
        fs::create_dir_all(scratch).expect("test tmpdir");
        let scene_path = scratch.join(format!("{}.scene.json", self.name));
        let output_path = scratch.join(format!("{}.png", self.name));
        let _ = fs::remove_file(&output_path);
        let scene = serde_json::json!({
            "map": map.display().to_string(),
            "camera": {
                "position": [-self.eye[1] * UNIT, self.eye[2] * UNIT, -self.eye[0] * UNIT],
                "yaw_deg": 90.0,
                "pitch_deg": 0.0,
                "fov_deg": FOV_DEG
            },
            "resolution": [WIDTH, HEIGHT],
            "output": output_path.display().to_string(),
            "force_full_resident_sh_compose": true
        });
        fs::write(&scene_path, serde_json::to_vec_pretty(&scene).unwrap()).unwrap();
        let run = capture_command(workspace, &scene_path)
            .env("RUST_LOG", "warn")
            .output()
            .expect("launch postretro capture");
        assert!(
            run.status.success(),
            "capture failed\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&run.stdout),
            String::from_utf8_lossy(&run.stderr),
        );
        let frame = load_capture_rgba(&output_path);
        eprintln!("captured {}", output_path.display());
        assert!(
            frame.pixels().all(|pixel| pixel.0[3] == 255),
            "{}: the frame is opaque",
            self.name
        );
        frame
    }
}

/// The far wall alone is bluest: near walls are greenest or grey, the bars
/// reddest or greenest, and the floors and ceilings grey.
fn assert_blue_wall([r, g, b]: [u8; 3], what: &str) {
    assert!(
        b > g && b > r.saturating_add(20),
        "{what} shows the blue wall: {:?}",
        [r, g, b]
    );
}

fn assert_orange_bar([r, g, b]: [u8; 3], what: &str) {
    assert!(
        r > g.saturating_add(20) && g > b,
        "{what} shows the lattice's orange: {:?}",
        [r, g, b]
    );
}

#[test]
#[ignore = "requires a GPU adapter and a local prl-build bake; run with `cargo test -p postretro-engine --features capture --test capture_see_through -- --ignored`"]
fn a_cutout_fence_shows_its_bars_and_the_room_behind_its_holes() {
    let workspace = workspace_root();
    let map = compile_dev_map(&workspace, "see-through-fence");
    let frame = FENCE.capture(&workspace, &map);
    for point in HOLES {
        assert_blue_wall(
            FENCE.pixel(&frame, point),
            &format!("the hole at {point:?}"),
        );
    }
    for point in BARS {
        assert_orange_bar(FENCE.pixel(&frame, point), &format!("the bar at {point:?}"));
    }
}

// A switch and an area light's panel keep their holes: neither joins the
// solid world. The panel's bars glow through its `_e` map alone.
//
// The soft shadow reads the depth the sweep left. The block behind the fence
// stands between the light and the wall its holes show, and not between the
// light and the fence, so the bar is lit and the wall in the hole is dark. The
// same wall clear of the block, seen past the fence in the same frame, is the
// control.
#[test]
#[ignore = "requires a GPU adapter and a local prl-build bake; run with `cargo test -p postretro-engine --features capture --test capture_see_through -- --ignored`"]
fn free_standing_cutouts_show_the_wall_behind_their_holes_as_the_light_leaves_it() {
    let workspace = workspace_root();
    let map = compile_dev_map(&workspace, "see-through-cutouts");

    let frame = SWITCH.capture(&workspace, &map);
    // East of the hole's middle, whose wall the block's shadow edge crosses.
    assert_blue_wall(SWITCH.pixel(&frame, [316.0, 74.0]), "the switch's hole");
    assert_orange_bar(SWITCH.pixel(&frame, [326.0, 74.0]), "the switch's bar");

    let frame = PANEL.capture(&workspace, &map);
    assert_blue_wall(PANEL.pixel(&frame, [54.0, 74.0]), "the panel's hole");
    let [r, g, b] = PANEL.pixel(&frame, [70.0, 74.0]);
    assert!(
        g > 200 && g > b.saturating_add(20) && b > r,
        "the panel's bar glows green: {:?}",
        [r, g, b]
    );

    let frame = SHADED_FENCE.capture(&workspace, &map);
    let hole = SHADED_FENCE.pixel(&frame, [182.0, 42.0]);
    let bar = SHADED_FENCE.pixel(&frame, [198.0, 42.0]);
    let clear = SHADED_FENCE.pixel_at(&frame, NORTH_WALL_Y, [368.0, 42.0]);
    eprintln!("hole {hole:?}, bar {bar:?}, the wall clear of the block {clear:?}");
    assert_blue_wall(clear, "the pixel past the fence");
    assert!(
        hole[2] > hole[0] && hole[2] < clear[2] / 2,
        "the wall in the hole is dark: {hole:?}, {clear:?} clear of the block"
    );
    assert_orange_bar(bar, "the fence's bar");
    assert!(bar[0] > 100, "the bar is lit: {bar:?}");
}
