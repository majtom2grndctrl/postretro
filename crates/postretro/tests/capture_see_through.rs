// GPU capture proof of the cutout depth sweep: the `see-through-fence` dev map
// seen from its green room, through the fence, into its blue one.
// See: context/lib/rendering_pipeline.md §7.2, §7.8
//
// Positions are map units (TrenchBroom, Z up). The camera looks straight along
// +y at the fence's near face, so a point on that face projects by similar
// triangles. The capture stays in the test target's tmpdir to look at.

use std::fs;
use std::path::Path;

use image::RgbaImage;

mod capture_support;

use capture_support::{capture_command, compile_dev_map, load_capture_rgba, workspace_root};

/// TrenchBroom unit in metres.
const UNIT: f32 = 0.0254;
const EYE: [f32; 3] = [128.0, 160.0, 48.0];
/// The fence's near face, across +y.
const FENCE_Y: f32 = 260.0;
const FOV_DEG: f32 = 60.0;
const WIDTH: u32 = 640;
const HEIGHT: u32 = 360;

/// Points on the near face, by the texture's lattice at 4 units a texel: a
/// bar on every texel under 3 of its 8, counted east from x 96 and down from
/// z 96. The upper holes also show the far ceiling, so their points sit low,
/// on the wall.
const HOLES: [[f32; 2]; 4] = [[118.0, 69.0], [142.0, 69.0], [118.0, 42.0], [142.0, 42.0]];
const BARS: [[f32; 2]; 4] = [[102.0, 74.0], [134.0, 74.0], [134.0, 42.0], [118.0, 58.0]];

/// The pixel that shows the near face's point at `[x, z]`.
fn pixel(frame: &RgbaImage, [x, z]: [f32; 2]) -> [u8; 3] {
    let focal = WIDTH as f32 * 0.5 / (FOV_DEG.to_radians() * 0.5).tan();
    let scale = focal / (FENCE_Y - EYE[1]);
    let column = WIDTH as f32 * 0.5 + (x - EYE[0]) * scale;
    let row = HEIGHT as f32 * 0.5 - (z - EYE[2]) * scale;
    let [r, g, b, _] = frame.get_pixel(column as u32, row as u32).0;
    [r, g, b]
}

#[test]
#[ignore = "requires a GPU adapter and a local prl-build bake; run with `cargo test -p postretro-engine --features capture --test capture_see_through -- --ignored`"]
fn a_cutout_fence_shows_its_bars_and_the_room_behind_its_holes() {
    let workspace = workspace_root();
    let map = compile_dev_map(&workspace, "see-through-fence");
    let scratch = Path::new(env!("CARGO_TARGET_TMPDIR"));
    fs::create_dir_all(scratch).expect("test tmpdir");
    let scene_path = scratch.join("see-through-fence.scene.json");
    let output_path = scratch.join("see-through-fence.png");
    let _ = fs::remove_file(&output_path);
    let scene = serde_json::json!({
        "map": map.display().to_string(),
        "camera": {
            "position": [-EYE[1] * UNIT, EYE[2] * UNIT, -EYE[0] * UNIT],
            "yaw_deg": 90.0,
            "pitch_deg": 0.0,
            "fov_deg": FOV_DEG
        },
        "resolution": [WIDTH, HEIGHT],
        "output": output_path.display().to_string(),
        "force_full_resident_sh_compose": true
    });
    fs::write(&scene_path, serde_json::to_vec_pretty(&scene).unwrap()).unwrap();
    let run = capture_command(&workspace, &scene_path)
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

    for point in HOLES {
        let [r, g, b] = pixel(&frame, point);
        // The far wall alone is bluest: the near one is greenest, the bars
        // reddest, and the floors and ceilings grey.
        assert!(
            b > g && b > r.saturating_add(20),
            "the hole at {point:?} shows the far room's blue wall: {:?}",
            [r, g, b]
        );
    }
    for point in BARS {
        let [r, g, b] = pixel(&frame, point);
        assert!(
            r > g.saturating_add(20) && g > b,
            "the bar at {point:?} shows the fence's orange: {:?}",
            [r, g, b]
        );
    }
}
