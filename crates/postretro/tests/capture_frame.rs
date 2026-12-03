// GPU-backed integration coverage for the shipped static frame-capture path.
// See: context/lib/rendering_pipeline.md §7.8

use std::fs;

use image::{GenericImageView as _, RgbaImage};

mod capture_ghost_controls;
mod capture_receiver_controls;
mod capture_support;

use capture_support::{
    capture_command, compile_dev_map, compile_dev_map_whole_load_sh, load_capture_rgba,
    workspace_root,
};

const CAPTURE_WIDTH: u32 = 64;
const CAPTURE_HEIGHT: u32 = 48;
const RECEIVER_CAPTURE_WIDTH: u32 = 640;
const RECEIVER_CAPTURE_HEIGHT: u32 = 480;
const RECEIVER_EYE: [f32; 3] = [6.1, 2.2, -2.5];
const RECEIVER_YAW_DEG: f32 = 77.0;
const RECEIVER_PITCH_DEG: f32 = -12.0;
const RECEIVER_FOV_DEG: f32 = 90.0;

// Regression: HDR scene color must be tonemapped to RGBA8 before E20 readback.
#[test]
#[ignore = "requires a GPU adapter; run with `cargo test -p postretro-engine --features capture --test capture_frame -- --ignored`"]
fn hdr_capture_writes_png_at_requested_dimensions() {
    let workspace = workspace_root();
    // Compile fresh: the level-compiler golden PRL of this map is pinned to
    // historical bytes and goes stale whenever a runtime section version moves.
    let map_guard = compile_dev_map(&workspace, "test_animated_weight_maps_mixed");
    let map = map_guard.to_path_buf();

    let temp = tempfile::tempdir().expect("create isolated capture directory");
    let scene_path = temp.path().join("scene.json");
    let output_path = temp.path().join("capture.png");
    let scene = serde_json::json!({
        "map": map.display().to_string(),
        "camera": {
            "position": [4.0, 0.75, 4.0],
            "yaw_deg": 0.0,
            "pitch_deg": 0.0,
            "fov_deg": 100.0
        },
        "resolution": [CAPTURE_WIDTH, CAPTURE_HEIGHT],
        "output": output_path.display().to_string()
    });
    fs::write(
        &scene_path,
        serde_json::to_vec_pretty(&scene).expect("serialize capture scene"),
    )
    .expect("write capture scene");

    let result = capture_command(&workspace, &scene_path)
        .output()
        .expect("launch postretro capture");
    assert!(
        result.status.success(),
        "capture failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr),
    );

    let image = image::ImageReader::open(&output_path)
        .expect("open capture PNG")
        .with_guessed_format()
        .expect("detect capture image format")
        .decode()
        .expect("decode capture PNG");
    assert_eq!(
        image.dimensions(),
        (CAPTURE_WIDTH, CAPTURE_HEIGHT),
        "capture output dimensions must match the scene request",
    );
}

// Regression: sampled-row compose must stay pixel-exact with the full-resident
// oracle while measurement capture advances an authored animation curve.
#[test]
#[ignore = "requires a GPU adapter and the checked-in sampled-row measurement fixtures; run with `cargo test -p postretro-engine --features capture --test capture_frame -- --ignored`"]
fn sampled_row_gate_capture_matches_full_resident_at_stepped_times() {
    let workspace = workspace_root();
    let fixture_root = workspace.join("measurements/sh-probe-streaming/sampled-row-gating");
    let temp = tempfile::tempdir().expect("create isolated sampled-row capture directory");
    let mut pngs = std::collections::BTreeMap::new();

    for (name, fixture) in [
        ("gated-t050", "animroom-gated-t050.scene.json"),
        ("gated-t100", "animroom-gated-t100.scene.json"),
        ("full-t050", "animroom-full-t050.scene.json"),
        ("full-t100", "animroom-full-t100.scene.json"),
    ] {
        let fixture_path = fixture_root.join(fixture);
        let fixture_bytes = fs::read(&fixture_path)
            .unwrap_or_else(|err| panic!("read capture fixture {}: {err}", fixture_path.display()));
        let mut scene: serde_json::Value =
            serde_json::from_slice(&fixture_bytes).unwrap_or_else(|err| {
                panic!("parse capture fixture {}: {err}", fixture_path.display())
            });
        let output_path = temp.path().join(format!("{name}.png"));
        let report_path = temp.path().join(format!("{name}.report.json"));

        // The fixture owns its map, camera, timing, and force settings. Test
        // isolation changes only the two capture products.
        scene["output"] = serde_json::Value::String(output_path.display().to_string());
        scene["measurement"]["report"] =
            serde_json::Value::String(report_path.display().to_string());
        let scene_path = temp.path().join(format!("{name}.scene.json"));
        fs::write(
            &scene_path,
            serde_json::to_vec_pretty(&scene).expect("serialize isolated capture fixture"),
        )
        .unwrap_or_else(|err| panic!("write capture scene {}: {err}", scene_path.display()));

        if !run_capture_or_skip_without_adapter(&workspace, &scene_path) {
            return;
        }
        let compose = capture_report_compose(&report_path);
        assert!(
            compose.passes.iter().map(|pass| pass.rows).sum::<u64>() > 0,
            "{name} must report composed streamed-SH rows on its last measurement frame"
        );
        if name.starts_with("gated") {
            assert_gated_compose_rows_carry_entries(name, &compose);
        }
        pngs.insert(
            name,
            fs::read(&output_path)
                .unwrap_or_else(|err| panic!("read capture PNG {}: {err}", output_path.display())),
        );
    }

    assert_ne!(
        pngs["gated-t050"], pngs["gated-t100"],
        "the stepped authored curve must change the gated capture image",
    );
    assert_ne!(
        pngs["full-t050"], pngs["full-t100"],
        "the stepped authored curve must change the full-resident capture image",
    );
    for time in ["t050", "t100"] {
        let gated = format!("gated-{time}");
        let full = format!("full-{time}");
        assert_eq!(
            pngs[gated.as_str()],
            pngs[full.as_str()],
            "sampled-row and force-full-resident captures must be byte-identical at {time}",
        );
    }
}

const COMPOSE_PASSES: [&str; 3] = [
    "indirect_compose",
    "static_direct_compose",
    "animated_direct_compose",
];

/// The last measured frame's compose gauges for one streamed SH pass.
struct ComposePassRows {
    rows: u64,
    entry_rows: u64,
}

struct CaptureCompose {
    /// `COMPOSE_PASSES` order.
    passes: Vec<ComposePassRows>,
    lifecycle: serde_json::Map<String, serde_json::Value>,
}

fn capture_report_compose(report_path: &std::path::Path) -> CaptureCompose {
    let report_bytes = fs::read(report_path)
        .unwrap_or_else(|err| panic!("read capture report {}: {err}", report_path.display()));
    let report: serde_json::Value = serde_json::from_slice(&report_bytes)
        .unwrap_or_else(|err| panic!("parse capture report {}: {err}", report_path.display()));
    let lifecycle = report
        .pointer("/renderer_accounted_sh/streaming_lifecycle")
        .and_then(serde_json::Value::as_object)
        .unwrap_or_else(|| {
            panic!(
                "capture report {} must contain renderer_accounted_sh.streaming_lifecycle",
                report_path.display()
            )
        })
        .clone();
    let gauge = |pass: &str, field: &str| {
        lifecycle
            .get(pass)
            .and_then(|diagnostics| diagnostics.get(field))
            .and_then(serde_json::Value::as_u64)
            .unwrap_or_else(|| {
                panic!(
                    "capture report {} must contain a u64 streaming_lifecycle.{pass}.{field}",
                    report_path.display()
                )
            })
    };
    let passes = COMPOSE_PASSES
        .into_iter()
        .map(|pass| ComposePassRows {
            rows: gauge(pass, "rows_composed"),
            entry_rows: gauge(pass, "entry_rows_composed"),
        })
        .collect();
    CaptureCompose { passes, lifecycle }
}

