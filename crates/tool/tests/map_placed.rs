//! What a level holds of a prefab placed twice: each instance's doors, their
//! paths, lamps and switches are its own, though all share their names. A
//! process test, since it holds the tool beside `prl-build`.
//!
//! See: context/lib/build_pipeline.md §Map groups · context/lib/testing_guide.md

use std::collections::BTreeSet;
use std::process::{Command, Stdio};

use postretro_level_format::assemblies::{AssembliesSection, AssemblyTable};
use postretro_level_format::kinematic_geometry::{KinematicGeometrySection, KinematicMoverRecord};
use postretro_level_format::trigger_volumes::{TargetScope, TriggerVolumesSection};
use postretro_level_format::{SectionId, read_container, read_section_data};

#[path = "support/project.rs"]
mod project;
mod support;

use project::{Project, write_or_spawn};

/// Quake units to engine metres.
const SCALE: f32 = 0.0254;

/// Group `id` of a prefab, or the prefab's own level at 0.
fn group(id: u32, name: &str) -> String {
    format!(
        "{{\n\"classname\" \"func_group\"\n\"_tb_type\" \"_tb_group\"\n\"_tb_name\" \"{name}\"\n\
         \"_tb_id\" \"{id}\"\n}}\n"
    )
}

fn cuboid(low: [i32; 3], high: [i32; 3]) -> String {
    let [a, b, c] = low;
    let [x, y, z] = high;
    let (a1, b1, c1, x1, y1, z1) = (a + 1, b + 1, c + 1, x + 1, y + 1, z + 1);
    let rest = "wall 0 0 0 1 1";
    format!(
        "{{\n( {a} {b} {c} ) ( {a} {b1} {c} ) ( {a} {b} {c1} ) {rest}\n\
         ( {a} {b} {c} ) ( {a} {b} {c1} ) ( {a1} {b} {c} ) {rest}\n\
         ( {a} {b} {c} ) ( {a1} {b} {c} ) ( {a} {b1} {c} ) {rest}\n\
         ( {x} {y} {z} ) ( {x} {y1} {z} ) ( {x1} {y} {z} ) {rest}\n\
         ( {x} {y} {z} ) ( {x1} {y} {z} ) ( {x} {y} {z1} ) {rest}\n\
         ( {x} {y} {z} ) ( {x} {y} {z1} ) ( {x} {y1} {z} ) {rest}\n}}\n"
    )
}

/// A door with its path, a lamp that rides it and a switch for the doors of
/// its own group, `y` units along, in the group `held`.
fn door(y: i32, held: &str) -> String {
    let mover = cuboid([0, y, 8], [24, y + 8, 56]);
    let switch = cuboid([-16, y, 16], [-8, y + 8, 32]);
    let middle = y + 4;
    let lamp = y + 12;
    format!(
        "{{\n\"classname\" \"kinematic_mover\"\n\"name\" \"door\"\n\"label\" \"door\"\n\
         \"path\" \"shut\"\n\"speed\" \"4\"\n\"move_mode\" \"once\"\n\"_tags\" \"door\"\n{held}{mover}}}\n\
         {{\n\"classname\" \"kinematic_waypoint\"\n\"origin\" \"12 {middle} 32\"\n\"name\" \"shut\"\n\
         \"next\" \"open\"\n{held}}}\n\
         {{\n\"classname\" \"kinematic_waypoint\"\n\"origin\" \"52 {middle} 32\"\n\"name\" \"open\"\n{held}}}\n\
         {{\n\"classname\" \"light_dynamic\"\n\"origin\" \"12 {lamp} 64\"\n\"light\" \"200\"\n\
         \"_falloff_range\" \"64\"\n{held}}}\n\
         {{\n\"classname\" \"switch\"\n\"target_tag\" \"door\"\n\"target_scope\" \"group\"\n\
         \"command\" \"start\"\n{held}{switch}}}\n"
    )
}

/// A sealed room, empty bar a spawn, and `body` as the prefab `door`.
fn project(body: &str) -> Project {
    let project = Project::with(&["sealed"]);
    let sealed = std::fs::read_to_string(project.map("sealed")).expect("the map reads");
    let spawn = "{\n\"classname\" \"player_spawn\"\n\"origin\" \"128 200 32\"\n}\n";
    std::fs::write(project.map("hall"), sealed + spawn).expect("writes");
    let prefab = format!(
        "// Game: Postretro\n// Format: Standard\n{{\n\"classname\" \"worldspawn\"\n}}\n{body}"
    );
    let prefabs = project.root.path().join("prefabs");
    std::fs::create_dir_all(&prefabs).expect("a folder");
    std::fs::write(prefabs.join("door.prefab.map"), prefab).expect("writes");
    project
}

fn place(project: &Project, words: &[&str]) {
    let output = project.run("place", "hall", &[&["door"], words].concat());
    assert!(output.status.success(), "{output:?}");
}

/// Every instance's state in the hall.
fn states(project: &Project) -> Vec<String> {
    let (_, listed) = project.json("ls", "hall", &[]);
    let groups = listed["files"][0]["groups"].as_array().expect("groups");
    let instances = groups.iter().filter_map(|group| group.get("instance"));
    instances
        .map(|held| held["state"].as_str().expect("a state").to_string())
        .collect()
}

struct Level {
    movers: Vec<KinematicMoverRecord>,
    triggers: TriggerVolumesSection,
    groups: AssembliesSection,
    /// The warnings of the build.
    warnings: BTreeSet<String>,
}

