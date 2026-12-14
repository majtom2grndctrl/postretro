//! The agent guide's commands run as written, and read verbs write nothing.
//!
//! See: context/lib/testing_guide.md

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use std::time::SystemTime;

use super::edit::Seams;
use crate::map::output::Output;
use crate::map::query::diff::tests::fixtures::{
    NO_OFFSETS, cube, ent, group, light, map, textured_box, ws,
};

/// `leaks` runs the workspace's `prl-build`; every other verb runs as
/// `postretro map` does.
fn run(args: &[String]) -> Output {
    if args.first().map(String::as_str) == Some("leaks") {
        let seams = Seams {
            prl_build: Some(prl_build()),
            ..Seams::system()
        };
        return super::execute_with(
            "leaks",
            args[1..].iter().map(OsString::from).collect(),
            &seams,
        );
    }
    crate::map::execute(args.iter().map(OsString::from).collect())
}

/// The workspace's `prl-build`, built once per test run; Cargo names the
/// executable it built.
fn prl_build() -> PathBuf {
    static BUILT: OnceLock<PathBuf> = OnceLock::new();
    BUILT
        .get_or_init(|| {
            let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
            let output = Command::new(cargo)
                .args([
                    "build",
                    "--quiet",
                    "-p",
                    "postretro-level-compiler",
                    "--bin",
                    "prl-build",
                    "--message-format=json",
                ])
                .output()
                .expect("cargo runs");
            assert!(
                output.status.success(),
                "prl-build builds: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            String::from_utf8_lossy(&output.stdout)
                .lines()
                .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
                .find_map(|message| {
                    (message["target"]["name"] == "prl-build")
                        .then(|| message["executable"].as_str().map(PathBuf::from))
                        .flatten()
                })
                .expect("cargo names the prl-build executable")
        })
        .clone()
}

fn guide_path() -> PathBuf {
    PathBuf::from(
        std::env::var("CARGO_MANIFEST_DIR")
            .expect("cargo sets CARGO_MANIFEST_DIR for its test runs"),
    )
    .join("../../docs/map-agent-guide.md")
}

/// A map holding every object the guide's commands name, inside a sealed
/// hull so `leaks` finds no leak. `lamp_x` moves the labelled lamp, for
/// the sketch `diff` reads.
fn e1m1(lamp_x: f64) -> String {
    let floor = textured_box(
        [0.0; 3],
        [256.0, 256.0, 16.0],
        "concrete_floor",
        NO_OFFSETS,
        1.0,
        false,
    );
    let booth = |id: &str, at: f64| {
        vec![
            group(
                id,
                "booth",
                &[("_tb_linked_group_id", "booth")],
                &[cube([at, 600.0, 16.0], 32.0)],
            ),
            light(
                [at + 16.0, 616.0, 96.0],
                &[
                    ("light", "200"),
                    ("_falloff_range", "256"),
                    ("_tb_group", id),
                    ("label", "lamp"),
                ],
            ),
        ]
    };
    let slab =
        |min: [f64; 3], max: [f64; 3]| textured_box(min, max, "hull_wall", NO_OFFSETS, 1.0, false);
    let hull = [
        slab([-80.0, -80.0, -80.0], [2128.0, 1104.0, -64.0]),
        slab([-80.0, -80.0, 576.0], [2128.0, 1104.0, 592.0]),
        slab([-80.0, -80.0, -64.0], [-64.0, 1104.0, 576.0]),
        slab([2112.0, -80.0, -64.0], [2128.0, 1104.0, 576.0]),
        slab([-64.0, -80.0, -64.0], [2112.0, -64.0, 576.0]),
        slab([-64.0, 1088.0, -64.0], [2112.0, 1104.0, 576.0]),
    ];
    let mut world = vec![floor, cube([300.0, 0.0, 0.0], 64.0)];
    world.extend(hull);
    let mut entities = vec![
        ws(&world),
        ent(
            &[("classname", "map_region"), ("name", "arrival_hall")],
            &[crate::map::test_maps::plain(
                [0.0; 3],
                [2048.0, 1024.0, 512.0],
            )],
        ),
        light(
            [1024.0, 512.0, 304.0],
            &[
                ("light", "200"),
                ("_falloff_range", "256"),
                ("_light_size", "8"),
                ("_color", "255 200 160"),
            ],
        ),
        light(
            [lamp_x, 64.0, 96.0],
            &[
                ("light", "200"),
                ("_falloff_range", "256"),
                ("label", "east_door_lamp"),
                ("_color", "255 128 0"),
            ],
        ),
        ent(
            &[
                ("classname", "kinematic_mover"),
                ("name", "door_east"),
                ("path", "door_open"),
            ],
            &[cube([1200.0, 0.0, 16.0], 64.0)],
        ),
        ent(
            &[("classname", "trigger_volume"), ("target_tag", "door_east")],
            &[cube([1100.0, 0.0, 16.0], 64.0)],
        ),
        ent(
            &[
                ("classname", "map_note"),
                ("origin", "128 128 64"),
                ("text", "keep the hall bright"),
            ],
            &[],
        ),
    ];
    entities.extend(booth("212", 600.0));
    entities.extend(booth("300", 800.0));
    for (name, next, z) in [
        ("door_open", Some("door_shut"), 48.0),
        ("door_shut", None, 112.0),
    ] {
        let origin = format!("1232 32 {z}");
        let mut keys = vec![
            ("classname", "kinematic_waypoint"),
            ("name", name),
            ("origin", origin.as_str()),
        ];
        keys.extend(next.map(|next| ("next", next)));
        entities.push(ent(&keys, &[]));
    }
    map(&entities)
}

/// A project holding the guide's map and sketch.
struct Project {
    root: tempfile::TempDir,
}

impl Project {
    fn new() -> Self {
        let root = tempfile::tempdir().expect("a temp dir");
        let write = |relative: &str, text: &str| {
            let path = root.path().join(relative);
            std::fs::create_dir_all(path.parent().expect("a parent")).expect("a folder");
            std::fs::write(path, text).expect("a file writes");
        };
        write(
            "postretro.toml",
            "[package]\nname = \"guide\"\nmod = \"game\"\n",
        );
        write("content/game/maps/e1m1.map", &e1m1(64.0));
        write("content/game/scratch/e1m1-sketch.map", &e1m1(96.0));
        write(
            "content/game/scripts/doors.ts",
            "export const door = \"door_east\";\n",
        );
        Self { root }
    }

    fn mod_root(&self) -> PathBuf {
        self.root.path().join("content/game")
    }
}

/// Shell words of a command line, up to an unquoted `#`. Single quotes
/// only, as the guide uses.
fn words(line: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut quoted = false;
    let mut started = false;
    for character in line.chars() {
        match character {
            '\'' => {
                quoted = !quoted;
                started = true;
            }
            '#' if !quoted && !started => break,
            ' ' | '\t' if !quoted => {
                if started {
                    words.push(std::mem::take(&mut word));
                    started = false;
                }
            }
            _ => {
                word.push(character);
                started = true;
            }
        }
    }
    if started {
        words.push(word);
    }
    words
}

/// Each `postretro map` command in the guide that states its exit status,
/// as its words after `map` and that status.
fn guide_commands(guide: &str) -> Vec<(String, Vec<String>, i32)> {
    let mut commands = Vec::new();
    let mut in_code = false;
    for line in guide.lines() {
        if line.starts_with("```") {
            in_code = !in_code;
            continue;
        }
        let Some((command, status)) = line.rsplit_once("# exit ") else {
            continue;
        };
        if !in_code || !command.trim_start().starts_with("postretro map ") {
            continue;
        }
        let status: i32 = status.trim().parse().expect("an exit status");
        let words = words(command);
        commands.push((line.to_string(), words[2..].to_vec(), status));
    }
    commands
}

/// The guide's paths, resolved in `project`; `-o` writes into `out`.
fn resolved(words: &[String], project: &Project, out: &Path) -> Vec<String> {
    let mut resolved = Vec::new();
    let mut after_output = false;
    for word in words {
        let next = if after_output {
            out.join(word).display().to_string()
        } else if word.starts_with("maps/") || word.starts_with("scratch/") {
            project.mod_root().join(word).display().to_string()
        } else {
            word.clone()
        };
        after_output = word == "-o";
        resolved.push(next);
    }
    resolved
}

#[test]
fn agent_guide_prints_doc_and_its_commands_exit_as_stated() {
    let on_disk = std::fs::read_to_string(guide_path()).expect("the guide");
    let printed = run(&["--agent-guide".to_string()]);
    assert_eq!(printed.code, 0);
    assert_eq!(
        printed.stdout, on_disk,
        "--agent-guide prints the doc byte for byte"
    );
    let project = Project::new();
    let out = tempfile::tempdir().expect("a temp dir");
    let commands = guide_commands(&on_disk);
    assert!(
        commands.len() >= 10,
        "the guide's commands are found: {commands:?}"
    );
    for (line, words, status) in &commands {
        let output = run(&resolved(words, &project, out.path()));
        assert_eq!(
            output.code, *status,
            "{line}\n{}{}",
            output.stdout, output.stderr
        );
    }
    // The cap made `--into group#212` lands in both booths; the guide moved
    // `group#300` by 0,64,0 earlier.
    let map = project.mod_root().join("maps/e1m1.map");
    for cap in [
        "brush[600,600,48..632,632,56]",
        "brush[800,664,48..832,696,56]",
    ] {
        let found = run(&[
            "find".to_string(),
            map.display().to_string(),
            cap.to_string(),
        ]);
        assert_eq!(found.code, 0, "{cap}: {}{}", found.stdout, found.stderr);
        assert!(found.stdout.contains(cap), "{cap}: {}", found.stdout);
    }
    let text = std::fs::read_to_string(&map).expect("the edited map");
    assert_reads_back(&text);
}

/// `text` prints back byte for byte, and the compiler's parser reads each
/// face point within one `f32` step of the decimal the tool wrote.
fn assert_reads_back(text: &str) {
    use crate::map::document::Document;
    use crate::map::exact::{Q, face_points};
    use num_traits::Signed;

    let document = Document::parse(text.to_string()).expect("the map parses");
    assert_eq!(document.print(), text, "parse and print change no byte");

    // As the compiler normalizes a map: blank and comment lines dropped,
    // each line trimmed. The guide's map holds no multi-line value.
    let normalized: String = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with("//"))
        .map(|line| format!("{line}\n"))
        .collect();
    let (rest, read) =
        shambler::shalrath::parser::repr::parse_map(&normalized).expect("the compiler parses");
    assert!(rest.trim().is_empty(), "the compiler reads the whole map");
    assert_eq!(read.0.len(), document.entities.len());
    let mut faces = 0;
    for (entity, compiled) in document.entities.iter().zip(&read.0) {
        assert_eq!(entity.brushes.len(), compiled.brushes.0.len());
        for (brush, compiled) in entity.brushes.iter().zip(&compiled.brushes.0) {
            assert_eq!(brush.faces.len(), compiled.0.len());
            for (face, compiled) in brush.faces.iter().zip(&compiled.0) {
                let exact = face_points(face).expect("each face's points read exactly");
                let plane = &compiled.plane;
                for (point, read) in exact.iter().zip([&plane.v0, &plane.v1, &plane.v2]) {
                    for (value, read) in point.0.iter().zip([read.x, read.y, read.z]) {
                        let step = Q::from_float(read.next_up() - read)
                            .expect("a finite step")
                            .max(Q::from_float(read - read.next_down()).expect("a finite step"));
                        let off = (Q::from_float(read).expect("a finite read") - value).abs();
                        assert!(off <= step, "{value} reads as {read}");
                    }
                }
                faces += 1;
            }
        }
    }
    assert!(faces > 0);
}

