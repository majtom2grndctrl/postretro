//! The guide's prefab examples do what the text beside them says, and the
//! prefab verbs work together with every other verb a fixture goes through.
//!
//! See: context/lib/build_pipeline.md §Checks and prefabs

use serde_json::Value;

use super::{Project, guide_commands, guide_path, resolved, run, words, write_png};

const MAP: &str = "maps/foundry.map";
const GATE: &str = "maps/gate.map";

/// Run one command of the project and require its exit status.
#[track_caller]
pub(super) fn told(project: &Project, command: &[String], status: i32) -> String {
    let output = run(&resolved(command, project, project.root.path()));
    let line = command.join(" ");
    assert_eq!(
        output.code, status,
        "{line}\n{}{}",
        output.stdout, output.stderr
    );
    output.stdout
}

/// Run each command of `lines`, one a line, all to exit 0.
#[track_caller]
fn all_done(project: &Project, lines: &str) {
    for line in lines.lines().filter(|line| !line.trim().is_empty()) {
        told(project, &words(line), 0);
    }
}

/// Each instance of the map, its state and its lights' `light` in order.
fn lamps(project: &Project) -> Vec<(String, String, String)> {
    let json = |line: &str| -> Value {
        serde_json::from_str(&told(project, &words(line), 0)).expect("one JSON object")
    };
    let word = |value: &Value| value.as_str().expect("a word").to_string();
    let listed = json(&format!("ls {MAP} --json"));
    let groups = listed["files"][0]["groups"].as_array().expect("groups");
    let instances = groups.iter().filter(|group| group["instance"].is_object());
    let mut lamps: Vec<_> = instances
        .map(|group| {
            let named = word(&group["descriptor"]);
            let light = told(
                project,
                &words(&format!("get {MAP} '{named}/class:light' light")),
                0,
            );
            let state = word(&group["instance"]["state"]);
            (named, state, light.trim().to_string())
        })
        .collect();
    lamps.sort();
    lamps
}

fn current(lamps: &[(&str, &str)]) -> Vec<(String, String, String)> {
    let lamps = lamps.iter();
    lamps
        .map(|(named, light)| (named.to_string(), "current".into(), light.to_string()))
        .collect()
}

#[test]
fn the_guides_prefab_commands_do_what_it_says() {
    let guide = std::fs::read_to_string(guide_path()).expect("the guide");
    let project = Project::new();
    let of_prefabs = |words: &[String]| {
        words
            .iter()
            .any(|word| word == MAP || word.starts_with("prefabs/") || word == "wall_lamp")
    };
    let commands = guide_commands(&guide).into_iter();
    let commands: Vec<_> = commands.filter(|(_, words, _)| of_prefabs(words)).collect();
    let mut checks = Vec::new();
    let mut listed = String::new();
    for (_, words, status) in &commands {
        let output = told(&project, words, *status);
        match words[0].as_str() {
            "check" => checks.push(output),
            "ls" => listed = output,
            _ => {}
        }
    }
    // The bounds and parameters the guide prints are what `ls` prints.
    let printed: Vec<&str> = guide
        .lines()
        .filter(|line| line.starts_with("  bounds: ") || line.starts_with("  parameters: "))
        .collect();
    assert_eq!(printed.len(), 2, "{printed:?}");
    for line in printed {
        assert!(listed.lines().any(|held| held == line), "{line}: {listed}");
    }
    // Of its three runs of `check` on the map, the one after the prefab's
    // change names the update the guide runs next.
    let warned: Vec<bool> = checks
        .iter()
        .map(|told| told.contains("outdated: prefab `wall_lamp`"))
        .collect();
    assert_eq!(warned, [false, true, false], "{checks:?}");
    assert!(
        checks[1].contains("`update-prefabs wall_lamp "),
        "{checks:?}"
    );
    // Each instance ends current, with its own value for the parameter.
    assert_eq!(
        lamps(&project),
        current(&[
            ("group#1", "300"),
            ("group#2", "500"),
            ("group#3", "250"),
            ("group#4", "200"),
        ])
    );
}

#[test]
fn the_guides_gate_keeps_its_switch_beside_a_tag_of_its_own() {
    let guide = std::fs::read_to_string(guide_path()).expect("the guide");
    let project = Project::new();
    let commands = guide_commands(&guide).into_iter();
    let of_gate = commands.filter(|(_, words, _)| words.iter().any(|word| word == GATE));
    let mut refusals = String::new();
    for (line, words, status) in of_gate {
        let output = run(&resolved(&words, &project, project.root.path()));
        assert_eq!(output.code, status, "{line}: {output:?}");
        if status == 1 {
            refusals += &output.stderr;
        }
    }
    // The refused `place` names the word the next one gives.
    assert!(refusals.contains("no longer reach"), "{refusals}");
    let named = "`'door._tags=door door_east'`";
    assert!(refusals.contains(named), "{refusals}");
    let told = |line: &str| told(&project, &words(line), 0);
    let tags = told(&format!("get {GATE} 'group#2/label:door' _tags"));
    assert_eq!(tags.trim(), "door door_east");
    let listed = told(&format!("ls {GATE} --json"));
    let current = "\"state\":\"current\",\"link_state\":\"current\"";
    assert_eq!(listed.matches(current).count(), 2, "{listed}");
}