// Regression: every gated resident row composed every animated frame, though
// most carry no CSR entry and compose to an animation-independent value.
fn assert_gated_compose_rows_carry_entries(name: &str, compose: &CaptureCompose) {
    let count = |field: &str| {
        compose
            .lifecycle
            .get(field)
            .and_then(serde_json::Value::as_u64)
            .unwrap_or_else(|| panic!("{name} report must contain streaming_lifecycle.{field}"))
    };
    // Settled streaming leaves no install or eviction work that could
    // legitimately compose a zero-entry row on the measured frame.
    // `evictions` is cumulative, so it also rules out eviction work during
    // warmup.
    for field in [
        "queued_clusters",
        "ready_clusters",
        "installed_uncomposed_clusters",
        "evictions",
    ] {
        assert_eq!(count(field), 0, "{name}: {field}");
    }
    assert_eq!(
        count("sampleable_clusters"),
        count("target_clusters"),
        "{name}: every target must be sampleable"
    );
    for (pass, rows) in COMPOSE_PASSES.into_iter().zip(&compose.passes) {
        assert_eq!(
            rows.entry_rows, rows.rows,
            "{name}: every row {pass} composed must carry an entry"
        );
    }
    // Pass A may compose nothing: promotion weights settle before the final
    // frame.
    for (pass, rows) in [
        (COMPOSE_PASSES[0], &compose.passes[0]),
        (COMPOSE_PASSES[2], &compose.passes[2]),
    ] {
        assert!(rows.rows > 0, "{name}: {pass} must compose an entry row");
    }
}

// Manual A/B gate for specular-shadowmask occlusion. The source fixture exists
// only on this branch, so bake it once and hand the exact PRL plus its material
// cache to both binaries through a shared standard dev-layout artifact tree:
//
// ```sh
// BRANCH_WT=/absolute/path/to/specular-branch
// MAIN_WT=/absolute/path/to/clean-main-worktree
// BASELINE_REV=main
// HANDOFF_DIR="$(mktemp -d)"
// git -C "$BRANCH_WT" worktree add --detach "$MAIN_WT" "$BASELINE_REV"
// mkdir -p "$HANDOFF_DIR/content/dev/maps" "$HANDOFF_DIR/baked/materials"
// (
//   cd "$BRANCH_WT"
//   cargo run --quiet -p postretro-level-compiler --bin prl-build -- \
//     content/dev/maps/specular-shadowmask-capture.map \
//     -o "$HANDOFF_DIR/content/dev/maps/specular-shadowmask-capture.prl" \
//     --no-tui
// )
// cp -R "$BRANCH_WT/baked/materials/." "$HANDOFF_DIR/baked/materials/"
// cat > "$HANDOFF_DIR/scene.json" <<EOF
// {
//   "map": "$HANDOFF_DIR/content/dev/maps/specular-shadowmask-capture.prl",
//   "camera": {
//     "position": [-4.064, 4.064, -1.626],
//     "yaw_deg": 45.0,
//     "pitch_deg": 5.0,
//     "fov_deg": 80.0
//   },
//   "resolution": [64, 48],
//   "output": "$HANDOFF_DIR/capture.png"
// }
// EOF
// (cd "$MAIN_WT" && cargo build -p postretro-engine --features capture)
// (cd "$BRANCH_WT" && cargo build -p postretro-engine --features capture)
// "$MAIN_WT/target/debug/postretro-engine" --capture "$HANDOFF_DIR/scene.json"
// mv "$HANDOFF_DIR/capture.png" "$HANDOFF_DIR/baseline.png"
// POSTRETRO_SPEC_SHADOWMASK_FORCE_ONE=1 \
//   "$BRANCH_WT/target/debug/postretro-engine" --capture "$HANDOFF_DIR/scene.json"
// mv "$HANDOFF_DIR/capture.png" "$HANDOFF_DIR/forced.png"
// cmp "$HANDOFF_DIR/baseline.png" "$HANDOFF_DIR/forced.png"
// "$BRANCH_WT/target/debug/postretro-engine" --capture "$HANDOFF_DIR/scene.json"
// mv "$HANDOFF_DIR/capture.png" "$HANDOFF_DIR/occluded.png"
// ```
//
// Run both binaries on the same GPU adapter. The PRL path deliberately remains
// under `<handoff>/content/dev/maps`: capture derives `<handoff>/baked/materials`
// from that layout, so both binaries load the copied specular material instead
// of the black placeholder. A successful `cmp` proves byte identity without
// requiring pre-change main to contain this test or source map. In
// `occluded.png`, the blocker shadow on the north-wall grazing highlight must
// visibly darken relative to `forced.png`. No golden is committed because
// adapter rounding makes rendered output unsuitable for default CI.
#[test]
#[ignore = "requires a GPU adapter and a local prl-build bake; run with `cargo test -p postretro-engine --features capture --test capture_frame -- --ignored`"]
fn specular_shadowmask_capture_scene_compiles_loads_and_writes_png() {
    let workspace = workspace_root();
    // Beside its source, so capture resolves the receiver's specular material
    // rather than the black placeholder (see `compile_dev_map`).
    let map_guard = compile_dev_map(&workspace, "specular-shadowmask-capture");
    let map = map_guard.to_path_buf();

    let loaded = postretro_level_loader::load_prl(&map.to_string_lossy())
        .expect("load compiled specular-shadowmask capture PRL");
    assert_eq!(
        loaded.lights.len(),
        2,
        "capture fixture must have two lights"
    );
    assert!(
        loaded.lights[0].is_dynamic,
        "the dynamic prefix must remain at global world.lights index zero"
    );
    assert!(
        !loaded.lights[1].is_dynamic,
        "the selected point light must follow the dynamic prefix"
    );
    assert_eq!(
        loaded.entity_shadow_lights(),
        &[1],
        "selection indexes must target the selected static light in global world.lights space"
    );
    assert!(
        loaded.shadowmask_atlas.is_some(),
        "capture map must load a ShadowmaskAtlas section"
    );

    let material_index = loaded
        .texture_names
        .iter()
        .position(|name| name == "50-free-textures/concrete_stone_021")
        .expect("capture receiver material must remain in the compiled texture table");
    let material_key = loaded.texture_cache_keys.keys[material_index];
    assert_ne!(
        material_key, [0; 32],
        "capture receiver material must resolve to a compiled .prm bundle"
    );
    let prm_path = workspace.join("baked/materials").join(format!(
        "{}.prm",
        postretro_level_format::prm::cache_filename_for_key(&material_key)
    ));
    let prm_bytes = fs::read(&prm_path)
        .unwrap_or_else(|err| panic!("read capture receiver bundle {}: {err}", prm_path.display()));
    let (header, slots) = postretro_level_format::prm::PrmFile::from_bytes_partial(&prm_bytes);
    header.expect("capture receiver .prm header must be valid");
    let specular = slots
        .into_iter()
        .nth(1)
        .expect("capture receiver .prm slot table must include specular index")
        .expect("capture receiver .prm must carry a specular slot");
    assert_eq!(
        specular.format,
        postretro_level_format::prm::PrmFormat::R8Unorm,
        "capture receiver specular slot must use the runtime R8 format"
    );
    assert!(
        specular.payload.iter().any(|&value| value != 0),
        "capture receiver specular payload must contain non-black texels"
    );

    let temp = tempfile::tempdir().expect("create isolated capture directory");
    let scene_path = temp.path().join("scene.json");
    let output_path = temp.path().join("capture.png");
    let scene = serde_json::json!({
        "map": map.display().to_string(),
        "camera": {
            // Quake (64, 160, 160) translated to engine axes, looking across
            // the north-wall receiver at a grazing angle around the blocker.
            "position": [-4.064, 4.064, -1.626],
            "yaw_deg": 45.0,
            "pitch_deg": 5.0,
            "fov_deg": 80.0
        },
        "resolution": [CAPTURE_WIDTH, CAPTURE_HEIGHT],
        "output": output_path.display().to_string()
    });
    fs::write(
        &scene_path,
        serde_json::to_vec_pretty(&scene).expect("serialize capture scene"),
    )
    .expect("write capture scene");

    let result = capture_command(&workspace, &scene_path)
        .output()
        .expect("launch postretro capture");
    assert!(
        result.status.success(),
        "capture failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr),
    );

    let image = image::ImageReader::open(&output_path)
        .expect("open capture PNG")
        .with_guessed_format()
        .expect("detect capture image format")
        .decode()
        .expect("decode capture PNG");
    assert_eq!(image.dimensions(), (CAPTURE_WIDTH, CAPTURE_HEIGHT));
}