#[test]
fn agent_guide_states_required_facts() {
    let guide = std::fs::read_to_string(guide_path()).expect("the guide");
    for phrase in [
        // Ties.
        "`~N` follows file order, and file order does not survive a TrenchBroom save",
        // readdressed.
        "| `readdressed` | The object did not itself change, but its descriptor did",
        // What diff cannot see.
        "A brush resized, rotated or flipped; a brush moved and given another texture.",
        "An entity that both moved and changed keys, or changed class, unless it holds a unique `label` or `name`.",
        "Separating a group inside a linked instance, for its copies in the other instances.",
        "Linked twins inside one linked group both moved, in the other copies.",
        "Identical objects moved together read as moved only when their number did not change",
        "given a reused id reads as the one that held it; regrouping makes a new group",
        "An object replaced by another of its kind and class in the same place reads as changed.",
        "Any other face it sizes as one texel",
        "A found face realigned by a whole texture size during a move goes unreported",
        "a locked move of a found face reads as moved and faces retextured",
        "Layer settings are not reported.",
        // Which way a section looks; what a cut on a face plane draws.
        "| `--section x=<n>` | along +x | -y | +z | x below n |",
        "A brush touching the cut only with a face lies on the side its solid occupies",
        // The render window and marks.
        "With an `in:` term, the window holds every region the `in:` terms name, whole, plus a margin",
        "Without one, it is the selection's bounds plus a margin",
        "`--marks` needs a selection, and draws at most 64 marks.",
        "postretro map render maps/e1m1.map class:light in:arrival_hall --plan 64 --marks",
        // Editing: names over `~N`, the author's flags, warnings, the
        // friction report.
        "Address an object by its `name` or `label` where it has one.",
        "after any TrenchBroom save, and after a report that lists the object as `readdressed`, resolve it again",
        "Pass `--force-lock` and `--undeclared` only when the author asks for them in this task, never on your own judgment.",
        "A warning you expected at this stage of the work",
        "Weigh an unexpected warning against your task before you go on",
        "copy `docs/map-friction-report.md`",
        // Leaks: when to run it, rooms with no entity, what it does not find.
        "Run `leaks` after any edit to brushwork.",
        "inside every room you made that holds no entity",
        "`leaks` finds openings to the void, not faces the compiler dropped.",
        "prl-build maps/e1m1.map --fail-on-leak",
        // Brushes: the oblique push, and where carve and intersect differ
        // from TrenchBroom.
        "On an oblique face, `push --by` translates the face's plane, and the brush's other faces trim it",
        "the texture does not slide along it",
        "`carve` cuts the selection, not with it",
        "`intersect` refuses a brush its cutter misses, or only touches, rather than deleting it as TrenchBroom's intersection does",
        "Exponent form, or more digits than a map can state, is a bad argument (exit status 2).",
    ] {
        assert!(guide.contains(phrase), "the guide states: {phrase}");
    }
    for line in guide.lines() {
        assert!(!line.contains("cargo"), "no cargo in the guide: {line}");
        assert!(
            !line.contains("content/dev"),
            "no content/dev path in the guide: {line}"
        );
    }
}