/// The gates the guide has a script make, by the lines the guide runs.
#[test]
fn the_guides_own_gates_are_adopted_with_their_names() {
    const KEEP: &str = "maps/keep.map";
    let project = Project::new();
    let guide = std::fs::read_to_string(guide_path()).expect("the guide");
    let commands = guide_commands(&guide).into_iter();
    let of_gates = commands.filter(|(_, words, _)| words.iter().any(|word| word == KEEP));
    for (_, command, status) in of_gates {
        let out = told(&project, &command, status);
        if command.iter().any(|word| word == "--adopt") {
            assert!(out.contains("`update-prefabs gate_steel "), "{out}");
        }
    }
    told(&project, &words("update-prefabs gate_steel maps/"), 0);
    let listed = told(&project, &words(&format!("ls {KEEP} --json")), 0);
    let listed: Value = serde_json::from_str(&listed).expect("one JSON object");
    let groups = listed["files"][0]["groups"].as_array().expect("groups");
    let states: Vec<_> = groups
        .iter()
        .map(|group| &group["instance"]["state"])
        .collect();
    assert_eq!(states, ["current"; 2]);
    let names = told(
        &project,
        &words(&format!("get {KEEP} --all label:leaf name")),
        0,
    );
    assert!(
        names.contains("west_door") && names.contains("east_door"),
        "{names}"
    );
}

/// A lamp from an empty map to four current instances, by way of layers,
/// linked copies, a recipe and `check`.
#[test]
fn a_fixture_goes_from_an_empty_map_to_current_instances() {
    let project = Project::new();
    let root = project.mod_root();
    write_png(&root.join("textures/metal/plate.png"), 64);
    std::fs::create_dir_all(root.join("runs")).expect("a folder");
    std::fs::write(
        root.join("runs/hall.recipe"),
        "\
# runs/hall.recipe
lamp = group --name sconce
brush box 0,0,0..8,16,24 --texture metal/plate --into @lamp
add light --origin 12,8,12 light=300 _falloff_range=512 --into @lamp
row = clone @lamp --linked --by 128,0,0 --count 5
rotate @row 180 --about 512,384,0
",
    )
    .expect("a recipe writes");
    all_done(&project, "new maps/foundry.map");
    // A sealed hall round it all, and a region with a floor to push.
    all_done(
        &project,
        "\
brush room maps/foundry.map 0,-64,0..1024,1024,256 --wall 16 --texture concrete/wall_03
add maps/foundry.map player_spawn --origin 256,256,32
brush box maps/foundry.map 512,512,0..576,576,32 --texture concrete/wall_03
brush box maps/foundry.map 480,480,0..608,608,64 --texture concrete/wall_03
add maps/foundry.map map_region 'brush[480,480,0..608,608,64]' name=main_hall
",
    );
    all_done(
        &project,
        "\
layer maps/foundry.map --name lighting
brush box maps/foundry.map 0,0,96..16,32,128 --texture metal/plate
add maps/foundry.map light --origin 24,16,112 label=bulb light=300 _falloff_range=512
group maps/foundry.map 'brush[0,0,96..16,32,128]' label:bulb --name wall_lamp
put maps/foundry.map group:wall_lamp --into layer:lighting
clone maps/foundry.map group:wall_lamp --linked --by 0,256,0 --count 2
unlink maps/foundry.map group#4
push maps/foundry.map in:main_hall normal:+z 64 --all
apply maps/foundry.map runs/hall.recipe --dry-run
check maps/foundry.map --json
extract maps/foundry.map group#2 --name wall_lamp --pivot 0,16,112
",
    );
    // `group#4` an instance too, with an edit to save.
    all_done(
        &project,
        "\
remove maps/foundry.map group#4
place maps/foundry.map wall_lamp --at 0,528,112
set maps/foundry.map 'group#4/label:bulb' _falloff_range=400
",
    );
    all_done(
        &project,
        "\
extract maps/foundry.map group#4 --overwrite
protect prefabs/wall_lamp.prefab.map label:bulb light
protect maps/foundry.map 'group#4/label:bulb' light
update-prefabs wall_lamp maps/
place maps/foundry.map wall_lamp --at 0,768,112 --rotate 90 bulb.light=450
",
    );
    assert_eq!(
        lamps(&project),
        current(&[
            ("group#2", "300"),
            ("group#3", "300"),
            ("group#4", "300"),
            ("group#5", "450"),
        ])
    );
    let checked = told(&project, &words(&format!("check {MAP}")), 0);
    assert!(checked.contains("0 errors, 0 warnings"), "{checked}");
}