// Regression: a static capture used to draw only world geometry, so it could
// not prove that the alarm's animated direct term reached the map-authored
// closet mover and prop_mesh. Keep these as same-adapter comparisons instead
// of committed PNGs: adapter rounding makes cross-adapter pixels unsuitable
// for the default test matrix.
#[test]
#[ignore = "requires a GPU adapter and a local prl-build bake; run with `cargo test -p postretro-engine --features capture --test capture_frame -- --ignored`"]
fn spawner_capture_forced_alarm_reds_dynamic_receivers_and_keeps_baked_rest() {
    let workspace = workspace_root();
    // Beside its source, so capture resolves the baked material cache rather
    // than placeholder resources (see `compile_dev_map`). The direct-light
    // control decodes id 45 whole, so the bake keeps its body.
    let map_guard = compile_dev_map_whole_load_sh(&workspace, "spawner-test");
    let map = map_guard.to_path_buf();

    let loaded = postretro_level_loader::load_prl(&map.to_string_lossy())
        .expect("load spawner capture fixture");
    let alarm = loaded
        .lights
        .iter()
        .find(|light| light.tags.iter().any(|tag| tag == "alarm_light"))
        .expect("fixture contains alarm light");
    let slot = alarm
        .animated_slot
        .expect("alarm reserves an animated descriptor") as usize;
    let descriptor = &loaded.animation_descriptors()[slot];
    assert_eq!(
        descriptor.start_active, 1,
        "fixture must exercise baked start-active rest"
    );

    let temp = tempfile::tempdir().expect("create isolated capture directory");
    let rest_scene = temp.path().join("rest.json");
    let rest_output = temp.path().join("rest.png");
    write_spawner_capture_scene(&rest_scene, &map, &rest_output, None);

    // This first process has no authored state. Its descriptor is precisely
    // the baked start_active rest state installed with the level geometry.
    if !run_capture_or_skip_without_adapter(&workspace, &rest_scene) {
        return;
    }
    let rest_bytes = fs::read(&rest_output).expect("read first rest capture bytes");

    let red_scene = temp.path().join("red.json");
    let red_output = temp.path().join("red.png");
    write_spawner_capture_scene(&red_scene, &map, &red_output, Some([4.0, 0.0, 0.0]));

    // Do not reuse the rest process: capture-process isolation prevents the
    // authored red descriptor seed from leaking into the rest baseline.
    if !run_capture_or_skip_without_adapter(&workspace, &red_scene) {
        return;
    }

    // Run the exact same scene in another process after the authored-red scene.
    // This pins byte determinism and the fresh process's baked-rest baseline.
    if !run_capture_or_skip_without_adapter(&workspace, &rest_scene) {
        return;
    }
    assert_eq!(
        fs::read(&rest_output).expect("read repeated rest capture bytes"),
        rest_bytes,
        "identical rest captures on one adapter must produce identical PNG bytes",
    );

    let rest = load_capture_rgba(&rest_output);
    let red = load_capture_rgba(&red_output);
    assert_eq!(
        rest.dimensions(),
        (RECEIVER_CAPTURE_WIDTH, RECEIVER_CAPTURE_HEIGHT),
        "rest capture must use the requested dimensions",
    );
    assert_eq!(red.dimensions(), rest.dimensions());
    let dark_scene = temp.path().join("dark.json");
    let dark_output = temp.path().join("dark.png");
    write_spawner_capture_scene(&dark_scene, &map, &dark_output, Some([0.0; 3]));
    if !run_capture_or_skip_without_adapter(&workspace, &dark_scene) {
        return;
    }
    let dark = load_capture_rgba(&dark_output);
    assert_region_has_baked_rest_radiance("cone-lit wall", &rest, &dark, (432, 152, 160, 136));
    assert_ne!(
        red, rest,
        "the forced-red scene must remain distinct from the unmodified baked rest frame",
    );

    let no_direct_map = capture_receiver_controls::without_animated_direct(&map, slot as u32);
    let no_direct_scene = temp.path().join("rest-without-alarm-direct.json");
    let no_direct_output = temp.path().join("rest-without-alarm-direct.png");
    write_spawner_capture_scene(&no_direct_scene, &no_direct_map, &no_direct_output, None);
    if !run_capture_or_skip_without_adapter(&workspace, &no_direct_scene) {
        return;
    }
    let no_direct = load_capture_rgba(&no_direct_output);

    // Bake once. Each control changes only one receiver record, preserving
    // every lighting payload and the other receiver. Triangle masks bound the
    // receiver footprint; removal controls distinguish its visible surfaces
    // from world geometry that occludes those projected triangles.
    let mut closet_door_pixels = None;
    for receiver in [
        capture_receiver_controls::Receiver::Mover,
        capture_receiver_controls::Receiver::Prop,
    ] {
        let mask = capture_receiver_controls::receiver_mask(&map, &workspace, receiver);
        let absent_map = capture_receiver_controls::without_receiver(&map, receiver);
        let absent_scene = temp
            .path()
            .join(format!("absent-{}.json", receiver.label()));
        let absent_output = temp.path().join(format!("absent-{}.png", receiver.label()));
        write_spawner_capture_scene(
            &absent_scene,
            &absent_map,
            &absent_output,
            Some([4.0, 0.0, 0.0]),
        );
        if !run_capture_or_skip_without_adapter(&workspace, &absent_scene) {
            return;
        }
        let proven_receiver_pixels = assert_receiver_reddens(
            receiver.label(),
            &rest,
            &red,
            &load_capture_rgba(&absent_output),
            &mask,
        );
        assert_receiver_has_baked_rest_radiance(
            receiver.label(),
            &rest,
            &dark,
            &no_direct,
            &proven_receiver_pixels,
        );
        if matches!(receiver, capture_receiver_controls::Receiver::Mover) {
            closet_door_pixels = Some(proven_receiver_pixels);
        }
    }
    assert_region_reddens("cone-lit wall", &rest, &red, (432, 152, 160, 136));

    // A normal one-frame capture cannot tick far enough to reach each point
    // in the promotion ramp. Pin w only after the normal candidate/pool
    // decision, at this motionless authored door pose, so the frames exercise
    // the actual promoted forward term, slot/depth path, and section-45
    // subtraction. `red` deliberately omits force_promotion: it is the v1
    // flat delta-only control against which w=0 must remain byte-identical.
    let mut promoted = Vec::new();
    for weight in [0.0, 0.25, 0.5, 0.75, 1.0] {
        let scene = temp.path().join(format!("promoted-w-{weight:.2}.json"));
        let output = temp.path().join(format!("promoted-w-{weight:.2}.png"));
        write_spawner_promoted_capture_scene(&scene, &map, &output, Some([4.0, 0.0, 0.0]), weight);
        if !run_capture_or_skip_without_adapter(&workspace, &scene) {
            return;
        }
        promoted.push((weight, output));
    }
    assert_eq!(
        fs::read(&promoted[0].1).expect("read w=0 promoted capture bytes"),
        fs::read(&red_output).expect("read v1 delta-only capture bytes"),
        "forced w=0 must be byte-identical to the v1 forced-red section-45 delta capture",
    );
    let promoted_frames: Vec<_> = promoted
        .iter()
        .map(|(weight, output)| (*weight, load_capture_rgba(output)))
        .collect();
    assert_promoted_door_red_shadow_crossfade(
        &red,
        &dark,
        &promoted_frames,
        &closet_door_pixels.expect("closet mover removal control produced receiver pixels"),
    );
}

fn write_spawner_capture_scene(
    scene_path: &std::path::Path,
    map: &std::path::Path,
    output: &std::path::Path,
    alarm_radiance: Option<[f32; 3]>,
) {
    write_spawner_capture_scene_with_promotion(scene_path, map, output, alarm_radiance, None);
}

fn write_spawner_promoted_capture_scene(
    scene_path: &std::path::Path,
    map: &std::path::Path,
    output: &std::path::Path,
    alarm_radiance: Option<[f32; 3]>,
    promotion_weight: f32,
) {
    write_spawner_capture_scene_with_promotion(
        scene_path,
        map,
        output,
        alarm_radiance,
        Some(promotion_weight),
    );
}

fn write_spawner_capture_scene_with_promotion(
    scene_path: &std::path::Path,
    map: &std::path::Path,
    output: &std::path::Path,
    alarm_radiance: Option<[f32; 3]>,
    promotion_weight: Option<f32>,
) {
    let mut scene = serde_json::json!({
        "map": map.display().to_string(),
        "camera": {
            // Quake (roughly 104, -240, 87) translated to engine axes. This
            // frames the closet-door mover, prop_mesh, and the static wall in
            // alarm_light's authored cone at their no-tick rest poses.
            "position": RECEIVER_EYE,
            "yaw_deg": RECEIVER_YAW_DEG,
            "pitch_deg": RECEIVER_PITCH_DEG,
            "fov_deg": RECEIVER_FOV_DEG
        },
        "resolution": [RECEIVER_CAPTURE_WIDTH, RECEIVER_CAPTURE_HEIGHT],
        "output": output.display().to_string()
    });
    if let Some(radiance) = alarm_radiance {
        scene["force_active"] = serde_json::json!([
            { "tag": "alarm_light", "radiance": radiance }
        ]);
    }
    if let Some(weight) = promotion_weight {
        scene["force_promotion"] = serde_json::json!([
            { "tag": "alarm_light", "weight": weight }
        ]);
    }
    fs::write(
        scene_path,
        serde_json::to_vec_pretty(&scene).expect("serialize spawner capture scene"),
    )
    .expect("write spawner capture scene");
}

