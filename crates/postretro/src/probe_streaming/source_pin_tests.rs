//! Source pin (AC 28, ip-check invariants 3–5): the controller's policy code
//! names no camera point, eye or position type, so demand, ranking and
//! eviction can read only cell-graph facts and cell and face boxes.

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

#[test]
fn probe_policy_source_names_no_camera_point_or_eye_type() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/probe_streaming");
    let mut checked = Vec::new();
    for entry in std::fs::read_dir(&dir).expect("the module directory reads") {
        let path = entry.expect("a directory entry").path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if name.ends_with("_tests.rs") || name == "test_fixtures.rs" {
            continue;
        }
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
        checked.push(name);
    }
    checked.sort();
    assert_eq!(
        checked,
        [
            "controller.rs",
            "demand.rs",
            "drain.rs",
            "mod.rs",
            "mode.rs",
            "reads.rs",
            "route.rs",
            "tables.rs"
        ]
    );
}
