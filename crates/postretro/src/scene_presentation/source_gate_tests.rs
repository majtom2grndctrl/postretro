// The source gate that keeps one copy of the scene presentation step: every
// per-frame collector is called here or by static capture, nowhere else.
// See: context/lib/testing_guide.md · context/lib/rendering_pipeline.md §1

use std::path::{Path, PathBuf};

/// What a per-frame caller writes, whitespace removed: each collector's own
/// call, and the renderer hand-over a second caller could not do without,
/// whatever it names its collector.
const CALLS: &[&str] = &[
    // Emitters and particles.
    "emitter_bridge.update(",
    ".update_attached(",
    "particle_sim::tick_in(",
    ".collect_views_at_tick(",
    ".set_planar_particle_draws(",
    // Model glows.
    "GlowStage{",
    "model_glow.finish_presentation(",
    // Lights, fog and emissive volumes.
    "light_bridge.update(",
    ".upload_light_bridge_snapshot(",
    "fog_volume_bridge.tick(",
    ".update_volumes(",
    ".update_points(",
    ".upload_fog_volumes(",
    ".upload_fog_points(",
    "emissive_volume_bridge.update(",
    ".upload_emissive_volume_table(",
    // The sky's controls.
    "sky_controls.present(",
    ".draw_sky_controls(",
    // Meshes and ghosts.
    "mesh_render.collect_with_mirror(",
    ".collect_viewmodel(",
    ".set_mesh_draws(",
    "fade_poses.end_collection(",
    ".ghost_render.judge(",
    ".ghost_render.collect(",
    ".set_ghost_mesh_draws(",
    "billboard_ghost_render.judge(",
    "billboard_ghost_render.collect(",
    ".set_billboard_ghost_draws(",
    // Movers, mover ghosts and fluid surfaces.
    ".hand_over_mover_travel(",
    ".collect_with_mirror(",
    ".set_kinematic_mover_draws(",
    "mover_ghost_render.judge(",
    "mover_ghost_render.collect(",
    ".set_kinematic_ghost_draws(",
    "collect_fluid_surface_draws(",
    ".set_fluid_surface_draws(",
];

/// Where the calls may be: this module, and static capture's own path.
const CALLERS: &[&str] = &["scene_presentation/", "capture/"];

/// Calls admitted elsewhere, each pinned to its file and count. A frame that
/// draws no world never reaches the step, yet still hands over mover travel so
/// the renderer holds no stale state.
const ADMITTED: &[(&str, &str, usize)] =
    &[("app/world_less_frame.rs", ".hand_over_mover_travel(", 1)];

/// The step has one copy: no collector it runs has a per-frame caller outside
/// it and static capture, in any file of the crate.
#[test]
fn collectors_have_one_per_frame_caller() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    rust_files(&root, &mut files);
    let mut step = String::new();
    let mut stray = Vec::new();
    for path in files {
        let name = display(&path, &root);
        let source = std::fs::read_to_string(&path).expect("a source file reads");
        if name.starts_with(CALLERS[0]) && !is_test_file(&name) {
            step.push_str(&code_only(&source));
        }
        stray.extend(stray_calls(&name, &source));
    }
    assert!(
        stray.is_empty(),
        "presented through `scene_presentation` instead: {stray:#?}"
    );
    // A needle that matches no real call guards nothing.
    for call in CALLS {
        assert!(step.contains(call), "`{call}` names a call of the step");
    }
    for (file, call, count) in ADMITTED {
        let source = std::fs::read_to_string(root.join(file)).expect("an admitted file reads");
        assert_eq!(calls(&source, call), *count, "{file}: `{call}`");
    }
}

