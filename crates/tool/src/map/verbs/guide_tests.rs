//! The agent guide's commands run as written, and read verbs write nothing.
//!
//! See: context/lib/testing_guide.md

mod merging;
mod paving;
mod prefabs;
mod surface;

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use postretro_test_built_binary::built_binary;

use super::edit::Seams;
use crate::map::output::Output;
use crate::map::query::diff::tests::fixtures::{
    NO_OFFSETS, cube, ent, group, light, map, textured_box, ws,
};

/// `leaks` and `check` run the workspace's `prl-build`; every other verb runs
/// as `postretro map` does.
fn run(args: &[String]) -> Output {
    if let Some(verb @ ("leaks" | "check")) = args.first().map(String::as_str) {
        let seams = Seams {
            prl_build: Some(built_binary("prl-build")),
            stops: Default::default(),
            ..Seams::system()
        };
        return super::execute_with(verb, args[1..].iter().map(OsString::from).collect(), &seams);
    }
    crate::map::execute(args.iter().map(OsString::from).collect())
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
            &[
                ("classname", "light_dynamic"),
                ("origin", "1132 32 48"),
                ("_falloff_range", "128"),
                ("carrier", "door_east"),
            ],
            &[],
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
        // The recipes the guide shows, by the path on their first line.
        let guide = std::fs::read_to_string(guide_path()).expect("the guide");
        for block in guide.split("```text\n").skip(1) {
            let (block, _) = block.split_once("```").expect("a closed block");
            if let Some(path) = block
                .lines()
                .next()
                .and_then(|line| line.strip_prefix("# "))
                .filter(|path| path.ends_with(".recipe"))
            {
                write(&format!("content/game/{path}"), block);
            }
        }
        // The textures the face section fits, copies and checks.
        for texture in ["concrete/floor_01", "concrete/wall_03", "trim/cap"] {
            write_png(
                &root
                    .path()
                    .join(format!("content/game/textures/{texture}.png")),
                64,
            );
        }
        Self { root }
    }

    fn mod_root(&self) -> PathBuf {
        self.root.path().join("content/game")
    }
}

/// A grey square PNG `size` texels on a side.
fn write_png(path: &Path, size: u32) {
    std::fs::create_dir_all(path.parent().expect("a folder")).expect("a folder");
    let file = std::fs::File::create(path).expect("a png");
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), size, size);
    encoder.set_color(png::ColorType::Grayscale);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .expect("a header")
        .write_image_data(&vec![0; (size * size) as usize])
        .expect("pixels");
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

/// Each `postretro map` command in the guide, as its words after `map` and
/// the exit status it states, 0 where it states none. A line that holds a
/// placeholder, such as `<map>`, is a usage line and runs nothing.
fn guide_commands(guide: &str) -> Vec<(String, Vec<String>, i32)> {
    let mut commands = Vec::new();
    let mut in_code = false;
    for line in guide.lines() {
        if line.starts_with("```") {
            in_code = !in_code;
            continue;
        }
        let (command, status) = line.rsplit_once("# exit ").unwrap_or((line, "0"));
        if !in_code || !command.trim_start().starts_with("postretro map ") {
            continue;
        }
        if command.contains(" <") {
            continue;
        }
        let status: i32 = status.trim().parse().expect("an exit status");
        let words = words(command);
        commands.push((line.to_string(), words[2..].to_vec(), status));
    }
    commands
}

#[test]
fn a_guide_command_with_no_status_exits_0_and_a_usage_line_runs_nothing() {
    let guide = "```sh\npostretro map ls a.map\npostretro map ls b.map # exit 1\n\
                 postretro map ls <map> -o <image>\n```\npostretro map ls c.map\n";
    let commands: Vec<(Vec<String>, i32)> = guide_commands(guide)
        .into_iter()
        .map(|(_, words, status)| (words, status))
        .collect();
    let ls = |map: &str| vec!["ls".to_string(), map.to_string()];
    assert_eq!(commands, [(ls("a.map"), 0), (ls("b.map"), 1)]);
}