fn built(project: &Project) -> Level {
    let output = project.root.path().join("hall.prl");
    let mut command = Command::new(support::prl_build());
    command
        .arg(project.map("hall"))
        .arg("-o")
        .arg(&output)
        .args(["--no-tui", "--lightmap-density", "0.5"])
        .args(["--sh-probe-spacing", "4"])
        .env("RUST_LOG", "warn")
        .stdin(Stdio::null());
    let run = write_or_spawn(|| command.output()).expect("prl-build runs");
    let said = String::from_utf8_lossy(&run.stderr).into_owned();
    assert!(run.status.success(), "{said}");
    let warnings = said.lines().filter(|line| line.contains("WARN"));
    // After the time each line starts with.
    let warnings = warnings.map(|line| line[line.find("WARN").expect("one")..].to_string());

    let level = std::fs::read(output).expect("a level");
    let mut cursor = std::io::Cursor::new(level.as_slice());
    let meta = read_container(&mut cursor).expect("a level");
    let mut section = |id: SectionId| {
        read_section_data(&mut cursor, &meta, id as u32)
            .expect("the section reads")
            .expect("the level holds the section")
    };
    Level {
        warnings: warnings.collect(),
        movers: KinematicGeometrySection::from_bytes(&section(SectionId::KinematicGeometry))
            .expect("movers")
            .movers,
        triggers: TriggerVolumesSection::from_bytes(&section(SectionId::TriggerVolumes))
            .expect("triggers"),
        groups: AssembliesSection::from_bytes(&section(SectionId::Assemblies)).expect("groups"),
    }
}

/// Each door travels 40 units from where it stands, carries the lamp over it
/// and no other, and has the one switch of its own group beside it.
fn each_answers_its_own(level: &Level, doors: usize) {
    assert_eq!(level.movers.len(), doors);
    assert_eq!(level.triggers.triggers.len(), doors);
    let group = |table, at| level.groups.group_of(table, at).expect("a group");
    let mut around = BTreeSet::new();
    for (at, mover) in level.movers.iter().enumerate() {
        let names: Vec<&str> = mover.nodes.iter().map(|node| node.name.as_str()).collect();
        assert_eq!(names, ["shut", "open"]);
        let [shut, open] = [0, 1].map(|node| glam::Vec3::from(mover.nodes[node].origin));
        let stands = glam::Vec3::from(mover.origin);
        assert!(shut.distance(stands) < 1e-3, "{shut} from {stands}");
        assert!((shut.distance(open) - 40.0 * SCALE).abs() < 1e-3);
        let [lamp] = &mover.carried_lights[..] else {
            panic!("one lamp: {:?}", mover.carried_lights);
        };
        let offset = glam::Vec3::from(lamp.local_offset).length();
        assert!(offset < 40.0 * SCALE, "{offset}");

        let own = group(AssemblyTable::Movers, at);
        around.insert(own);
        let triggers = level.triggers.triggers.iter().enumerate();
        let answered: Vec<_> = triggers
            .filter(|&(at, _)| group(AssemblyTable::Triggers, at) == own)
            .map(|(_, trigger)| trigger)
            .collect();
        let [switch] = &answered[..] else {
            panic!("one switch: {answered:?}");
        };
        assert_eq!(switch.target_scope, TargetScope::Group);
        assert!(mover.tags.contains(&switch.target_tag));
        let low = glam::Vec3::from(switch.aabb_min);
        let high = glam::Vec3::from(switch.aabb_max);
        let middle = (low + high) / 2.0;
        assert!(middle.distance(stands) < 40.0 * SCALE, "{middle}");
    }
    assert_eq!(around.len(), doors, "each in a group of its own");
}

#[test]
fn two_placed_doors_each_answer_their_own_switch() {
    let body = door(0, "").replace(
        "\"_tags\" \"door\"\n",
        "\"_tags\" \"door\"\n\"_tb_protected_properties\" \"_tags\"\n",
    );
    let project = project(&body);
    place(&project, &["--at", "32,32,0"]);
    let bare = built(&project).warnings;
    place(
        &project,
        &[
            "--at",
            "200,96,0",
            "--rotate",
            "90",
            "door._tags=door door_east",
        ],
    );
    assert_eq!(states(&project), ["current", "current"]);
    let level = built(&project);
    each_answers_its_own(&level, 2);
    assert_eq!(level.movers[1].tags, ["door", "door_east"]);
    assert_eq!(level.warnings, bare);
    let named = |line: &&String| {
        ["door", "shut", "open"]
            .iter()
            .any(|name| line.contains(name))
    };
    assert_eq!(level.warnings.iter().find(named), None);
}

#[test]
fn two_leaves_each_keep_their_own_parts() {
    let loose = "{\n\"classname\" \"light_dynamic\"\n\"origin\" \"32 56 64\"\n\"light\" \"200\"\n\
                 \"_falloff_range\" \"64\"\n}\n";
    let leaves: Vec<String> = [(1, 0), (2, 32)]
        .map(|(id, y)| group(id, "leaf") + &door(y, &format!("\"_tb_group\" \"{id}\"\n")))
        .into();
    let project = project(&(leaves.concat() + loose));
    place(&project, &["--at", "32,32,0"]);
    place(&project, &["--at", "224,64,0", "--rotate", "90"]);
    assert_eq!(states(&project), ["current", "current"]);
    let level = built(&project);
    // The loose lamps ride nothing: each door carries one, its own.
    each_answers_its_own(&level, 4);
    let leaves = level
        .groups
        .assemblies
        .iter()
        .filter(|held| held.name == "leaf");
    assert_eq!(leaves.count(), 4);
    let named = |line: &&String| {
        ["leaf", "door", "shut", "open"]
            .iter()
            .any(|name| line.contains(name))
    };
    assert_eq!(level.warnings.iter().find(named), None);
}