fn rgb_sum(pixel: [u8; 4]) -> i32 {
    pixel[..3].iter().map(|channel| i32::from(*channel)).sum()
}

// The full promoted endpoint gives the stable split: door texels whose
// section-45 delta was already close to the true unoccluded result remain
// constant, while texels in the prop's cast shadow are darker. Only the
// promoted slot's entity depth knows that shadow; the convex door cannot shadow
// its own lit faces. The test selects both populations from the independently
// receiver-proven mask, then requires every intermediate forced-w frame to
// track the appropriate trend.
fn assert_promoted_door_red_shadow_crossfade(
    v1_delta: &RgbaImage,
    dark: &RgbaImage,
    promoted_frames: &[(f32, RgbaImage)],
    door_pixels: &[(u32, u32)],
) {
    const MIN_SHADOWED_PIXELS: usize = 32;
    const MIN_LIT_PIXELS: usize = 32;
    const SHADOW_DARKENING: i32 = 8;
    const LIT_ENDPOINT_DRIFT: i32 = 12;
    const INTERMEDIATE_LIT_DRIFT: i32 = 16;

    assert_eq!(
        promoted_frames
            .iter()
            .map(|(weight, _)| *weight)
            .collect::<Vec<_>>(),
        vec![0.0, 0.25, 0.5, 0.75, 1.0],
        "the forced-w golden must cover the complete promoted crossfade",
    );
    let fully_promoted = &promoted_frames
        .last()
        .expect("forced-w golden has a w=1 frame")
        .1;

    let shadowed: Vec<_> = door_pixels
        .iter()
        .filter(|&&(x, y)| {
            let delta = rgb_sum(v1_delta.get_pixel(x, y).0);
            let promoted = rgb_sum(fully_promoted.get_pixel(x, y).0);
            let dark_red = i32::from(dark.get_pixel(x, y).0[0]);
            delta - promoted >= SHADOW_DARKENING
                && i32::from(v1_delta.get_pixel(x, y).0[0]) - dark_red > 8
        })
        .copied()
        .collect();
    assert!(
        shadowed.len() >= MIN_SHADOWED_PIXELS,
        "promoted closet door must expose at least {MIN_SHADOWED_PIXELS} red prop-shadowed texels; found {}",
        shadowed.len(),
    );
    for pair in promoted_frames.windows(2) {
        let (previous_weight, previous) = &pair[0];
        let (next_weight, next) = &pair[1];
        for &(x, y) in &shadowed {
            assert!(
                rgb_sum(next.get_pixel(x, y).0) <= rgb_sum(previous.get_pixel(x, y).0),
                "prop-shadowed texel ({x}, {y}) brightened from forced w={previous_weight} to w={next_weight}",
            );
        }
    }

    let lit: Vec<_> = door_pixels
        .iter()
        .filter(|&&(x, y)| {
            let delta = rgb_sum(v1_delta.get_pixel(x, y).0);
            let promoted = rgb_sum(fully_promoted.get_pixel(x, y).0);
            let dark_pixel = dark.get_pixel(x, y).0;
            (delta - promoted).abs() <= LIT_ENDPOINT_DRIFT
                && i32::from(fully_promoted.get_pixel(x, y).0[0]) - i32::from(dark_pixel[0]) > 8
        })
        .copied()
        .collect();
    assert!(
        lit.len() >= MIN_LIT_PIXELS,
        "promoted closet door must retain at least {MIN_LIT_PIXELS} red lit texels; found {}",
        lit.len(),
    );
    for (weight, frame) in promoted_frames {
        for &(x, y) in &lit {
            assert!(
                (rgb_sum(frame.get_pixel(x, y).0) - rgb_sum(v1_delta.get_pixel(x, y).0)).abs()
                    <= INTERMEDIATE_LIT_DRIFT,
                "lit red texel ({x}, {y}) drifted too far at forced w={weight}",
            );
        }
    }
}

fn run_capture_or_skip_without_adapter(
    workspace: &std::path::Path,
    scene_path: &std::path::Path,
) -> bool {
    let result = capture_command(workspace, scene_path)
        .output()
        .expect("launch postretro capture");
    if result.status.success() {
        return true;
    }

    let output = format!(
        "stdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr),
    );
    if output.contains("frame capture requires a GPU adapter") {
        eprintln!("skipping capture golden: no GPU adapter available");
        return false;
    }

    panic!("capture failed\n{output}");
}

fn assert_region_has_baked_rest_radiance(
    label: &str,
    rest: &RgbaImage,
    dark: &RgbaImage,
    (left, top, width, height): (u32, u32, u32, u32),
) {
    // Only alarm radiance differs. Other baked lighting and ambient floor
    // cannot satisfy this comparison if the rest descriptor is dropped.
    const MIN_LIT_PIXELS: usize = 64;

    let lit_pixels = (top..top + height)
        .flat_map(|y| (left..left + width).map(move |x| (x, y)))
        .filter(|&(x, y)| {
            let rest = rest.get_pixel(x, y).0;
            let dark = dark.get_pixel(x, y).0;
            (0..3)
                .map(|c| i32::from(rest[c]) - i32::from(dark[c]))
                .sum::<i32>()
                > 12
        })
        .count();
    assert!(
        lit_pixels >= MIN_LIT_PIXELS,
        "{label} must retain visible baked rest radiance without force_active; \
         found {lit_pixels} pixels brighter than the zero-radiance alarm control",
    );
}

fn assert_receiver_reddens(
    label: &str,
    rest: &RgbaImage,
    red: &RgbaImage,
    absent: &RgbaImage,
    mask: &[(u32, u32)],
) -> Vec<(u32, u32)> {
    // The projected triangle union is only a search region: it has no depth
    // test and includes surfaces hidden behind world geometry or outside the
    // alarm cone. Its area cannot be a denominator for visible, lit coverage.
    // Keep an absolute floor of independently proven receiver pixels; both
    // removal and light-state comparisons must pass at every counted pixel.
    const MIN_REDDENED_RECEIVER_PIXELS: usize = 64;

    let reddened_receiver_pixels: Vec<_> = mask
        .iter()
        .filter(|&&(x, y)| {
            let rest = rest.get_pixel(x, y).0;
            let red = red.get_pixel(x, y).0;
            let absent = absent.get_pixel(x, y).0;
            let receiver_difference: i32 = (0..3)
                .map(|c| (i32::from(red[c]) - i32::from(absent[c])).abs())
                .sum();
            let chroma_gain =
                (i32::from(red[0]) - i32::from(red[1])) - (i32::from(rest[0]) - i32::from(rest[1]));
            // A missing color draw that still casts a shadow can only darken
            // the background relative to removal. Require added red light on
            // the receiver footprint, not merely a shadow color difference.
            receiver_difference > 12
                && i32::from(red[0]) - i32::from(absent[0]) > 4
                && chroma_gain > 8
        })
        .copied()
        .collect();
    assert!(
        reddened_receiver_pixels.len() >= MIN_REDDENED_RECEIVER_PIXELS,
        "{label} must be present and redden on its projected triangles: \
         {} proven receiver pixels in a {}-pixel search region, \
         need {MIN_REDDENED_RECEIVER_PIXELS}",
        reddened_receiver_pixels.len(),
        mask.len(),
    );
    reddened_receiver_pixels
}

fn assert_receiver_has_baked_rest_radiance(
    label: &str,
    rest: &RgbaImage,
    dark: &RgbaImage,
    no_direct: &RgbaImage,
    proven_receiver_pixels: &[(u32, u32)],
) {
    // The red/removal comparison proves these pixels belong to the receiver.
    // Requiring both deltas excludes unrelated world light and alarm indirect
    // SH: only the rest descriptor's direct-SH contribution can satisfy both.
    const MIN_LIT_RECEIVER_PIXELS: usize = 64;
    let lit_pixels = proven_receiver_pixels
        .iter()
        .filter(|&&(x, y)| {
            let rest = rest.get_pixel(x, y).0;
            [dark, no_direct].iter().all(|control| {
                let control = control.get_pixel(x, y).0;
                (0..3)
                    .map(|channel| i32::from(rest[channel]) - i32::from(control[channel]))
                    .sum::<i32>()
                    > 12
            })
        })
        .count();
    assert!(
        lit_pixels >= MIN_LIT_RECEIVER_PIXELS,
        "{label} must retain baked rest direct-SH radiance without force_active: \
         {lit_pixels} proven receiver pixels exceed both zero-alarm and zero-direct controls, \
         need {MIN_LIT_RECEIVER_PIXELS}",
    );
}

