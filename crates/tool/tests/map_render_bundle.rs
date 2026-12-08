//! `postretro map render` draws from the game config embedded at build
//! time, so a binary with no `sdk/` beside it draws what a checkout build
//! draws. A process test, since it runs a copy of the built binary from a
//! folder of its own. The SDK-bundle half runs during preflight.
//!
//! See: context/lib/testing_guide.md

use std::path::Path;
use std::process::Command;

const MAP: &str = "// entity 0\n{\n\"classname\" \"worldspawn\"\n// brush 0\n{\n\
( 0 0 0 ) ( 0 1 0 ) ( 0 0 1 ) wall 0 0 0 1 1\n\
( 64 0 0 ) ( 64 0 1 ) ( 64 1 0 ) wall 0 0 0 1 1\n\
( 0 0 0 ) ( 0 0 1 ) ( 1 0 0 ) wall 0 0 0 1 1\n\
( 0 64 0 ) ( 1 64 0 ) ( 0 64 1 ) wall 0 0 0 1 1\n\
( 0 0 0 ) ( 1 0 0 ) ( 0 1 0 ) wall 0 0 0 1 1\n\
( 0 0 64 ) ( 0 1 64 ) ( 1 0 64 ) wall 0 0 0 1 1\n\
}\n}\n\
// entity 1\n{\n\"classname\" \"fog_volume\"\n// brush 0\n{\n\
( 100 0 0 ) ( 100 1 0 ) ( 100 0 1 ) fog 0 0 0 1 1\n\
( 164 0 0 ) ( 164 0 1 ) ( 164 1 0 ) fog 0 0 0 1 1\n\
( 100 0 0 ) ( 100 0 1 ) ( 101 0 0 ) fog 0 0 0 1 1\n\
( 100 64 0 ) ( 101 64 0 ) ( 100 64 1 ) fog 0 0 0 1 1\n\
( 100 0 0 ) ( 101 0 0 ) ( 100 1 0 ) fog 0 0 0 1 1\n\
( 100 0 64 ) ( 100 1 64 ) ( 101 0 64 ) fog 0 0 0 1 1\n\
}\n}\n";

/// Render the map with `binary`, returning the JSON report and the image.
fn render(binary: &Path, map: &Path, image: &Path) -> (serde_json::Value, Vec<u8>) {
    let output = Command::new(binary)
        .args(["map", "render"])
        .arg(map)
        .args([
            "bounds:-1,-1,-1..165,65,65",
            "--plan",
            "32",
            "--marks",
            "-o",
        ])
        .arg(image)
        .arg("--json")
        .output()
        .expect("the postretro binary runs");
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}: {}{}",
        binary.display(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let report = serde_json::from_slice(&output.stdout).expect("one JSON object");
    (
        report,
        std::fs::read(image).expect("render wrote its image"),
    )
}

#[test]
fn render_from_a_binary_without_sdk_matches_a_checkout_build() {
    let folder = tempfile::tempdir().expect("a temp dir");
    let built = Path::new(env!("CARGO_BIN_EXE_postretro"));
    let alone = folder.path().join("bin");
    std::fs::create_dir_all(&alone).expect("a folder");
    let copied = alone.join(built.file_name().expect("a file name"));
    std::fs::copy(built, &copied).expect("the binary copies");
    assert!(!alone.join("sdk").exists() && !folder.path().join("sdk").exists());
    let map = folder.path().join("fog.map");
    std::fs::write(&map, MAP).expect("a map");

    for extension in ["svg", "png"] {
        let (checkout, checkout_image) = render(
            built,
            &map,
            &folder.path().join(format!("checkout.{extension}")),
        );
        let (bundle, bundle_image) = render(
            &copied,
            &map,
            &folder.path().join(format!("alone.{extension}")),
        );
        assert!(checkout_image == bundle_image, "{extension} bytes differ");
        // The world brush fills; the fog volume outlines.
        for report in [&checkout, &bundle] {
            assert_eq!(report["filled"], 1, "{report}");
            assert_eq!(report["outlined"], 1, "{report}");
        }
    }
    let svg = std::fs::read_to_string(folder.path().join("alone.svg")).expect("an SVG");
    let fog = svg
        .lines()
        .find(|line| line.starts_with("<polygon") && line.contains("fill=\"none\""))
        .expect("an outlined polygon");
    assert!(
        fog.contains("stroke=\"#2070d0\""),
        "see-through outline: {fog}"
    );
    assert!(
        svg.contains(">1</text>") && svg.contains(">2</text>"),
        "{svg}"
    );
    // The world brush and the fog volume, numbered in file order.
    let (report, _) = render(&copied, &map, &folder.path().join("marks.png"));
    let marked: Vec<(u64, &str)> = report["objects"]
        .as_array()
        .expect("an object list")
        .iter()
        .map(|object| {
            (
                object["mark"]
                    .as_u64()
                    .expect("every drawn object is marked"),
                object["descriptor"].as_str().expect("a descriptor"),
            )
        })
        .collect();
    assert_eq!(
        marked,
        [
            (1, "brush[0,0,0..64,64,64]"),
            (2, "fog_volume[100,0,0..164,64,64]")
        ]
    );
}