#[test]
fn leaks_help_and_level_design_say_what_leaks_finds() {
    let help = run(&["leaks".to_string(), "--help".to_string()]);
    assert_eq!(help.code, 0);
    let flat = help.stdout.split_whitespace().collect::<Vec<_>>().join(" ");
    for phrase in [
        "leaks finds openings to the void, not holes where the compiler dropped a face",
        "A room no entity stands in can leak unseen, so test it with --from.",
    ] {
        assert!(flat.contains(phrase), "leaks --help states: {phrase}");
    }
    let map_help = run(&["--help".to_string()]).stdout;
    assert!(
        map_help.contains("postretro map leaks <file.map>"),
        "{map_help}"
    );
    let level_design =
        std::fs::read_to_string(guide_path().with_file_name("level_design.md")).expect("the doc");
    for phrase in [
        "| `--fail-on-leak` | off |",
        "is reachable from outside the map, so the faces around it are dropped.",
        "choose File > Load Point File and open it",
        "`leaks` finds openings to the void, not faces the compiler dropped",
    ] {
        assert!(
            level_design.contains(phrase),
            "level_design.md states: {phrase}"
        );
    }
}

#[test]
fn carve_intersect_and_push_help_state_where_they_differ() {
    for (verb, phrases) in [
        ("carve", &["carve cuts the selection, not with it"][..]),
        (
            "intersect",
            &[
                "intersect refuses a brush its cutter misses, or only touches, rather than deleting it as TrenchBroom's intersection does",
            ][..],
        ),
        (
            "push",
            &[
                "Under --by the brush's other faces trim the moved plane, so an oblique face's slope stays and its texture does not slide",
            ][..],
        ),
    ] {
        let help = run(&[verb.to_string(), "--help".to_string()]);
        assert_eq!(help.code, 0);
        let flat = help.stdout.split_whitespace().collect::<Vec<_>>().join(" ");
        for phrase in phrases {
            assert!(flat.contains(phrase), "{verb} --help states: {phrase}");
        }
    }
}