// Regression: the prop's projected silhouette includes occluded and unlit
// surfaces, so demanding red pixels across 10% of that union rejected its draw.
#[test]
fn receiver_predicate_accepts_visible_lit_patch_with_occluded_projected_triangles() {
    let rest = RgbaImage::from_pixel(64, 64, image::Rgba([40, 40, 40, 255]));
    let mut red = RgbaImage::from_pixel(64, 64, image::Rgba([80, 30, 30, 255]));
    let absent = red.clone();
    let mask: Vec<_> = (0..64).flat_map(|y| (0..64).map(move |x| (x, y))).collect();

    // Most projected pixels show an occluding wall that reddens too. Only this
    // visible patch is brighter than the same-lit wall in the removal control.
    for y in 24..32 {
        for x in 24..32 {
            red.put_pixel(x, y, image::Rgba([100, 30, 30, 255]));
        }
    }
    assert_receiver_reddens("partly occluded receiver", &rest, &red, &absent, &mask);
    red.put_pixel(24, 24, *absent.get_pixel(24, 24));
    assert!(
        std::panic::catch_unwind(|| {
            assert_receiver_reddens(
                "insufficient receiver coverage",
                &rest,
                &red,
                &absent,
                &mask,
            );
        })
        .is_err()
    );
    assert!(
        std::panic::catch_unwind(|| {
            assert_receiver_reddens("occluding wall only", &rest, &absent, &absent, &mask);
        })
        .is_err()
    );
}

#[test]
fn receiver_predicate_rejects_shadow_only_and_unchanged_receiver_color() {
    let rest = RgbaImage::from_pixel(16, 16, image::Rgba([40, 40, 40, 255]));
    let red = RgbaImage::from_pixel(16, 16, image::Rgba([80, 30, 30, 255]));
    let absent = RgbaImage::from_pixel(16, 16, image::Rgba([100, 60, 60, 255]));
    let mask: Vec<_> = (0..16).flat_map(|y| (0..16).map(move |x| (x, y))).collect();

    // A surviving shadow draw can change the background and its red chroma,
    // but cannot supply the added red channel required for receiver presence.
    assert!(
        std::panic::catch_unwind(|| {
            assert_receiver_reddens("shadow only", &rest, &red, &absent, &mask);
        })
        .is_err()
    );
    assert!(
        std::panic::catch_unwind(|| {
            assert_receiver_reddens("unchanged receiver", &red, &red, &rest, &mask);
        })
        .is_err()
    );
}

// Regression: broad crops accepted red walls when the receiver draw vanished.
#[test]
fn receiver_predicate_rejects_background_only_and_requires_substantial_coverage() {
    let rest = RgbaImage::from_pixel(16, 16, image::Rgba([40, 40, 40, 255]));
    let red = RgbaImage::from_pixel(16, 16, image::Rgba([80, 30, 30, 255]));
    let mask: Vec<_> = (0..16).flat_map(|y| (0..16).map(move |x| (x, y))).collect();
    assert!(
        std::panic::catch_unwind(|| assert_receiver_reddens("missing", &rest, &red, &red, &mask))
            .is_err()
    );
    let mut only_one_receiver_pixel = red.clone();
    only_one_receiver_pixel.put_pixel(0, 0, image::Rgba([10, 10, 10, 255]));
    assert!(
        std::panic::catch_unwind(|| assert_receiver_reddens(
            "one pixel",
            &rest,
            &red,
            &only_one_receiver_pixel,
            &mask
        ))
        .is_err()
    );
    assert_receiver_reddens("visible receiver", &rest, &red, &rest, &mask);
}

#[test]
fn receiver_rest_predicate_rejects_forward_or_indirect_light_without_rest_direct_sh() {
    // Regression: a bright static wall passed AC3 even when the receivers'
    // separate direct-SH paths lost the baked start-active descriptor.
    let mut rest = RgbaImage::from_pixel(16, 16, image::Rgba([200, 200, 200, 255]));
    let dark = RgbaImage::from_pixel(16, 16, image::Rgba([40, 40, 40, 255]));
    let absent = RgbaImage::from_pixel(16, 16, image::Rgba([80, 40, 40, 255]));
    let mut red = absent.clone();
    for y in 0..8 {
        for x in 0..8 {
            rest.put_pixel(x, y, image::Rgba([60, 60, 60, 255]));
            red.put_pixel(x, y, image::Rgba([120, 40, 40, 255]));
        }
    }
    let mask: Vec<_> = (0..16).flat_map(|y| (0..16).map(move |x| (x, y))).collect();
    let proven = assert_receiver_reddens("receiver patch", &rest, &red, &absent, &mask);
    assert_eq!(proven.len(), 64);

    // World/forward and indirect light remain bright, and red mode works,
    // but the direct-only control is identical at rest: this must fail.
    let mut no_direct = rest.clone();
    assert!(
        std::panic::catch_unwind(|| {
            assert_receiver_has_baked_rest_radiance(
                "rest direct missing",
                &rest,
                &dark,
                &no_direct,
                &proven,
            );
        })
        .is_err()
    );
    for &(x, y) in &proven {
        no_direct.put_pixel(x, y, *dark.get_pixel(x, y));
    }
    assert_receiver_has_baked_rest_radiance(
        "rest direct present",
        &rest,
        &dark,
        &no_direct,
        &proven,
    );
    assert!(
        std::panic::catch_unwind(|| {
            assert_receiver_has_baked_rest_radiance(
                "rest descriptor missing",
                &rest,
                &rest,
                &no_direct,
                &proven,
            );
        })
        .is_err()
    );
    no_direct.put_pixel(0, 0, *rest.get_pixel(0, 0));
    assert!(
        std::panic::catch_unwind(|| {
            assert_receiver_has_baked_rest_radiance(
                "insufficient rest coverage",
                &rest,
                &dark,
                &no_direct,
                &proven,
            );
        })
        .is_err()
    );
}

#[test]
fn rest_predicate_rejects_brightness_unrelated_to_alarm_descriptor() {
    let unrelated_light = RgbaImage::from_pixel(16, 16, image::Rgba([200, 200, 200, 255]));
    assert!(
        std::panic::catch_unwind(|| assert_region_has_baked_rest_radiance(
            "unrelated light",
            &unrelated_light,
            &unrelated_light,
            (0, 0, 16, 16)
        ))
        .is_err()
    );
}

fn assert_region_reddens(
    label: &str,
    rest: &RgbaImage,
    red: &RgbaImage,
    (left, top, width, height): (u32, u32, u32, u32),
) {
    let mut red_chroma_delta = 0_i64;
    for y in top..top + height {
        for x in left..left + width {
            let rest_pixel = rest.get_pixel(x, y).0;
            let red_pixel = red.get_pixel(x, y).0;
            let rest_chroma = i64::from(rest_pixel[0]) - i64::from(rest_pixel[1]);
            let red_chroma = i64::from(red_pixel[0]) - i64::from(red_pixel[1]);
            red_chroma_delta += red_chroma - rest_chroma;
        }
    }

    assert!(
        red_chroma_delta > 256,
        "{label} must gain visible red chroma under the authored alarm descriptor; \
         same-adapter crop delta was {red_chroma_delta}",
    );
}

const GHOST_WIDTH: u32 = 320;
const GHOST_HEIGHT: u32 = 240;
/// Copy B sits this many Quake units along +x from copy A
/// (`content/dev/maps/ghost-links.map`).
const GHOST_COPY_B_X: f32 = 4096.0;
/// A pixel the ghost changes by less than this, on every channel, is outside
/// its footprint: far above PNG noise, well below the ghost's contrast.
const GHOST_FOOTPRINT_DELTA: i32 = 24;
/// Per-channel slack for "unchanged" and "equal" pixels.
const GHOST_PIXEL_SLACK: i32 = 3;
const ECHO_OPACITY: f32 = 0.45;
/// Two settings of the copies' animated alcove lamp, the light capture can
/// vary at run time. Both keep the scene under the bloom threshold, so the
/// ghost's own pixels and their neighbours carry no bloom from the lamp.
const LAMP_WARM: [f32; 3] = [2.0, 1.8, 1.6];
const LAMP_RED: [f32; 3] = [4.0, 0.2, 0.2];

