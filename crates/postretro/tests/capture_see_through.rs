// GPU capture proofs of see-through surfaces on dev maps: the
// `see-through-fence` fence seen from its green room into its blue one, the
// free-standing cutouts and glass tank of `see-through-cutouts` against its
// blue north wall, a gate in the fence's place, shut and part open, and a level
// with no glass against its earlier frame.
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

/// A gate in the fence's place rises 96 units over its travel, the brush's own
/// height. After a sixth of it, half the lattice's period, a bar stands where the
/// first point showed a hole, and a hole where the second showed a bar.
const GATE: Look = Look {
    name: "see-through-gate",
    ..FENCE
};
const GATE_RISEN: Look = Look {
    name: "see-through-gate-risen",
    ..FENCE
};
const PART_OPEN: f32 = 1.0 / 6.0;
const HOLE_THEN_BAR: [f32; 2] = [118.0, 42.0];
const BAR_THEN_HOLE: [f32; 2] = [118.0, 58.0];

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

/// The glass tank's near wall, and two points of it: over its water, and
/// under the water's level, 48 units up.
const TANK: Look = Look {
    name: "see-through-cutouts-tank",
    eye: [80.0, 300.0, 40.0],
    face_y: 400.0,
};
const DRY_TANK: Look = Look {
    name: "see-through-cutouts-dry-tank",
    ..TANK
};
const OPAQUE_TANK: Look = Look {
    name: "see-through-cutouts-opaque-tank",
    ..TANK
};
const OVER_WATER: [f32; 2] = [80.0, 58.0];
const IN_WATER: [f32; 2] = [80.0, 24.0];
/// Names the folder of frames recorded before see-through surfaces drew.
const BASELINE_DIR_ENV: &str = "POSTRETRO_SEE_THROUGH_BASELINE_DIR";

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
        self.capture_moved(workspace, map, None)
    }

    /// [`Self::capture`] with the map's [`GATE_NAME`] held at `travel`, 0 its dock.
    fn capture_moved(&self, workspace: &Path, map: &Path, travel: Option<f32>) -> RgbaImage {
        let scratch = Path::new(env!("CARGO_TARGET_TMPDIR"));
        fs::create_dir_all(scratch).expect("test tmpdir");
        let scene_path = scratch.join(format!("{}.scene.json", self.name));
        let output_path = scratch.join(format!("{}.png", self.name));
        let _ = fs::remove_file(&output_path);
        let mut scene = serde_json::json!({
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
        if let Some(t) = travel {
            scene["force_movers"] = serde_json::json!([{ "name": GATE_NAME, "t": t }]);
        }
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

/// `source` compiled as a dev map of its own, named after `prefix`.
fn compile_twin(workspace: &Path, prefix: &str, source: &str) -> tempfile::TempPath {
    let file = tempfile::Builder::new()
        .prefix(prefix)
        .suffix(".map")
        .tempfile_in(workspace.join("content/dev/maps"))
        .expect("reserve the twin's source");
    fs::write(file.path(), source).expect("the twin writes");
    let name = file.path().file_stem().expect("a map name");
    compile_dev_map(workspace, name.to_str().expect("a UTF-8 name"))
}

const GATE_NAME: &str = "gate";

/// `see-through-fence` with its fence made a gate in `texture` that rises out of
/// the doorway.
fn gated_fence(workspace: &Path, texture: &str) -> String {
    let map = fs::read_to_string(workspace.join("content/dev/maps/see-through-fence.map"))
        .expect("the map reads");
    let start = map.find("// fence: ").expect("the fence is marked");
    let end = start + map[start..].find("\n}\n").expect("the brush closes") + 3;
    let leaf = map[start..end].replace(") test/metal_fence_cutout ", &format!(") {texture} "));
    assert_eq!(leaf.matches(texture).count(), 6, "every side");
    format!(
        "{}{}{{
\"classname\" \"kinematic_mover\"
\"name\" \"{GATE_NAME}\"
\"path\" \"gate_shut\"
\"speed\" \"1\"
\"move_mode\" \"once\"
\"start_on_spawn\" \"0\"
{leaf}}}
{{
\"classname\" \"kinematic_waypoint\"
\"name\" \"gate_shut\"
\"next\" \"gate_open\"
\"origin\" \"128 264 48\"
}}
{{
\"classname\" \"kinematic_waypoint\"
\"name\" \"gate_open\"
\"origin\" \"128 264 144\"
}}
",
        &map[..start],
        &map[end..]
    )
}

/// The largest channel difference of two pixels.
fn apart(a: [u8; 3], b: [u8; 3]) -> u8 {
    (0..3).map(|i| a[i].abs_diff(b[i])).max().unwrap()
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

// Glass buries no fluid face: the water's side flush against the tank's wall
// keeps its place in the level, and shows through the wall. Two controls. The
// tank with no water shows what the water alone changes: the map's light
// reaches a fluid only by its bounce, so the water darkens the glass and shows
// little of its red. The tank in an opaque texture buries the side, and hides
// the water.
#[test]
#[ignore = "requires a GPU adapter and a local prl-build bake; run with `cargo test -p postretro-engine --features capture --test capture_see_through -- --ignored`"]
fn water_against_a_glass_tank_wall_shows_through_it() {
    let workspace = workspace_root();
    let map = compile_dev_map(&workspace, "see-through-cutouts");
    let look = |look: &Look, map: &Path| {
        let frame = look.capture(&workspace, map);
        let [over, water] = [OVER_WATER, IN_WATER].map(|point| look.pixel(&frame, point));
        eprintln!("{}: over the water {over:?}, in it {water:?}", look.name);
        [over, water]
    };
    let twin = |prefix: &str, source: &str| compile_twin(&workspace, prefix, source);
    let source = fs::read_to_string(workspace.join("content/dev/maps/see-through-cutouts.map"))
        .expect("the map reads");

    let (before, rest) = source.split_once("// entity 3\n").expect("the water");
    let (water, after) = rest.split_once("// entity 4\n").expect("what follows it");
    assert!(water.contains("\"fluid_volume\""), "{water}");
    let dry = twin("dry-tank-", &format!("{before}{after}"));
    let [wet_over, wet_in] = look(&TANK, &map);
    let [dry_over, dry_in] = look(&DRY_TANK, &dry);
    assert!(
        apart(wet_over, dry_over) <= 2,
        "glass alone over the water: {wet_over:?}, {dry_over:?} with none"
    );
    assert!(
        apart(wet_in, dry_in) >= 12,
        "the water shows through the glass: {wet_in:?}, {dry_in:?} with none"
    );

    assert_eq!(source.matches("test/glass_tank ").count(), 24, "four walls");
    let opaque = source.replace("test/glass_tank ", "DebugTextures/debug_floor_grey ");
    let [over, water] = look(&OPAQUE_TANK, &twin("opaque-tank-", &opaque));
    let redness = |[r, _, b]: [u8; 3]| i32::from(r) - i32::from(b);
    assert!(
        (redness(water) - redness(over)).abs() < 10,
        "the opaque wall shows itself alone: {water:?}, {over:?}"
    );
}

// Shut, a see-through gate seals no doorway, so the far room's cells stay in view
// and its wall draws through the gate's holes, or through its glass. Whether the
// far wall shows is asked of glass by changing that wall's colour. The same gate
// in an opaque texture hides the room and the change. Part open, a gate's bars
// and holes stand where it has risen to.
#[test]
#[ignore = "requires a GPU adapter and a local prl-build bake; run with `cargo test -p postretro-engine --features capture --test capture_see_through -- --ignored`"]
fn the_room_behind_a_shut_see_through_gate_draws_and_an_opaque_gate_hides_it() {
    let workspace = workspace_root();
    let compile = |prefix: &str, source: &str| compile_twin(&workspace, prefix, source);
    let gate = compile(
        "cutout-gate-",
        &gated_fence(&workspace, "test/metal_fence_cutout"),
    );
    let frame = GATE.capture_moved(&workspace, &gate, Some(0.0));
    for point in HOLES {
        assert_blue_wall(GATE.pixel(&frame, point), &format!("the hole at {point:?}"));
    }
    for point in BARS {
        assert_orange_bar(GATE.pixel(&frame, point), &format!("the bar at {point:?}"));
    }
    let frame = GATE_RISEN.capture_moved(&workspace, &gate, Some(PART_OPEN));
    assert_orange_bar(GATE.pixel(&frame, HOLE_THEN_BAR), "the bar risen here");
    assert_blue_wall(GATE.pixel(&frame, BAR_THEN_HOLE), "the hole risen here");

    let wall_shows = |name: &'static str, texture: &str| {
        let blue = gated_fence(&workspace, texture);
        let green = blue.replace("debug_wall_blue", "debug_wall_green");
        assert_ne!(blue, green, "the far room is blue");
        let [blue, green] = [blue, green].map(|source| {
            let map = compile("gate-", &source);
            let look = Look { name, ..FENCE };
            let frame = look.capture_moved(&workspace, &map, Some(0.0));
            HOLES.map(|point| look.pixel(&frame, point))
        });
        eprintln!("{name}: {blue:?} before a blue wall, {green:?} before a green one");
        [0, 1, 2, 3].map(|point| apart(blue[point], green[point]))
    };
    let through_glass = wall_shows("see-through-glass-gate", "test/glass_tank");
    assert!(
        through_glass.iter().all(|&by| by >= 20),
        "the glass gate shows the wall behind: {through_glass:?}"
    );
    // The far wall's light still bounces past where the gate docks.
    let through_metal = wall_shows("see-through-opaque-gate", "test/metal_polished");
    assert!(
        through_metal.iter().all(|&by| by <= 6),
        "the opaque gate hides the wall behind: {through_metal:?}"
    );
}

// Fluid alone draws as it did before glass could draw beside it. `vault-test`
// has one fluid volume, its top alone in view, and no translucent texture.
#[test]
#[ignore = "requires a GPU adapter, a local prl-build bake and POSTRETRO_SEE_THROUGH_BASELINE_DIR; run with `cargo test -p postretro-engine --features capture --test capture_see_through -- --ignored`"]
fn one_fluid_volume_and_no_glass_captures_byte_equal_to_its_earlier_frame() {
    let baselines = std::env::var(BASELINE_DIR_ENV).unwrap_or_else(|_| {
        panic!("set {BASELINE_DIR_ENV} to the absolute folder holding vault-test-water.png")
    });
    let baselines = Path::new(&baselines);
    let baseline = load_capture_rgba(&baselines.join("vault-test-water.png"));
    let scene = fs::read(baselines.join("vault-test-water.scene.json")).expect("its scene reads");
    let mut scene: serde_json::Value = serde_json::from_slice(&scene).expect("its scene parses");

    let workspace = workspace_root();
    let map = compile_dev_map(&workspace, "vault-test");
    let scratch = Path::new(env!("CARGO_TARGET_TMPDIR"));
    fs::create_dir_all(scratch).expect("test tmpdir");
    let output_path = scratch.join("vault-test-water.png");
    let _ = fs::remove_file(&output_path);
    scene["map"] = map.display().to_string().into();
    scene["output"] = output_path.display().to_string().into();
    let scene_path = scratch.join("vault-test-water.scene.json");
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
    assert_eq!(frame.dimensions(), baseline.dimensions());
    let changed = frame
        .pixels()
        .zip(baseline.pixels())
        .filter(|(now, before)| now != before)
        .count();
    assert_eq!(changed, 0, "pixels changed; see {}", output_path.display());
}