#[test]
fn friction_report_template_is_in_docs() {
    let template = guide_path().with_file_name("map-friction-report.md");
    let text = std::fs::read_to_string(&template).expect("the friction-report template");
    for field in ["**The command I wanted:**", "**What I ran instead:**"] {
        assert!(text.contains(field), "the template asks for {field}");
    }
}

#[test]
fn help_lists_every_edit_verb_and_each_verb_has_help() {
    let help = run(&["--help".to_string()]);
    assert_eq!(help.code, 0);
    let mut verbs: Vec<&str> = super::edit::EDIT_VERBS.to_vec();
    verbs.push("merge-brushes");
    for verb in verbs {
        assert!(
            help.stdout
                .lines()
                .any(|line| line.trim_start().starts_with(&format!("{verb} "))),
            "map --help lists `{verb}`: {}",
            help.stdout
        );
        // `brush` names its shape before the map, `face` its command;
        // `rename-texture` its two names before maps or directories.
        let (before, map) = match verb {
            "brush" => ("<shape> ", "<file.map>"),
            "face" => ("set ", "<file.map>"),
            "rename-texture" => ("<old> <new> ", "<file.map or directory>…"),
            _ => ("", "<file.map>"),
        };
        assert!(
            help.stdout
                .contains(&format!("postretro map {verb} {before}{map}")),
            "map --help gives `{verb}` a usage line"
        );
        let own = run(&[verb.to_string(), "--help".to_string()]);
        assert_eq!(own.code, 0, "{verb} --help");
        assert!(
            own.stdout.contains("USAGE:"),
            "{verb} --help: {}",
            own.stdout
        );
    }
    // Each `face` command has its usage line and its own help.
    for command in super::edit::FACE_COMMANDS {
        assert!(
            help.stdout
                .contains(&format!("postretro map face {command} <file.map>")),
            "map --help gives `face {command}` a usage line"
        );
        let own = run(&[
            "face".to_string(),
            command.to_string(),
            "--help".to_string(),
        ]);
        assert_eq!(own.code, 0, "face {command} --help");
        assert!(
            own.stdout
                .contains(&format!("USAGE:\n  postretro map face {command} <map>")),
            "face {command} --help: {}",
            own.stdout
        );
    }
}