/// The camera in one copy, standing west of centre and looking east at the
/// doorway, with the low cover wall in front of the doorway's south half.
fn ghost_camera(copy_x: f32) -> capture_ghost_controls::Camera {
    capture_ghost_controls::Camera {
        eye: capture_ghost_controls::quake_point(copy_x - 64.0, 0.0, 56.0),
        yaw_deg: 0.0,
        pitch_deg: -4.0,
        fov_deg: 70.0,
        width: GHOST_WIDTH,
        height: GHOST_HEIGHT,
    }
}

/// The capture-only stand-in for the dev mod's `echo` style at `opacity`.
fn echo_style(opacity: f32) -> serde_json::Value {
    serde_json::json!([
        { "name": "echo", "tint": [0.6, 0.8, 1.0], "opacity": opacity, "saturation": 0.2 }
    ])
}

#[allow(clippy::too_many_arguments)]
fn capture_ghost_scene(
    workspace: &std::path::Path,
    dir: &std::path::Path,
    label: &str,
    map: &std::path::Path,
    camera: capture_ghost_controls::Camera,
    styles: serde_json::Value,
    transparency: &str,
    lamp: [f32; 3],
) -> Option<RgbaImage> {
    let scene_path = dir.join(format!("{label}.json"));
    let output = dir.join(format!("{label}.png"));
    let scene = serde_json::json!({
        "map": map.display().to_string(),
        "camera": camera.scene_json(),
        "resolution": [camera.width, camera.height],
        "output": output.display().to_string(),
        "ghost_styles": styles,
        "ghost_transparency": transparency,
        "force_active": [{ "tag": "alcove_lamp", "radiance": lamp }],
    });
    fs::write(
        &scene_path,
        serde_json::to_vec_pretty(&scene).expect("serialize ghost capture scene"),
    )
    .expect("write ghost capture scene");
    run_capture_or_skip_without_adapter(workspace, &scene_path).then(|| load_capture_rgba(&output))
}

fn channel_delta(a: [u8; 4], b: [u8; 4]) -> i32 {
    (0..3)
        .map(|channel| (i32::from(a[channel]) - i32::from(b[channel])).abs())
        .max()
        .unwrap_or(0)
}

fn pixels(width: u32, height: u32) -> impl Iterator<Item = (u32, u32)> {
    (0..height).flat_map(move |y| (0..width).map(move |x| (x, y)))
}

/// Pixels where `with` differs from `without` by at least the footprint delta.
fn ghost_footprint(with: &RgbaImage, without: &RgbaImage) -> Vec<bool> {
    pixels(with.width(), with.height())
        .map(|(x, y)| {
            channel_delta(with.get_pixel(x, y).0, without.get_pixel(x, y).0)
                >= GHOST_FOOTPRINT_DELTA
        })
        .collect()
}

/// `mask` grown by `radius` pixels, so a check outside it skips edge pixels.
fn dilate(mask: &[bool], width: u32, height: u32, radius: i32) -> Vec<bool> {
    pixels(width, height)
        .map(|(x, y)| {
            (-radius..=radius).any(|dy| {
                (-radius..=radius).any(|dx| {
                    let (nx, ny) = (x as i32 + dx, y as i32 + dy);
                    nx >= 0
                        && ny >= 0
                        && nx < width as i32
                        && ny < height as i32
                        && mask[(ny as u32 * width + nx as u32) as usize]
                })
            })
        })
        .collect()
}

fn masked(mask: &[bool], width: u32) -> impl Iterator<Item = (u32, u32)> + '_ {
    mask.iter()
        .enumerate()
        .filter(|(_, inside)| **inside)
        .map(move |(index, _)| (index as u32 % width, index as u32 / width))
}

/// A blended ghost leaves the geometry behind it visible: across the
/// footprint, the blended frame sits between the ghost-free frame and the
/// fully opaque ghost, at about the presented opacity of the way, never at
/// either end. Returns the median blend fraction.
fn blended_with_scene_behind(
    blend: &RgbaImage,
    scene: &RgbaImage,
    opaque: &RgbaImage,
    footprint: &[bool],
) -> Result<f32, String> {
    let mut fractions = Vec::new();
    let mut outside = 0usize;
    let mut total = 0usize;
    for (x, y) in masked(footprint, blend.width()) {
        let (b, s, o) = (
            blend.get_pixel(x, y).0,
            scene.get_pixel(x, y).0,
            opaque.get_pixel(x, y).0,
        );
        total += 1;
        let between = (0..3).all(|c| {
            let (lo, hi) = (s[c].min(o[c]), s[c].max(o[c]));
            i32::from(b[c]) >= i32::from(lo) - GHOST_PIXEL_SLACK
                && i32::from(b[c]) <= i32::from(hi) + GHOST_PIXEL_SLACK
        });
        if !between {
            outside += 1;
        }
        // The channel the ghost moves most measures how far toward it the
        // blend went.
        let channel = (0..3)
            .max_by_key(|&c| (i32::from(o[c]) - i32::from(s[c])).abs())
            .unwrap();
        let span = f32::from(o[channel]) - f32::from(s[channel]);
        fractions.push((f32::from(b[channel]) - f32::from(s[channel])) / span);
    }
    if total < 500 {
        return Err(format!("ghost footprint too small: {total} pixels"));
    }
    if outside * 20 > total {
        return Err(format!(
            "{outside} of {total} footprint pixels fall outside the scene-to-ghost span"
        ));
    }
    fractions.sort_by(f32::total_cmp);
    let median = fractions[fractions.len() / 2];
    if !(0.2..=0.8).contains(&median) {
        return Err(format!(
            "median blend fraction {median} is not a translucent ghost over visible geometry"
        ));
    }
    Ok(median)
}

/// A dithered ghost interleaves unblended pixels: each footprint pixel is
/// either the opaque ghost or the ghost-free scene, and the ghost's share of
/// the footprint is the presented opacity, within tolerance. Returns it.
fn dithered_at_opacity(
    dither: &RgbaImage,
    scene: &RgbaImage,
    opaque: &RgbaImage,
    footprint: &[bool],
    opacity: f32,
) -> Result<f32, String> {
    let (mut ghost, mut background, mut mixed) = (0usize, 0usize, 0usize);
    for (x, y) in masked(footprint, dither.width()) {
        let d = dither.get_pixel(x, y).0;
        if channel_delta(d, opaque.get_pixel(x, y).0) <= GHOST_PIXEL_SLACK {
            ghost += 1;
        } else if channel_delta(d, scene.get_pixel(x, y).0) <= GHOST_PIXEL_SLACK {
            background += 1;
        } else {
            mixed += 1;
        }
    }
    let total = ghost + background + mixed;
    if total < 500 {
        return Err(format!("ghost footprint too small: {total} pixels"));
    }
    if mixed * 10 > total {
        return Err(format!(
            "{mixed} of {total} footprint pixels are neither ghost nor scene: blended, not dithered"
        ));
    }
    let coverage = ghost as f32 / (ghost + background) as f32;
    if (coverage - opacity).abs() > 0.08 {
        return Err(format!(
            "dither coverage {coverage} is not the presented opacity {opacity} \
             ({ghost} ghost, {background} scene, {mixed} mixed)"
        ));
    }
    Ok(coverage)
}

/// Mean blue minus red across `mask`, 0..=255 units.
fn mean_blue_minus_red(image: &RgbaImage, mask: &[bool]) -> f32 {
    let mut sum = 0.0;
    let mut count = 0.0;
    for (x, y) in masked(mask, image.width()) {
        let pixel = image.get_pixel(x, y).0;
        sum += f32::from(pixel[2]) - f32::from(pixel[0]);
        count += 1.0;
    }
    sum / count
}