/// The gate on made-up text: a new file's call fails however rustfmt breaks
/// it, while comments, tests, a collector's own forwarding and static capture
/// pass.
#[test]
fn the_gate_flags_a_call_in_a_new_file() {
    let call = "fn frame(state: &mut S) {\n    state\n        .light_bridge\n        .update(&mut r);\n}\n";
    assert_eq!(
        stray_calls("brand_new.rs", call),
        [("brand_new.rs".to_owned(), "light_bridge.update(")]
    );
    assert!(stray_calls("capture/brand_new.rs", call).is_empty());
    assert!(stray_calls("brand_new_tests.rs", call).is_empty());
    let test_module = format!("#[cfg(test)]\nmod tests {{\n    {call}}}\n");
    assert!(stray_calls("brand_new.rs", &test_module).is_empty());
    assert!(!stray_calls("brand_new.rs", &format!("{test_module}{call}")).is_empty());

    assert!(stray_calls("a.rs", "// light_bridge.update(\n").is_empty());
    assert!(stray_calls("a.rs", "self.collect_with_mirror(registry)").is_empty());
    assert!(!stray_calls("a.rs", "self.movers.collect_with_mirror(registry)").is_empty());
    let twice = "a.hand_over_mover_travel(r); b.hand_over_mover_travel(r);";
    assert!(!stray_calls("app/world_less_frame.rs", twice).is_empty());
}

/// Every call in `source` that its file, named from the crate's `src`, may not
/// make.
fn stray_calls(name: &str, source: &str) -> Vec<(String, &'static str)> {
    if is_test_file(name) || CALLERS.iter().any(|caller| name.starts_with(caller)) {
        return Vec::new();
    }
    CALLS
        .iter()
        .filter(|call| {
            let admitted = ADMITTED
                .iter()
                .find(|(file, admitted, _)| *file == name && admitted == *call)
                .map_or(0, |(_, _, count)| *count);
            calls(source, call) > admitted
        })
        .map(|call| (name.to_owned(), *call))
        .collect()
}

/// How often production code in `source` makes `call`. A method called on
/// `self` is a collector's own forwarding, not a caller.
fn calls(source: &str, call: &str) -> usize {
    let code = code_only(source);
    code.match_indices(call)
        .filter(|(at, _)| {
            let own = code[..*at].strip_suffix("self").is_some_and(|before| {
                !before.ends_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
            });
            !(call.starts_with('.') && own)
        })
        .count()
}

/// `source` without line comments, `#[cfg(test)]` items or whitespace.
fn code_only(source: &str) -> String {
    let mut out = String::new();
    let mut lines = source
        .lines()
        .map(|line| line.split("//").next().unwrap_or("").trim_end());
    while let Some(line) = lines.next() {
        let item = line.trim_start();
        if item.starts_with("#[cfg(test)]") || item.starts_with("#[cfg(all(test") {
            // The item ends at the first line of its own indent that closes it.
            let indent = &line[..line.len() - item.len()];
            lines.by_ref().find(|line| {
                line.strip_prefix(indent).is_some_and(|line| {
                    !line.starts_with(char::is_whitespace) && line.ends_with([';', ',', '}'])
                })
            });
            continue;
        }
        out.extend(line.split_whitespace());
    }
    out
}

/// Whether `name`, a path from the crate's `src`, holds only tests, their
/// fixtures or a test-run measurement.
fn is_test_file(name: &str) -> bool {
    name.trim_end_matches(".rs").split('/').any(|part| {
        ["tests", "_cost_measurement"]
            .iter()
            .any(|end| part.ends_with(end))
            || part.contains("fixture")
            || part.contains("test_support")
    })
}

fn rust_files(path: &Path, out: &mut Vec<PathBuf>) {
    if path.is_dir() {
        for entry in std::fs::read_dir(path).expect("a directory reads") {
            rust_files(&entry.expect("a directory entry").path(), out);
        }
    } else if path.extension().is_some_and(|ext| ext == "rs") {
        out.push(path.to_path_buf());
    }
}

/// `path` relative to `root`, components joined by `/`.
fn display(path: &Path, root: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .components()
        .map(|component| component.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/")
}
