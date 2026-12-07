//! `postretro map changes` reads the map's version from the repository
//! that holds the map, wherever the tool runs from. A process test, since a
//! unit test cannot change the working directory safely.
//!
//! See: context/lib/testing_guide.md

use std::path::{Path, PathBuf};
use std::process::Command;

const BRUSH: &str = "( 0 0 0 ) ( 0 1 0 ) ( 0 0 1 ) wall 0 0 0 1 1\n\
( 16 0 0 ) ( 16 0 1 ) ( 16 1 0 ) wall 0 0 0 1 1\n\
( 0 0 0 ) ( 0 0 1 ) ( 1 0 0 ) wall 0 0 0 1 1\n\
( 0 16 0 ) ( 1 16 0 ) ( 0 16 1 ) wall 0 0 0 1 1\n\
( 0 0 0 ) ( 1 0 0 ) ( 0 1 0 ) wall 0 0 0 1 1\n\
( 0 0 16 ) ( 0 1 16 ) ( 1 0 16 ) wall 0 0 0 1 1\n";

fn map_text(light_x: u32) -> String {
    format!(
        "// entity 0\n{{\n\"classname\" \"worldspawn\"\n// brush 0\n{{\n{BRUSH}}}\n}}\n\
         // entity 1\n{{\n\"classname\" \"light\"\n\"origin\" \"{light_x} 4 4\"\n}}\n"
    )
}