/// `postretro --help` names every `map` command, so a new verb is findable
/// from the top-level help.
#[test]
fn top_level_help_names_every_map_command() {
    let entry = crate::HELP
        .split_once("\n  map ")
        .and_then(|(_, rest)| rest.split_once("\n  measure-memory"))
        .map(|(entry, _)| entry.split_whitespace().collect::<Vec<_>>().join(" "))
        .expect("the help has a map entry");
    let mut commands: Vec<&str> = super::VERBS.to_vec();
    commands.extend(super::edit::EDIT_VERBS);
    commands.push("merge-brushes");
    for command in commands {
        assert!(
            entry
                .split([' ', ',', ':', '.'])
                .any(|word| word == command),
            "postretro --help names `map {command}`: {entry}"
        );
    }
}

#[test]
fn render_help_names_marks_and_its_window_rule() {
    let help = run(&["render".to_string(), "--help".to_string()]);
    assert_eq!(help.code, 0);
    let flat = help.stdout.split_whitespace().collect::<Vec<_>>().join(" ");
    for phrase in [
        "[--marks]",
        "draws at most 64 marks",
        "With an in: term the window holds every region the in: terms name, whole, plus a margin",
        "without one it is the selection's bounds plus a margin",
    ] {
        assert!(flat.contains(phrase), "render --help states: {phrase}");
    }
    let mut every = vec![run(&["--help".to_string()]).stdout];
    for verb in super::VERBS {
        every.push(run(&[verb.to_string(), "--help".to_string()]).stdout);
    }
    for text in every {
        assert!(!text.contains("--descriptors"), "{text}");
    }
}