// A headless capture of the dev map's tagged barrier, on the
// link armed on spawn, at rest. Capture loads no manifest, so the scene file
// stands in for the dev mod's `echo` style and `render.ghosts`. The ghost
// presents at full membership and full style opacity (capture is outside the
// limiter): tinted, blended over visible geometry, casting no shadow, unlit
// (pixel-identical under two dynamic-light setups) and depth-tested (the part
// behind the nearer cover wall does not draw). Under dither the same capture
// interleaves unblended ghost and scene pixels at the presented opacity. Each
// predicate rejects the ghosts-disabled control.
#[test]
#[ignore = "requires a GPU adapter and a local prl-build bake; run with `cargo test -p postretro-engine --features capture --test capture_frame -- --ignored`"]
fn ghost_link_capture_draws_the_armed_barrier_tinted_unlit_unshadowed_and_depth_tested() {
    let workspace = workspace_root();
    let map_guard = compile_dev_map(&workspace, "ghost-links");
    let map = map_guard.to_path_buf();
    let off = capture_ghost_controls::with_links_disarmed(&map);

    let loaded = postretro_level_loader::load_prl(&map.to_string_lossy()).expect("load fixture");
    let link = &loaded.ghost_links.links[0];
    assert!(
        link.enabled_on_spawn && link.ghost_tags == ["vault_barrier"],
        "echo_a, armed on spawn, ghosts the barrier"
    );
    assert_eq!(
        link.landmark_yaw, link.target_yaw,
        "the fixture's mapping is a pure translation"
    );
    let offset = glam::Vec3::from(link.target_origin) - glam::Vec3::from(link.landmark_origin);

    let temp = tempfile::tempdir().expect("create isolated capture directory");
    let camera = ghost_camera(GHOST_COPY_B_X);
    let shot = |label: &str, map: &std::path::Path, styles, transparency, lamp| {
        capture_ghost_scene(
            &workspace,
            temp.path(),
            label,
            map,
            camera,
            styles,
            transparency,
            lamp,
        )
    };
    let Some(blend) = shot("blend", &map, echo_style(ECHO_OPACITY), "blend", LAMP_WARM) else {
        return;
    };
    let scene = shot("scene", &off, echo_style(ECHO_OPACITY), "blend", LAMP_WARM).unwrap();
    let opaque = shot("opaque", &map, echo_style(1.0), "blend", LAMP_WARM).unwrap();
    let opaque_relit = shot("opaque-red", &map, echo_style(1.0), "blend", LAMP_RED).unwrap();
    let scene_relit = shot("scene-red", &off, echo_style(1.0), "blend", LAMP_RED).unwrap();
    // The floor style's tint and saturation (white, 0), at full opacity.
    let floor = shot(
        "floor",
        &map,
        serde_json::json!([{ "name": "echo", "opacity": 1.0 }]),
        "blend",
        LAMP_WARM,
    )
    .unwrap();
    let dither = shot(
        "dither",
        &map,
        echo_style(ECHO_OPACITY),
        "dither",
        LAMP_WARM,
    )
    .unwrap();

    let (width, height) = (GHOST_WIDTH, GHOST_HEIGHT);
    let footprint = ghost_footprint(&opaque, &scene);
    let footprint_pixels = footprint.iter().filter(|inside| **inside).count();
    let (barrier, indices) = capture_ghost_controls::mover_triangles(&map, "vault_barrier", offset);
    let projected = camera.mask(&barrier, &indices);
    assert!(
        masked(&footprint, width)
            .all(|(x, y)| dilate(&projected, width, height, 1)[(y * width + x) as usize]),
        "the ghost draws only where the barrier's mapped pose projects"
    );

    // Tinted: the echo tint turns the full-opacity ghost blue; the floor
    // style's white tint and zero saturation leave it grey.
    let tinted = mean_blue_minus_red(&opaque, &footprint);
    let neutral = mean_blue_minus_red(&floor, &footprint);
    assert!(
        tinted > 12.0 && neutral.abs() < 4.0,
        "echo tints the ghost ({tinted}), the floor look stays grey ({neutral})"
    );

    // Blended, geometry behind still visible, at full membership: the frame
    // sits about the style's opacity of the way from the scene to the ghost.
    let fraction = blended_with_scene_behind(&blend, &scene, &opaque, &footprint)
        .unwrap_or_else(|error| panic!("blend: {error}"));
    assert!(
        blended_with_scene_behind(&scene, &scene, &opaque, &footprint).is_err(),
        "the ghosts-disabled control fails the blend check"
    );

    // Unlit: turning the lamp red changes the scene around the ghost but not
    // one ghost pixel.
    let relit_scene = pixels(width, height)
        .filter(|&(x, y)| {
            channel_delta(scene.get_pixel(x, y).0, scene_relit.get_pixel(x, y).0)
                >= GHOST_FOOTPRINT_DELTA
        })
        .count();
    assert!(
        relit_scene > 200,
        "the red lamp visibly relights the scene ({relit_scene} pixels)"
    );
    // One 8-bit step of slack: the bloom composite runs after the ghost pass
    // and sees the relit scene, so a few ghost pixels round differently.
    let changed_ghost = masked(&footprint, width)
        .filter(|&(x, y)| {
            channel_delta(opaque.get_pixel(x, y).0, opaque_relit.get_pixel(x, y).0) > 1
        })
        .count();
    assert_eq!(
        changed_ghost, 0,
        "a full-opacity ghost's pixels are identical under both light setups"
    );

    // No ghost shadow: outside the ghost, the blended frame is the
    // ghost-free one, the floor the alcove lamp reaches through the doorway
    // included.
    let near_ghost = dilate(&projected, width, height, 2);
    let lit_by_alcove: Vec<(u32, u32)> = pixels(width, height)
        .filter(|&(x, y)| {
            !near_ghost[(y * width + x) as usize]
                && channel_delta(scene.get_pixel(x, y).0, scene_relit.get_pixel(x, y).0)
                    >= GHOST_FOOTPRINT_DELTA
        })
        .collect();
    assert!(
        lit_by_alcove.len() > 100,
        "the alcove lamp reaches pixels outside the ghost ({})",
        lit_by_alcove.len()
    );
    let shadowed = pixels(width, height)
        .filter(|&(x, y)| {
            !near_ghost[(y * width + x) as usize]
                && channel_delta(blend.get_pixel(x, y).0, scene.get_pixel(x, y).0)
                    > GHOST_PIXEL_SLACK
        })
        .count();
    assert_eq!(shadowed, 0, "the ghost changes nothing outside itself");

    // Depth-tested: the part of the mapped barrier behind copy B's low cover
    // wall (its west face, Quake x = 112 past copy B's centre, y -64..0,
    // z 0..48) does not draw.
    let q = |x: f32, y: f32, z: f32| capture_ghost_controls::quake_point(x, y, z);
    let wall_x = GHOST_COPY_B_X + 112.0;
    let (wall, wall_indices) = capture_ghost_controls::quad([
        q(wall_x, -64.0, 0.0),
        q(wall_x, 0.0, 0.0),
        q(wall_x, 0.0, 48.0),
        q(wall_x, -64.0, 48.0),
    ]);
    let wall_mask = camera.mask(&wall, &wall_indices);
    let hidden: Vec<(u32, u32)> = masked(&projected, width)
        .filter(|&(x, y)| wall_mask[(y * width + x) as usize])
        .collect();
    assert!(
        hidden.len() > 100,
        "the cover wall hides part of the ghost ({} pixels)",
        hidden.len()
    );
    let drawn_through = hidden
        .iter()
        .filter(|&&(x, y)| {
            channel_delta(opaque.get_pixel(x, y).0, scene.get_pixel(x, y).0) > GHOST_PIXEL_SLACK
        })
        .count();
    assert_eq!(
        drawn_through, 0,
        "no ghost pixel draws over the nearer wall"
    );

    // Dither: unblended ghost and scene pixels interleave at the presented
    // opacity.
    let coverage = dithered_at_opacity(&dither, &scene, &opaque, &footprint, ECHO_OPACITY)
        .unwrap_or_else(|error| panic!("dither: {error}"));
    assert!(
        dithered_at_opacity(&scene, &scene, &opaque, &footprint, ECHO_OPACITY).is_err(),
        "the ghosts-disabled control fails the dither check"
    );
    assert!(
        dithered_at_opacity(&blend, &scene, &opaque, &footprint, ECHO_OPACITY).is_err(),
        "a blended ghost is not dithered"
    );
    eprintln!(
        "ghost capture: {footprint_pixels} footprint pixels, blend fraction {fraction}, \
         dither coverage {coverage}, tint B-R {tinted} vs floor {neutral}, \
         {} hidden by the wall, {} relit outside the ghost",
        hidden.len(),
        lit_by_alcove.len()
    );
}

/// How far the doubled barrier's copy sits behind the barrier, in Quake units
/// along the camera's view (+x): half its 16-unit thickness, so the copy's
/// front face lies inside the barrier.
const BARRIER_COPY_PUSH: f32 = 8.0;

/// `mask` shrunk by `radius` pixels, so a check inside it skips edge pixels.
fn erode(mask: &[bool], width: u32, height: u32, radius: i32) -> Vec<bool> {
    let outside: Vec<bool> = mask.iter().map(|inside| !inside).collect();
    dilate(&outside, width, height, radius)
        .into_iter()
        .map(|near_outside| !near_outside)
        .collect()
}

