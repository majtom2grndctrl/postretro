//! `changes`: the working map against a git revision, grouped by region.
//!
//! See: context/lib/testing_guide.md

use std::ffi::OsString;
use std::path::PathBuf;
use std::process::Command;

use crate::map::output::Output;
use crate::map::query::diff::tests::fixtures::{
    NO_OFFSETS, cube, ent, layer, light, map, textured_box, ws,
};

fn run(args: &[&str]) -> Output {
    crate::map::execute(args.iter().map(OsString::from).collect())
}

/// A repository in a temp folder, its git isolated from the machine's.
struct Repository {
    folder: tempfile::TempDir,
    config: PathBuf,
}

impl Repository {
    fn new() -> Self {
        let folder = tempfile::tempdir().expect("a temp dir");
        let config = folder.path().join("gitconfig");
        std::fs::write(&config, "").expect("an empty git config");
        let repository = Self { folder, config };
        repository.git(&["init", "-q", "work"]);
        repository
    }

    fn root(&self) -> PathBuf {
        self.folder.path().join("work")
    }

    fn git(&self, args: &[&str]) {
        let output = Command::new("git")
            .arg("-C")
            .arg(
                self.folder
                    .path()
                    .join(if args[0] == "init" { "" } else { "work" }),
            )
            .args([
                "-c",
                "user.name=test",
                "-c",
                "user.email=test@example.com",
                "-c",
                "commit.gpgsign=false",
            ])
            .args(args)
            .env("GIT_CONFIG_GLOBAL", &self.config)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .output()
            .unwrap_or_else(|error| panic!("these tests need `git` on PATH: {error}"));
        assert!(
            output.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    fn write(&self, relative: &str, text: &str) -> String {
        let path = self.root().join(relative);
        std::fs::create_dir_all(path.parent().expect("a parent")).expect("a folder");
        std::fs::write(&path, text).expect("a file writes");
        path.display().to_string()
    }

    fn commit(&self, message: &str) {
        self.git(&["add", "-A"]);
        self.git(&["commit", "-q", "-m", message]);
    }
}

/// Per region group: its key (`none` for no region) and the entries, as
/// `~ old -> new`, `- old`, `+ new`.
fn grouped(output: &Output) -> Vec<(String, Vec<String>)> {
    assert_eq!(output.code, 0, "{output:?}");
    let value: serde_json::Value = serde_json::from_str(&output.stdout).expect("one JSON object");
    value["regions"]
        .as_array()
        .expect("regions")
        .iter()
        .map(|group| {
            let key = group["region"].as_str().unwrap_or("none").to_string();
            let text = |entry: &serde_json::Value, side: &str| {
                entry[side].as_str().unwrap_or_default().to_string()
            };
            let mut lines = Vec::new();
            for entry in group["changed"].as_array().expect("changed") {
                lines.push(format!(
                    "~ {} -> {}",
                    text(entry, "old"),
                    text(entry, "new")
                ));
            }
            for entry in group["removed"].as_array().expect("removed") {
                lines.push(format!("- {}", text(entry, "old")));
            }
            for entry in group["added"].as_array().expect("added") {
                lines.push(format!("+ {}", text(entry, "new")));
            }
            (key, lines)
        })
        .collect()
}

fn region(name: Option<&str>, min: [f64; 3], max: [f64; 3]) -> String {
    let mut keys = vec![("classname", "map_region")];
    if let Some(name) = name {
        keys.push(("name", name));
    }
    ent(&keys, &[crate::map::test_maps::plain(min, max)])
}

#[test]
fn changes_defaults_to_head_and_untracked_reports_all_added() {
    let repository = Repository::new();
    let file = repository.write(
        "maps/x.map",
        &map(&[ws(&[cube([0.0; 3], 16.0)]), light([4.0; 3], &[])]),
    );
    repository.commit("one");
    repository.write(
        "maps/x.map",
        &map(&[ws(&[cube([0.0; 3], 16.0)]), light([40.0, 4.0, 4.0], &[])]),
    );
    assert_eq!(
        grouped(&run(&["changes", &file, "--json"])),
        [(
            "none".to_string(),
            vec!["~ light@4,4,4 -> light@40,4,4".to_string()]
        )]
    );
    let fresh = repository.write(
        "maps/new.map",
        &map(&[ws(&[cube([0.0; 3], 16.0)]), light([4.0; 3], &[])]),
    );
    assert_eq!(
        grouped(&run(&["changes", &fresh, "--json"])),
        [(
            "none".to_string(),
            vec![
                "+ worldspawn".to_string(),
                "+ layer#default".to_string(),
                "+ brush[0,0,0..16,16,16]".to_string(),
                "+ light@4,4,4".to_string(),
            ]
        )]
    );
}

#[test]
fn changes_exit_two_on_bad_revision_or_no_work_tree() {
    let repository = Repository::new();
    let file = repository.write("maps/x.map", &map(&[ws(&[])]));
    repository.commit("one");
    assert_eq!(run(&["changes", &file, "--since", "no-such-rev"]).code, 2);
    assert_eq!(run(&["changes", &file, "--since", "--all"]).code, 2);
    let outside = tempfile::tempdir().expect("a temp dir");
    let lone = outside.path().join("x.map");
    std::fs::write(&lone, map(&[ws(&[])])).expect("a map");
    let refused = run(&["changes", &lone.display().to_string(), "--json"]);
    assert_eq!(refused.code, 2);
    let value: serde_json::Value = serde_json::from_str(&refused.stdout).expect("one JSON object");
    assert_eq!(value["error"]["kind"], "input");
}

#[test]
fn changes_groups_removed_by_old_regions_others_by_new() {
    let repository = Repository::new();
    let regions = [
        region(Some("hall"), [0.0; 3], [100.0; 3]),
        region(Some("yard"), [200.0, 0.0, 0.0], [300.0, 100.0, 100.0]),
        region(Some("porch"), [50.0, 0.0, 0.0], [250.0, 100.0, 100.0]),
    ];
    let build = |lights: Vec<String>| {
        let mut entities = vec![ws(&[])];
        entities.extend(regions.iter().cloned());
        entities.extend(lights);
        map(&entities)
    };
    let file = repository.write(
        "maps/x.map",
        &build(vec![
            light([10.0; 3], &[("label", "gone")]),
            light([20.0; 3], &[("label", "walker"), ("_color", "1 0 0")]),
            light(
                [75.0, 10.0, 10.0],
                &[("label", "between"), ("_color", "1 0 0")],
            ),
        ]),
    );
    repository.commit("one");
    repository.write(
        "maps/x.map",
        &build(vec![
            light(
                [280.0, 10.0, 10.0],
                &[("label", "walker"), ("_color", "1 0 0")],
            ),
            light(
                [75.0, 10.0, 10.0],
                &[("label", "between"), ("_color", "0 1 0")],
            ),
        ]),
    );
    assert_eq!(
        grouped(&run(&["changes", &file, "--json"])),
        [
            (
                "region:hall".to_string(),
                vec![
                    "~ label:walker -> label:walker".to_string(),
                    "~ label:between -> label:between".to_string(),
                    "- label:gone".to_string()
                ]
            ),
            (
                "region:yard".to_string(),
                vec!["~ label:walker -> label:walker".to_string()]
            ),
            (
                "region:porch".to_string(),
                vec!["~ label:between -> label:between".to_string()]
            ),
        ]
    );
}

#[test]
fn pin_r37_unnamed_region_in_changes() {
    let repository = Repository::new();
    let u = region(None, [0.0; 3], [100.0; 3]);
    let file = repository.write(
        "maps/x.map",
        &map(&[ws(&[]), u.clone(), light([10.0; 3], &[("label", "lamp")])]),
    );
    repository.commit("one");
    repository.write(
        "maps/x.map",
        &map(&[
            ws(&[]),
            u,
            light([500.0, 10.0, 10.0], &[("label", "lamp")]),
            ent(&[("classname", "prop_mesh"), ("origin", "20 20 20")], &[]),
        ]),
    );
    assert_eq!(
        grouped(&run(&["changes", &file, "--json"])),
        [
            (
                "map_region[0,0,0..100,100,100]".to_string(),
                vec![
                    "~ label:lamp -> label:lamp".to_string(),
                    "+ prop_mesh@20,20,20".to_string()
                ]
            ),
            (
                "none".to_string(),
                vec!["~ label:lamp -> label:lamp".to_string()]
            ),
        ]
    );
}

#[test]
fn pin_r78_a_renamed_group_in_changes() {
    let repository = Repository::new();
    let build = |name: &str| {
        map(&[
            ws(&[]),
            region(Some("hall"), [0.0; 3], [100.0; 3]),
            crate::map::query::diff::tests::fixtures::group(
                "9",
                name,
                &[],
                &[cube([10.0; 3], 8.0)],
            ),
        ])
    };
    let file = repository.write("maps/x.map", &build("crate"));
    repository.commit("one");
    repository.write("maps/x.map", &build("lamp"));
    assert_eq!(
        grouped(&run(&["changes", &file, "--json"])),
        [("none".to_string(), vec!["~ group#9 -> group#9".to_string()])]
    );
}

#[test]
fn pin_r90_a_volume_resized_across_regions() {
    let repository = Repository::new();
    let build = |far: f64| {
        map(&[
            ws(&[]),
            region(Some("hall"), [0.0; 3], [100.0; 3]),
            region(Some("yard"), [200.0, 0.0, 0.0], [300.0, 100.0, 100.0]),
            ent(
                &[("classname", "trigger_volume")],
                &[crate::map::test_maps::plain(
                    [60.0, 10.0, 10.0],
                    [far, 30.0, 30.0],
                )],
            ),
        ])
    };
    let file = repository.write("maps/x.map", &build(90.0));
    repository.commit("one");
    repository.write("maps/x.map", &build(250.0));
    let groups = grouped(&run(&["changes", &file, "--json"]));
    let hall = &groups
        .iter()
        .find(|(key, _)| key == "region:hall")
        .expect("hall")
        .1;
    let yard = &groups
        .iter()
        .find(|(key, _)| key == "region:yard")
        .expect("yard")
        .1;
    assert!(
        hall.iter()
            .any(|line| line.starts_with("~ trigger_volume[")),
        "{hall:?}"
    );
    assert!(
        yard.iter()
            .any(|line| line.starts_with("~ trigger_volume[")),
        "{yard:?}"
    );
    assert!(
        hall.contains(&"- brush[60,10,10..90,30,30]".to_string()),
        "{hall:?}"
    );
    assert!(
        yard.contains(&"+ brush[60,10,10..250,30,30]".to_string()),
        "{yard:?}"
    );
}

#[test]
fn pin_r99_a_region_resized_around_untouched_objects() {
    let repository = Repository::new();
    let build = |far: f64| {
        map(&[
            ws(&[cube([60.0, 10.0, 10.0], 8.0)]),
            region(Some("hall"), [0.0; 3], [far, 100.0, 100.0]),
            light([10.0; 3], &[]),
        ])
    };
    let file = repository.write("maps/x.map", &build(100.0));
    repository.commit("one");
    repository.write(
        "maps/x.map",
        &build(50.0)
            .replace("\"origin\" \"10 10 10\"", "\"origin\" \"80 10 10\"")
            .replace("80 10 10", "10 10 10"),
    );
    let lines: Vec<String> = grouped(&run(&["changes", &file, "--json"]))
        .into_iter()
        .flat_map(|(_, lines)| lines)
        .collect();
    assert!(
        lines.iter().any(|line| line.starts_with("~ region:hall")),
        "{lines:?}"
    );
    assert!(
        lines
            .iter()
            .any(|line| line.starts_with("- brush[0,0,0..100")),
        "{lines:?}"
    );
    assert!(
        lines
            .iter()
            .any(|line| line.starts_with("+ brush[0,0,0..50")),
        "{lines:?}"
    );
    assert!(
        !lines
            .iter()
            .any(|line| line.contains("light@") || line.contains("brush[60")),
        "{lines:?}"
    );
}

#[test]
fn pin_r102_texture_sizes_under_changes() {
    let repository = Repository::new();
    let texture = repository.root().join("mod/textures/metal/plate.png");
    std::fs::create_dir_all(texture.parent().expect("a folder")).expect("a folder");
    let mut encoder = png::Encoder::new(
        std::io::BufWriter::new(std::fs::File::create(&texture).expect("a png")),
        64,
        64,
    );
    encoder.set_color(png::ColorType::Grayscale);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .expect("a header")
        .write_image_data(&[0; 64 * 64])
        .expect("pixels");
    let moved = |shift: f64, offsets: [[f64; 2]; 6]| {
        map(&[ws(&[textured_box(
            [shift, 0.0, 0.0],
            [shift + 64.0, 64.0, 64.0],
            "metal/plate",
            offsets,
            1.0,
            false,
        )])])
    };
    let file = repository.write("mod/maps/x.map", &moved(0.0, NO_OFFSETS));
    repository.commit("one");
    let lock = crate::map::query::diff::tests::fixtures::locked_offsets(
        [100.0, 0.0, 0.0],
        [64.0, 64.0],
        1.0,
        false,
    );
    let mut b2 = lock;
    b2[3][0] = 29.0;
    let value = |text: String| -> serde_json::Value {
        repository.write("mod/maps/x.map", &text);
        let output = run(&["changes", &file, "--json"]);
        serde_json::from_str::<serde_json::Value>(&output.stdout).expect("JSON")["regions"][0]["changed"][0].clone()
    };
    let retextured = value(moved(100.0, b2));
    assert!(retextured.get("faces_retextured").is_some(), "{retextured}");
    let locked = value(moved(100.0, lock));
    assert!(
        locked.get("moved").is_some() && locked.get("faces_retextured").is_none(),
        "{locked}"
    );
}

#[test]
fn pin_r53_changes_on_containers_trenchbroom_drops() {
    use crate::map::query::diff::tests::fixtures::group;
    let repository = Repository::new();
    let a = map(&[
        ws(&[]),
        group("3", "", &[], &[cube([0.0; 3], 8.0)]),
        light([4.0; 3], &[("_tb_group", "3")]),
        group("0", "zero", &[], &[cube([20.0; 3], 8.0)]),
        layer("4", "  ", &[cube([40.0; 3], 8.0)]),
    ]);
    let file = repository.write("maps/x.map", &a);
    repository.commit("one");
    repository.write(
        "maps/x.map",
        &map(&[
            ws(&[
                cube([0.0; 3], 8.0),
                cube([20.0; 3], 8.0),
                cube([40.0; 3], 8.0),
            ]),
            light([4.0; 3], &[]),
        ]),
    );
    let output = run(&["changes", &file, "--json"]);
    let value: serde_json::Value = serde_json::from_str(&output.stdout).expect("JSON");
    assert_eq!(value["regions"], serde_json::json!([]));
    assert_eq!(value["warnings"], serde_json::json!([]));
}
