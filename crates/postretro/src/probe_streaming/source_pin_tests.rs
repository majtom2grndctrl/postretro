//! Source pin: the probe residency code names no camera point, eye or
//! position type, so demand, ranking and eviction can read only cell-graph
//! facts and cell and face boxes (the IP rule for the probe sums and their
//! residency: `context/lib/rendering_pipeline.md` §7.3a, IP rules).

use std::path::Path;

/// Identifiers that would let policy read where the camera stands.
const FORBIDDEN: &[&str] = &[
    "Vec3",
    "glam",
    "eye",
    "Eye",
    "eye_position",
    "camera_position",
    "camera_pos",
    "CameraPose",
    "Camera",
    "position",
    "translation",
    "view_position",
    "frame_eye",
    "LocalEye",
];

/// Whether `name` is a test file the scan skips.
fn is_test_file(name: &str) -> bool {
    name.ends_with("_tests.rs")
        || name == "tests.rs"
        || name == "test_fixtures.rs"
        || name == "test_fixture.rs"
}

/// Every non-test `.rs` file directly in `dir`, as `dir/name` under `src`.
fn module_files(src: &Path, dir: &str) -> Vec<String> {
    std::fs::read_dir(src.join(dir))
        .expect("the module directory reads")
        .map(|entry| {
            let path = entry.expect("a directory entry").path();
            path.file_name().unwrap().to_string_lossy().into_owned()
        })
        .filter(|name| name.ends_with(".rs") && !is_test_file(name))
        .map(|name| format!("{dir}/{name}"))
        .collect()
}

// The controller, the session that feeds it frames and drains its
// plans, the level-streaming hook that drives it, and capture's preload that
// settles it name no camera point, eye or position type.
#[test]
fn probe_policy_source_names_no_camera_point_or_eye_type() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut checked = module_files(&src, "probe_streaming");
    checked.extend(module_files(&src, "session/probe_residency"));
    checked.extend(["session/level_streaming/probe.rs", "capture/probes.rs"].map(String::from));
    checked.sort();
    for name in &checked {
        let path = name
            .split('/')
            .fold(src.clone(), |path, part| path.join(part));
        let source = std::fs::read_to_string(&path).expect("a source file reads");
        for (line_number, line) in source.lines().enumerate() {
            let code = line.split("//").next().unwrap_or("");
            for word in code.split(|c: char| !(c.is_alphanumeric() || c == '_')) {
                assert!(
                    !FORBIDDEN.contains(&word),
                    "{name}:{}: `{word}` in probe policy code",
                    line_number + 1
                );
            }
        }
    }
    assert_eq!(
        checked,
        [
            "capture/probes.rs",
            "probe_streaming/controller.rs",
            "probe_streaming/demand.rs",
            "probe_streaming/drain.rs",
            "probe_streaming/mod.rs",
            "probe_streaming/plan_budget.rs",
            "probe_streaming/reads.rs",
            "probe_streaming/route.rs",
            "probe_streaming/tables.rs",
            "session/level_streaming/probe.rs",
            "session/probe_residency/level.rs",
            "session/probe_residency/mod.rs",
            "session/probe_residency/preload.rs",
            "session/probe_residency/renderer_drain.rs",
        ]
    );
}