/// Run git in `folder`, isolated from the machine's configuration.
fn git(folder: &Path, config: &Path, args: &[&str]) {
    let output = Command::new("git")
        .arg("-C")
        .arg(folder)
        .args([
            "-c",
            "user.name=test",
            "-c",
            "user.email=test@example.com",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .env("GIT_CONFIG_GLOBAL", config)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap_or_else(|error| panic!("this test needs `git` on PATH: {error}"));
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// A repository at `root` holding `files`, committed.
fn repository(root: &Path, config: &Path, files: &[(&str, &str)]) {
    std::fs::create_dir_all(root).expect("a folder");
    git(root, config, &["init", "-q"]);
    for (relative, text) in files {
        let path = root.join(relative);
        std::fs::create_dir_all(path.parent().expect("a parent")).expect("a folder");
        std::fs::write(path, text).expect("a file");
    }
    git(root, config, &["add", "-A"]);
    git(root, config, &["commit", "-q", "-m", "one"]);
}

fn changes(cwd: &Path, map: &Path, config: &Path) -> serde_json::Value {
    let output = Command::new(env!("CARGO_BIN_EXE_postretro"))
        .current_dir(cwd)
        .args(["map", "changes"])
        .arg(map)
        .arg("--json")
        .env("GIT_CONFIG_GLOBAL", config)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .output()
        .expect("the postretro binary runs");
    assert_eq!(
        output.status.code(),
        Some(0),
        "from {}: {}{}",
        cwd.display(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).expect("one JSON object")
}

/// Research pin R-4 (context/plans/done/E26--map-cli-read-surface/research.md).
#[test]
fn changes_reads_one_tracked_map_alike_from_four_working_directories() {
    let folder = tempfile::tempdir().expect("a temp dir");
    let config = folder.path().join("gitconfig");
    std::fs::write(&config, "").expect("an empty git config");
    let repo: PathBuf = folder.path().join("repo");
    repository(&repo, &config, &[("content/dev/maps/x.map", &map_text(4))]);
    // Another repository holding a different file at the same path, so a
    // lookup in the wrong repository reads the wrong blob.
    let other = folder.path().join("other");
    repository(
        &other,
        &config,
        &[("content/dev/maps/x.map", &map_text(900))],
    );
    let outside = folder.path().join("outside");
    std::fs::create_dir_all(&outside).expect("a folder");
    std::fs::write(repo.join("content/dev/maps/x.map"), map_text(40)).expect("an edit");

    let absolute = repo.join("content/dev/maps/x.map");
    let places: [(&Path, PathBuf); 4] = [
        (&repo, PathBuf::from("content/dev/maps/x.map")),
        (&repo.join("content/dev"), PathBuf::from("maps/x.map")),
        (&outside, absolute.clone()),
        (&other, absolute.clone()),
    ];
    for (cwd, map) in &places {
        let value = changes(cwd, map, &config);
        let regions = value["regions"].as_array().expect("regions");
        assert_eq!(regions.len(), 1, "from {}: {value}", cwd.display());
        let group = &regions[0];
        assert_eq!(
            group["added"],
            serde_json::json!([]),
            "from {}: {value}",
            cwd.display()
        );
        assert_eq!(
            group["removed"],
            serde_json::json!([]),
            "from {}: {value}",
            cwd.display()
        );
        let changed = group["changed"].as_array().expect("changed");
        assert_eq!(changed.len(), 1, "from {}: {value}", cwd.display());
        assert_eq!(
            changed[0]["old"],
            "light@4,4,4",
            "from {}: {value}",
            cwd.display()
        );
        assert_eq!(changed[0]["new"], "light@40,4,4");
    }
}

/// A 64-unit Standard-format box at `shift` along x, textured
/// `metal/crate`, each face's offsets as given in the order -x, -y, -z, +z,
/// +y, +x.
fn crate_box(shift: i32, offsets: [[i32; 2]; 6]) -> String {
    let (low, high) = (shift, shift + 64);
    let points = [
        format!("( {low} 0 0 ) ( {low} 1 0 ) ( {low} 0 1 )"),
        format!("( {low} 0 0 ) ( {low} 0 1 ) ( {} 0 0 )", low + 1),
        format!("( {low} 0 0 ) ( {} 0 0 ) ( {low} 1 0 )", low + 1),
        format!("( {high} 64 64 ) ( {high} 65 64 ) ( {} 64 64 )", high + 1),
        format!("( {high} 64 64 ) ( {} 64 64 ) ( {high} 64 65 )", high + 1),
        format!("( {high} 64 64 ) ( {high} 64 65 ) ( {high} 65 64 )"),
    ];
    let mut faces = String::new();
    for (plane, [u, v]) in points.iter().zip(offsets) {
        faces.push_str(&format!("{plane} metal/crate {u} {v} 0 1 1\n"));
    }
    format!("// entity 0\n{{\n\"classname\" \"worldspawn\"\n// brush 0\n{{\n{faces}}}\n}}\n")
}

/// A 64×64 PNG at `path`.
fn write_png(path: &Path) {
    std::fs::create_dir_all(path.parent().expect("a parent")).expect("a folder");
    let file = std::fs::File::create(path).expect("a png");
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), 64, 64);
    encoder.set_color(png::ColorType::Grayscale);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .expect("a header")
        .write_image_data(&[0; 64 * 64])
        .expect("pixels");
}

// Regression: texture sizes came from the map path as typed, so `changes
// x.map` run inside `maps/` found no textures, sized every face as one texel,
// and missed a whole-texel realignment during a locked move.
#[test]
fn changes_sizes_textures_from_the_map_folder_from_every_working_directory() {
    let folder = tempfile::tempdir().expect("a temp dir");
    let config = folder.path().join("gitconfig");
    std::fs::write(&config, "").expect("an empty git config");
    let repo: PathBuf = folder.path().join("repo");
    repository(
        &repo,
        &config,
        &[("mod/maps/x.map", &crate_box(0, [[0, 0]; 6]))],
    );
    write_png(&repo.join("mod/textures/metal/crate.png"));
    // Texture lock's offsets for a +100 move on a 64-texel texture: the
    // faces whose u axis is x shift by -100, wrapped to -36. The top face's
    // u offset is one texel off that: congruent at size 1, not at size 64.
    let mut offsets = [[0, 0], [-36, 0], [-36, 0], [-36, 0], [-36, 0], [0, 0]];
    offsets[3][0] = -35;
    std::fs::write(repo.join("mod/maps/x.map"), crate_box(100, offsets)).expect("an edit");

    let places: [(PathBuf, &str); 3] = [
        (repo.clone(), "mod/maps/x.map"),
        (repo.join("mod"), "maps/x.map"),
        (repo.join("mod/maps"), "x.map"),
    ];
    for (cwd, map) in &places {
        let value = changes(cwd, Path::new(map), &config);
        let changed = &value["regions"][0]["changed"];
        assert_eq!(
            changed.as_array().map(Vec::len),
            Some(1),
            "from {}: {value}",
            cwd.display()
        );
        let brush = &changed[0];
        assert_eq!(brush["moved"]["to"], "brush[100,0,0..164,64,64]", "{value}");
        assert_eq!(
            brush["faces_retextured"],
            serde_json::json!(["brush[100,0,0..164,64,64]:+z"]),
            "from {}: {value}",
            cwd.display()
        );
    }
}
