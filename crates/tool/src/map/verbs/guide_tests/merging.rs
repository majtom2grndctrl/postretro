//! The guide's commands on merging branches, over a merge git stopped.
//!
//! See: context/lib/build_pipeline.md §Merge

use super::prefabs::told;
use super::{Project, guide_commands, guide_path, words};
use crate::map::git::tests::bench::{Bench, Way};
use crate::map::query::diff::tests::fixtures::{cube, ent, light, map, ws};

const CRYPT: &str = "maps/crypt.map";

/// A door of this speed, and a lamp where asked.
fn crypt(speed: &str, lamp: bool) -> String {
    let door = [
        ("classname", "kinematic_mover"),
        ("name", "crypt_door"),
        ("speed", speed),
    ];
    let mut entities = vec![
        ws(&[cube([0.0; 3], 64.0)]),
        ent(&door, &[cube([128.0, 0.0, 0.0], 64.0)]),
    ];
    if lamp {
        let keys = [("light", "200"), ("_falloff_range", "256")];
        entities.push(light([96.0, 32.0, 96.0], &keys));
    }
    map(&entities)
}

/// Have git stop over `file` of `project`, a path in the mod's folder, its
/// repository that folder.
pub(super) fn stop(project: &Project, file: &str, versions: [&str; 3]) {
    let bench = Bench::new();
    bench.stop(Way::Merge, file, versions);
    copy(&bench.root(), &project.mod_root());
}

/// The merge the guide's commands finish, and the three versions it takes
/// out of git.
pub(super) fn stop_over_the_crypt(project: &Project) {
    let versions = [crypt("64", false), crypt("48", false), crypt("96", true)];
    stop(project, CRYPT, versions.each_ref().map(String::as_str));
    for (side, text) in ["base", "ours", "theirs"].iter().zip(versions) {
        let path = project.mod_root().join("..").join(side).join(CRYPT);
        std::fs::create_dir_all(path.parent().expect("a folder")).expect("folders");
        // The bad merge the guide mends kept `ours`, and had no conflict.
        let text = if *side == "ours" {
            crypt("64", false)
        } else {
            text
        };
        std::fs::write(path, text).expect("a file writes");
    }
}

fn copy(from: &std::path::Path, to: &std::path::Path) {
    std::fs::create_dir_all(to).expect("a folder");
    for entry in std::fs::read_dir(from).expect("a folder reads") {
        let entry = entry.expect("an entry");
        let to = to.join(entry.file_name());
        if entry.file_type().expect("a type").is_dir() {
            copy(&entry.path(), &to);
        } else {
            std::fs::copy(entry.path(), to).expect("a file copies");
        }
    }
}

#[test]
fn the_guides_merge_takes_the_speed_set_and_the_lamp_of_the_other_branch() {
    let project = Project::new();
    stop_over_the_crypt(&project);
    let guide = std::fs::read_to_string(guide_path()).expect("the guide");
    let commands = guide_commands(&guide).into_iter();
    for (_, command, status) in commands.filter(|(_, words, _)| words[1] == CRYPT) {
        told(&project, &command, status);
    }
    let get = |line: &str| told(&project, &words(line), 0).trim().to_string();
    assert_eq!(get(&format!("get {CRYPT} name:crypt_door speed")), "96");
    assert_eq!(get(&format!("get {CRYPT} class:light light")), "200");
}