/// Bytes and modification time of every file under `root`.
fn snapshot(root: &Path) -> BTreeMap<PathBuf, (Vec<u8>, SystemTime)> {
    let mut files = BTreeMap::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(folder) = pending.pop() {
        for entry in std::fs::read_dir(&folder).expect("a folder reads") {
            let path = entry.expect("an entry").path();
            if path.is_dir() {
                pending.push(path);
            } else {
                let bytes = std::fs::read(&path).expect("a file reads");
                let modified = std::fs::metadata(&path)
                    .and_then(|meta| meta.modified())
                    .expect("a time");
                files.insert(path, (bytes, modified));
            }
        }
    }
    files
}

#[test]
fn read_verbs_change_no_file() {
    // Built before the snapshots: the build writes under target/.
    prl_build();
    let project = Project::new();
    let out = tempfile::tempdir().expect("a temp dir");
    let map = project
        .mod_root()
        .join("maps/e1m1.map")
        .display()
        .to_string();
    let sketch = project
        .mod_root()
        .join("scratch/e1m1-sketch.map")
        .display()
        .to_string();
    let image = out.path().join("hall.png").display().to_string();
    let maps = project.mod_root().join("maps").display().to_string();
    let cwd = std::env::current_dir().expect("a working directory");
    let watched = [project.root.path().to_path_buf(), cwd];
    let commands: Vec<Vec<&str>> = vec![
        vec!["ls", &maps],
        vec!["find", &maps, "class:light"],
        vec!["show", &map, "label:east_door_lamp"],
        vec!["get", &map, "label:east_door_lamp", "_color"],
        vec!["textures", &maps],
        vec!["stats", &maps],
        vec![
            "measure",
            &map,
            "region:arrival_hall",
            "--",
            "label:east_door_lamp",
        ],
        vec!["notes", &maps],
        vec!["refs", &map, "door_east"],
        vec!["leaks", &map, "--from", "256,192,96"],
        vec!["diff", &map, &sketch],
        vec!["changes", &map],
        vec![
            "render",
            &map,
            "in:arrival_hall",
            "--plan",
            "64",
            "-o",
            &image,
        ],
    ];
    for command in commands {
        let before: Vec<_> = watched.iter().map(|root| snapshot(root)).collect();
        for json in [false, true] {
            let mut args: Vec<String> = command.iter().map(|word| word.to_string()).collect();
            if json {
                args.push("--json".to_string());
            }
            run(&args);
        }
        let after: Vec<_> = watched.iter().map(|root| snapshot(root)).collect();
        assert!(
            before == after,
            "{command:?} changed a file under the project or the working directory"
        );
    }
    let written: Vec<_> = std::fs::read_dir(out.path())
        .expect("the output folder")
        .collect();
    assert_eq!(written.len(), 1, "render wrote only its -o image");
}