/// The guide's paths, resolved in `project`; `-o` writes into `out`, save for
/// a map, which a later command reads.
fn resolved(words: &[String], project: &Project, out: &Path) -> Vec<String> {
    let mut resolved = Vec::new();
    let mut after_output = false;
    for word in words {
        let next = if after_output && !word.starts_with("maps/") {
            out.join(word).display().to_string()
        } else if ["maps/", "scratch/", "prefabs/", "runs/", "../"]
            .iter()
            .any(|folder| word.starts_with(folder))
        {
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
    merging::stop_over_the_crypt(&project);
    let map = project.mod_root().join("maps/e1m1.map");
    let mut swaps = 0;
    for (line, words, status) in &commands {
        let swap = texture_swap(words);
        let dry_run = words.iter().any(|word| word == "--dry-run");
        let before = std::fs::read_to_string(&map).expect("the guide's map");
        let output = run(&resolved(words, &project, out.path()));
        assert_eq!(
            output.code, *status,
            "{line}\n{}{}",
            output.stdout, output.stderr
        );
        let after = std::fs::read_to_string(&map).expect("the guide's map");
        if dry_run {
            assert_eq!(after, before, "{line} writes nothing");
        }
        if let Some((glob, new)) = swap {
            assert_only_swapped(&before, &after, &glob, &new);
            swaps += 1;
        }
    }
    assert!(
        swaps > 0,
        "the guide swaps a texture with kind:face 'texture:…'"
    );
    // The cap made `--into group#212`, and the lintel over the niche carved
    // there, land in all three booths. The guide moved `group#300` by 0,64,0,
    // and turned and mirrored `group#301`, so its niche opens toward -x.
    for brush in [
        "brush[600,600,48..632,632,56]",
        "brush[800,664,48..832,696,56]",
        "brush[776,856,48..808,888,56]",
        "brush[608,600,40..624,616,48]",
        "brush[808,664,40..824,680,48]",
        "brush[776,864,40..792,880,48]",
    ] {
        let found = run(&[
            "find".to_string(),
            map.display().to_string(),
            brush.to_string(),
        ]);
        assert_eq!(found.code, 0, "{brush}: {}{}", found.stdout, found.stderr);
        assert!(found.stdout.contains(brush), "{brush}: {}", found.stdout);
    }
    // The guide's `fit 2,1` on the cap in one booth lands in the other, and
    // `show` reads it there.
    let shown = run(&[
        "show".to_string(),
        map.display().to_string(),
        "brush[800,664,48..832,696,56]:+z".to_string(),
        "--json".to_string(),
    ]);
    assert_eq!(shown.code, 0, "{}{}", shown.stdout, shown.stderr);
    let shown: serde_json::Value = serde_json::from_str(&shown.stdout).expect("show's JSON");
    let alignment = &shown["objects"][0]["alignment"];
    assert_eq!(alignment["texture"], "found", "{alignment}");
    assert_eq!(
        alignment["repeats"],
        serde_json::json!([2, 1]),
        "{alignment}"
    );
    let text = std::fs::read_to_string(&map).expect("the edited map");
    assert_reads_back(&text);
}

/// Run the guide's edits in order, up to the first `clone` whose selection
/// is `source`. Returns that command's words and the edits after it.
fn guide_until_clone(project: &Project, source: &str) -> (Vec<String>, Vec<Vec<String>>) {
    let guide = std::fs::read_to_string(guide_path()).expect("the guide");
    let mut edits = guide_commands(&guide)
        .into_iter()
        .map(|(_, words, _)| words)
        .filter(|words| super::edit::EDIT_VERBS.contains(&words[0].as_str()));
    for words in edits.by_ref() {
        if words[0] == "clone" && words[2] == source {
            return (words, edits.collect());
        }
        run(&resolved(&words, project, project.root.path()));
    }
    panic!("the guide clones {source}");
}

/// The clone-a-row pattern: one `--count` run writes the row the guide
/// states, the source's own address still selects it, and the same run from
/// there refuses as a duplicate.
#[test]
fn guide_clones_a_row_with_one_command() {
    let project = Project::new();
    let map = project.mod_root().join("maps/e1m1.map");
    let (clone, after) = guide_until_clone(&project, "label:east_door_lamp");
    let output = run(&resolved(&clone, &project, project.root.path()));
    assert_eq!(output.code, 0, "{}{}", output.stdout, output.stderr);
    let found = run(&[
        "find".to_string(),
        map.display().to_string(),
        "label:east_door_lamp".to_string(),
    ]);
    let row: Vec<String> = (0..8)
        .map(|copy| format!("light@{},64,96", 96 + 128 * copy))
        .collect();
    assert_eq!(found.stdout.lines().collect::<Vec<_>>(), row);

    let rerun = &after[0];
    assert_eq!(rerun[0], "clone");
    assert_eq!(rerun[2], row[0], "the source's own address");
    assert_eq!(rerun[3..], clone[3..], "the same row again");
    let refused = run(&resolved(rerun, &project, project.root.path()));
    assert_eq!(refused.code, 1, "{}{}", refused.stdout, refused.stderr);
    assert!(
        refused.stderr.contains("would exactly duplicate"),
        "{}",
        refused.stderr
    );
}

/// The clone-then-rotate pattern: the copy's descriptor comes from the
/// clone's report, is the one the guide prints, and rotates the copy alone.
#[test]
fn guide_clone_then_rotate_takes_the_descriptor_from_the_report() {
    let project = Project::new();
    let map = project.mod_root().join("maps/e1m1.map");
    let (clone, after) = guide_until_clone(&project, "group#212");
    let output = run(&resolved(&clone, &project, project.root.path()));
    assert_eq!(output.code, 0, "{}{}", output.stdout, output.stderr);
    let report: serde_json::Value = serde_json::from_str(&output.stdout).expect("clone's JSON");
    let copies: Vec<&serde_json::Value> = report["added"]
        .as_array()
        .expect("the added objects")
        .iter()
        .filter(|entry| entry["source"] == "group#212")
        .collect();
    assert_eq!(copies.len(), 1, "{report}");
    let guide = std::fs::read_to_string(guide_path()).expect("the guide");
    let printed = guide
        .lines()
        .find(|line| line.starts_with('{') && line.contains("\"source\": \"group#212\""))
        .expect("the guide prints the report's entry");
    let printed: serde_json::Value = serde_json::from_str(printed).expect("the entry is JSON");
    assert_eq!(&printed, copies[0], "the entry the guide prints");
    let copy = copies[0]["new"].as_str().expect("a descriptor");

    let rotate = ["rotate", "maps/e1m1.map", copy, "90"].map(str::to_string);
    assert_eq!(after[0], rotate, "the guide rotates the copy next");
    let placements = || -> Vec<(String, Option<String>)> {
        let text = std::fs::read_to_string(&map).expect("the map");
        let document = crate::map::document::Document::parse(text).expect("the map parses");
        let groups = document
            .entities
            .iter()
            .filter(|entity| entity.classname() == "func_group");
        groups
            .map(|group| {
                let held = |key: &str| group.property(key).map(str::to_string);
                (held("_tb_id").expect("an id"), held("_tb_transformation"))
            })
            .collect()
    };
    let before = placements();
    let output = run(&resolved(&rotate, &project, project.root.path()));
    assert_eq!(output.code, 0, "{}{}", output.stdout, output.stderr);
    let turned: Vec<_> = placements()
        .into_iter()
        .filter(|held| !before.contains(held))
        .collect();
    // A quarter turn about the booth's centre, 616,872, after the clone's
    // 0,256,0.
    let matrix = "0 -1 0 1232 1 0 0 256 0 0 1 0 0 0 0 1".to_string();
    let id = copy.trim_start_matches("group#").to_string();
    assert_eq!(turned, [(id, Some(matrix))]);
}

/// A guide `retexture` that swaps a texture by `kind:face 'texture:<glob>'`
/// and writes: its glob and new name. A dry run writes nothing, which the
/// caller checks for every command.
fn texture_swap(words: &[String]) -> Option<(String, String)> {
    if words.first().map(String::as_str) != Some("retexture")
        || !words.iter().any(|word| word == "kind:face")
        || words.iter().any(|word| word == "--dry-run")
    {
        return None;
    }
    let glob = words
        .iter()
        .find_map(|word| word.strip_prefix("texture:"))?;
    let new = words.iter().rev().find(|word| !word.starts_with("--"))?;
    Some((glob.to_string(), new.clone()))
}

/// The texture name on a face line, or `None` for any other line.
fn face_texture(line: &str) -> Option<&str> {
    if !line.trim_start().starts_with('(') {
        return None;
    }
    line.splitn(4, ')').nth(3)?.split_whitespace().next()
}

/// `*` and `?` against the whole name, as selection globs read.
fn glob_matches(glob: &[u8], name: &[u8]) -> bool {
    match (glob.split_first(), name.split_first()) {
        (None, None) => true,
        (Some((b'*', rest)), _) => {
            glob_matches(rest, name) || (!name.is_empty() && glob_matches(glob, &name[1..]))
        }
        (Some((b'?', rest)), Some((_, name))) => glob_matches(rest, name),
        (Some((wanted, rest)), Some((found, name))) => wanted == found && glob_matches(rest, name),
        _ => false,
    }
}

/// The swap renamed every face named by `glob` to `new`, changed
/// no other byte, and left the other faces of those brushes alone.
fn assert_only_swapped(before: &str, after: &str, glob: &str, new: &str) {
    let (before, after): (Vec<&str>, Vec<&str>) =
        (before.lines().collect(), after.lines().collect());
    assert_eq!(
        before.len(),
        after.len(),
        "a retexture adds or drops no line"
    );
    let mut swapped = 0;
    let mut kept_beside = 0;
    let mut brush = (0, 0);
    for (old_line, new_line) in before.iter().zip(&after) {
        match face_texture(old_line) {
            Some(name) if glob_matches(glob.as_bytes(), name.as_bytes()) => {
                let expected = old_line.replacen(&format!(" {name} "), &format!(" {new} "), 1);
                assert_eq!(*new_line, expected, "only the name changes");
                swapped += 1;
                brush.0 += 1;
            }
            Some(_) => {
                assert_eq!(new_line, old_line, "a face of another name keeps its line");
                brush.1 += 1;
            }
            None => {
                assert_eq!(new_line, old_line, "a line that is no face stays");
                if old_line.trim() == "}" {
                    if brush.0 > 0 {
                        kept_beside += brush.1;
                    }
                    brush = (0, 0);
                }
            }
        }
    }
    assert!(swapped > 0, "the swap renamed faces");
    assert!(
        kept_beside > 0,
        "the swapped brushes hold faces of other names, which keep theirs"
    );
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
        // Turning and cloning: a row in one run, the source's address after
        // it, the copy's descriptor, pivots, the grid, duplicates, locks,
        // and where geometry lands in a link.
        "One `clone` with `--count` writes the whole row",
        "so `label:east_door_lamp` no longer names the source alone",
        "Clone the object, take the copy's descriptor from the report, and rotate that.",
        "| `rotate` | The centre of the selection's bounds, snapped to `--grid`.",
        "snapped to half of `--grid`",
        "A vertex already off the grid may stay off it",
        "A copy that exactly duplicates another object refuses and names both",
        "Cloning a whole linked instance together with a member of another instance, by a step that means the same in both frames, refuses as an exact duplicate",
        "refuses whatever the flags, `--force-lock` included",
        "A copied `map_region` with a name joins the region of that name",
        "or a reshape inside one, lands in every instance, turned and mirrored ones included",
        "`label:` takes no wildcard",
        "`'key:label=hall_*'` for `label:hall_*`",
        // Faces: the texture swap, its dry run, checking by numbers, linked
        // carries, and when to wrap by rotation.
        "Select a texture swap with `kind:face`.",
        "Run it with `--dry-run` first.",
        "You cannot see a texture, so check a realignment with `show` on the face",
        "A face edit inside a linked instance lands in every instance, turned and mirrored ones included",
        "Use it when the texture must continue across that edge",
        "the face's centre projected onto the shared edge",
        // New faces: the map, then the project, then built-ins; the
        // manifest read; per-field sources.
        "The scale most of the map's faces with the same texture hold",
        "found by walking up from the map's folder, under `[trenchbroom.face_defaults]`",
        "Every edit verb reads the file before it plans.",
        "The report names where each field came from",
        "The read verbs do not read it",
        // Prefabs: what a run that exits 0 may have left, what is the
        // author's, what the tool names, and the last step after a change.
        "`update-prefabs` exits 0 even when it leaves an instance alone.",
        "An edit you did not make may be their work.",
        "The tool writes that name: do not change it.",
        "run `update-prefabs <name> maps/` before `check`, and check `prefabs/` too",
    ] {
        assert!(guide.contains(phrase), "the guide states: {phrase}");
    }
    for line in guide.lines() {
        assert!(!line.contains("cargo"), "no cargo in the guide: {line}");
        assert!(
            !line.contains("content/dev"),
            "no content/dev path in the guide: {line}"
        );
        // A new face follows the map, then the project; there is no
        // `face align plane`; geometry lands in turned instances.
        for stale in [
            "TrenchBroom's default alignment",
            "align plane",
            "exact translation",
        ] {
            assert!(
                !line.contains(stale),
                "the guide no longer says {stale}: {line}"
            );
        }
    }
}

/// `face align plane` was replaced by `face copy`: no help names it.
#[test]
fn no_help_names_face_align_plane() {
    let mut every = vec![run(&["--help".to_string()]).stdout, crate::HELP.to_string()];
    for args in [
        &["face", "--help"][..],
        &["face", "align", "--help"],
        &["face", "set", "--help"],
        &["face", "copy", "--help"],
        &["brush", "--help"],
    ] {
        let output = run(&args.iter().map(|word| word.to_string()).collect::<Vec<_>>());
        assert_eq!(output.code, 0, "{args:?}");
        every.push(output.stdout);
    }
    for text in every {
        let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(!flat.contains("plane]"), "{flat}");
        assert!(!flat.contains("| plane"), "{flat}");
        assert!(!flat.contains("align plane"), "{flat}");
        assert!(
            !flat.contains("aligned as TrenchBroom aligns a brush it makes"),
            "{flat}"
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

/// The rigid verbs are listed and state their options and refusals; the
/// geometry verbs no longer state that a turned instance refuses.
#[test]
fn help_lists_the_rigid_verbs() {
    let flat = |args: &[&str]| {
        let output = run(&args.iter().map(|word| word.to_string()).collect::<Vec<_>>());
        assert_eq!(output.code, 0, "{args:?}");
        output
            .stdout
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    };
    let listed = flat(&["--help"]);
    for (verb, options, phrases) in [
        (
            "rotate",
            &["--about", "--grid", "--dry-run", "--force-lock", "--all"][..],
            &[
                "<90|180|270>",
                "90 takes +x to +y",
                "the centre of the selection's bounds snapped to --grid, or a lone point entity's own origin",
                "a class whose facing rule is unknown refuses",
                "refuse a vertex on this grid that the motion takes off it",
                "An object in a locked region refuses",
            ][..],
        ),
        (
            "mirror",
            &["--about", "--grid", "--dry-run", "--force-lock", "--all"],
            &[
                "<x|y|z>",
                "snapped to half of --grid",
                "a class whose facing rule is unknown refuses",
                "refuse a vertex on this grid that the motion takes off it",
                "An object in a locked region refuses",
            ],
        ),
        (
            "clone",
            &[
                "--by",
                "--count",
                "--grid",
                "--dry-run",
                "--force-lock",
                "--all",
            ],
            &[
                "how many copies (default 1, at most 100000)",
                "clone, then rotate the copy the report names",
                "a copy that exactly duplicates another object",
                "a copy of a locked region, whatever the flags",
                "a copy that nests linked groups",
            ],
        ),
    ] {
        assert!(
            listed.contains(&format!("postretro map {verb} <file.map>")),
            "map --help lists {verb}"
        );
        let own = flat(&[verb, "--help"]);
        for phrase in options.iter().chain(phrases) {
            assert!(own.contains(phrase), "{verb} --help states {phrase}: {own}");
        }
        assert!(!own.contains("--with-refs"), "{verb} takes no --with-refs");
    }
    for verb in ["brush", "push", "clip", "carve", "intersect"] {
        let own = flat(&[verb, "--help"]);
        assert!(
            own.contains("every instance, turned and mirrored ones included"),
            "{verb} --help: {own}"
        );
        assert!(!own.contains("exact translation"), "{verb} --help: {own}");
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
        // `rename-texture` its two names and `update-prefabs` its prefab
        // before maps or directories.
        let (before, map) = match verb {
            "brush" => ("<shape> ", "<file.map>"),
            "face" => ("set ", "<file.map>"),
            "rename-texture" => ("<old> <new> ", "<file.map or directory>…"),
            "update-prefabs" => ("<prefab> ", "<file.map or directory>…"),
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
    built_binary("prl-build");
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
        vec!["check", &maps],
        vec!["accept", &maps],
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

/// `apply` judges references, protected values and lights on the last map.
#[test]
fn apply_counts_the_tests_that_wait_for_the_last_line() {
    let guide = std::fs::read_to_string(guide_path()).expect("the guide");
    let help = run(&["apply".to_string(), "--help".to_string()]).stdout;
    for text in [guide, help] {
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(text.contains("one of those three tests"), "{text}");
        for other in ["last two tests", "two last tests", "two tests"] {
            assert!(!text.contains(other), "{other}");
        }
    }
}