/// Pixels of `region` where `a` and `b` differ by more than the slack.
fn differing(a: &RgbaImage, b: &RgbaImage, region: &[(u32, u32)]) -> usize {
    region
        .iter()
        .filter(|&&(x, y)| {
            channel_delta(a.get_pixel(x, y).0, b.get_pixel(x, y).0) > GHOST_PIXEL_SLACK
        })
        .count()
}

// Ghost self-overlap (the owner playtest's teeth through closed lips): a ghost
// shows only its nearest surface. The barrier doubled by a retextured copy
// pushed inside it gives its ghost a farther front face behind the nearer one;
// where they overlap, the doubled ghost's capture matches the single
// barrier's, blended and dithered alike, rather than the far face blending in
// under the near one or a dithered far face drawing over it. The copy alone
// reads differently there, so each match can fail. And no pixel of the
// nearer face is lost: blended, each one the ghost visibly changes draws;
// dithered, each fully covered 4×4 tile keeps the screen door's share. The
// capture recorder runs the windowed frame's ghost depth seed and ghost pass.
#[test]
#[ignore = "requires a GPU adapter and a local prl-build bake; run with `cargo test -p postretro-engine --features capture --test capture_frame -- --ignored`"]
fn ghost_link_capture_draws_only_the_ghosts_nearest_surface_in_both_modes() {
    let workspace = workspace_root();
    let map_guard = compile_dev_map(&workspace, "ghost-links");
    let map = map_guard.to_path_buf();
    let push = capture_ghost_controls::quake_point(BARRIER_COPY_PUSH, 0.0, 0.0);
    let doubled = capture_ghost_controls::with_mover_doubled(&map, "vault_barrier", push);
    let copy_alone = capture_ghost_controls::with_mover_copy_alone(&map, "vault_barrier", push);
    let off = capture_ghost_controls::with_links_disarmed(&map);

    let loaded = postretro_level_loader::load_prl(&map.to_string_lossy()).expect("load fixture");
    let link = &loaded.ghost_links.links[0];
    assert!(
        link.enabled_on_spawn && link.ghost_tags == ["vault_barrier"],
        "echo_a, armed on spawn, ghosts the barrier"
    );
    assert_eq!(
        link.landmark_yaw, link.target_yaw,
        "the fixture's mapping is a pure translation"
    );
    let offset = glam::Vec3::from(link.target_origin) - glam::Vec3::from(link.landmark_origin);

    let temp = tempfile::tempdir().expect("create isolated capture directory");
    let camera = ghost_camera(GHOST_COPY_B_X);
    let styled_shot = |label: &str, map: &std::path::Path, styles, transparency| {
        capture_ghost_scene(
            &workspace,
            temp.path(),
            label,
            map,
            camera,
            styles,
            transparency,
            LAMP_WARM,
        )
    };
    let shot = |label: &str, map: &std::path::Path, transparency| {
        styled_shot(label, map, echo_style(ECHO_OPACITY), transparency)
    };
    let Some(single_blend) = shot("single-blend", &map, "blend") else {
        return;
    };
    let scene = shot("scene", &off, "blend").unwrap();
    let opaque = styled_shot("opaque", &map, echo_style(1.0), "blend").unwrap();
    let doubled_blend = shot("doubled-blend", &doubled, "blend").unwrap();
    let copy_blend = shot("copy-blend", &copy_alone, "blend").unwrap();
    let single_dither = shot("single-dither", &map, "dither").unwrap();
    let doubled_dither = shot("doubled-dither", &doubled, "dither").unwrap();
    let copy_dither = shot("copy-dither", &copy_alone, "dither").unwrap();

    // The copy's front face projects inside the barrier's: compare there, off
    // the edges and off the part the cover wall hides.
    let (width, height) = (GHOST_WIDTH, GHOST_HEIGHT);
    let (copy_triangles, copy_indices) =
        capture_ghost_controls::mover_triangles(&map, "vault_barrier", offset + push);
    let (barrier, indices) = capture_ghost_controls::mover_triangles(&map, "vault_barrier", offset);
    let copy_mask = erode(
        &camera.mask(&copy_triangles, &copy_indices),
        width,
        height,
        1,
    );
    let barrier_mask = camera.mask(&barrier, &indices);
    let q = |x: f32, y: f32, z: f32| capture_ghost_controls::quake_point(x, y, z);
    let wall_x = GHOST_COPY_B_X + 112.0;
    let (wall, wall_indices) = capture_ghost_controls::quad([
        q(wall_x, -64.0, 0.0),
        q(wall_x, 0.0, 0.0),
        q(wall_x, 0.0, 48.0),
        q(wall_x, -64.0, 48.0),
    ]);
    let wall_mask = camera.mask(&wall, &wall_indices);
    let overlap: Vec<(u32, u32)> = masked(&copy_mask, width)
        .filter(|&(x, y)| {
            let index = (y * width + x) as usize;
            barrier_mask[index] && !wall_mask[index]
        })
        .collect();
    assert!(
        overlap.len() > 500,
        "the copy's front face overlaps the barrier's ({} pixels)",
        overlap.len()
    );

    // Each check can fail: the farther surface alone reads differently from
    // the nearer one across the overlap, in both modes.
    for (mode, single, copy) in [
        ("blend", &single_blend, &copy_blend),
        ("dither", &single_dither, &copy_dither),
    ] {
        assert!(
            differing(copy, single, &overlap) * 4 > overlap.len(),
            "{mode}: the copy's face reads apart from the barrier's ({} of {} pixels)",
            differing(copy, single, &overlap),
            overlap.len()
        );
    }
    assert_eq!(
        differing(&doubled_blend, &single_blend, &overlap),
        0,
        "blend: the doubled ghost shows only its nearer face"
    );
    assert_eq!(
        differing(&doubled_dither, &single_dither, &overlap),
        0,
        "dither: the doubled ghost shows only its nearer face"
    );

    // Regression: an `Equal` test that is not exact loses kept pixels, the
    // same speckle in the single and doubled captures, which the matches
    // above cannot see. Across the overlap pixels the opaque ghost visibly
    // changes, every blended pixel draws, and every 4×4 tile the region fully
    // covers keeps exactly the screen door's share of its pixels.
    let footprint = ghost_footprint(&opaque, &scene);
    let visible: Vec<bool> = {
        let mut mask = vec![false; (width * height) as usize];
        for &(x, y) in &overlap {
            let index = (y * width + x) as usize;
            mask[index] = footprint[index];
        }
        mask
    };
    let visible_pixels: Vec<(u32, u32)> = masked(&visible, width).collect();
    assert!(
        visible_pixels.len() > 500,
        "the ghost visibly changes the overlap ({} pixels)",
        visible_pixels.len()
    );
    let drawn = |frame: &RgbaImage, x: u32, y: u32| {
        channel_delta(frame.get_pixel(x, y).0, scene.get_pixel(x, y).0) > GHOST_PIXEL_SLACK
    };
    let undrawn_blend = visible_pixels
        .iter()
        .filter(|&&(x, y)| !drawn(&single_blend, x, y))
        .count();
    assert_eq!(
        undrawn_blend, 0,
        "blend: every visible overlap pixel of the nearer face draws"
    );
    let tile_side = 4u32;
    let kept_per_tile = (postretro_render_cpu::ghost_instance::screen_door_coverage(ECHO_OPACITY)
        * postretro_render_cpu::ghost_instance::SCREEN_DOOR_PIXELS as f32)
        .round() as usize;
    let mut full_tiles = 0usize;
    for tile_y in 0..height / tile_side {
        for tile_x in 0..width / tile_side {
            let tile: Vec<(u32, u32)> = (0..tile_side)
                .flat_map(|dy| {
                    (0..tile_side).map(move |dx| (tile_x * tile_side + dx, tile_y * tile_side + dy))
                })
                .collect();
            if !tile.iter().all(|&(x, y)| visible[(y * width + x) as usize]) {
                continue;
            }
            full_tiles += 1;
            let kept = tile
                .iter()
                .filter(|&&(x, y)| drawn(&single_dither, x, y))
                .count();
            assert_eq!(
                kept,
                kept_per_tile,
                "dither: the tile at ({}, {}) keeps the screen door's share",
                tile_x * tile_side,
                tile_y * tile_side
            );
        }
    }
    assert!(
        full_tiles >= 16,
        "the overlap fully covers enough 4×4 tiles ({full_tiles})"
    );
    eprintln!(
        "ghost self-overlap capture: {} overlap pixels match the single barrier in both modes; \
         {} visible pixels all draw blended, {full_tiles} full tiles keep {kept_per_tile} of 16 \
         dithered",
        overlap.len(),
        visible_pixels.len()
    );
}
