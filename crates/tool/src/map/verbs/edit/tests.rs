//! The edit verbs as a caller sees them: exit status, stdout, stderr, and
//! the file left behind.
//!
//! See: context/lib/testing_guide.md

use std::ffi::OsString;
use std::path::PathBuf;

use super::Seams;
use crate::map::editor::{Detection, Detector};
use crate::map::output::Output;
use crate::map::test_maps::{entity, map, plain, worldspawn};

/// A detector with a fixed answer.
pub(crate) struct Fixed(pub(crate) Detection);

impl Detector for Fixed {
    fn detect(&self) -> Detection {
        self.0
    }
}

/// One map in a temporary folder, with its own lost-write cache.
pub(crate) struct Bench {
    folder: tempfile::TempDir,
    cache: tempfile::TempDir,
    pub(crate) path: String,
    pub(crate) detection: Detection,
}

impl Bench {
    pub(crate) fn new(text: &str) -> Self {
        let folder = tempfile::tempdir().expect("a temp dir");
        let path = folder.path().join("test.map");
        std::fs::write(&path, text).expect("a map writes");
        Self {
            folder,
            cache: tempfile::tempdir().expect("a temp dir"),
            path: path.display().to_string(),
            detection: Detection::NotRunning,
        }
    }

    /// Run `postretro map <verb> <this map> <rest>…`.
    pub(crate) fn run(&self, verb: &str, rest: &[&str]) -> Output {
        let mut args: Vec<OsString> = vec![OsString::from(&self.path)];
        args.extend(rest.iter().map(OsString::from));
        let detector = Fixed(self.detection);
        let seams = Seams {
            cache: Some(self.cache.path().to_path_buf()),
            detector: &detector,
            prl_build: None,
            stops: Default::default(),
        };
        crate::map::verbs::execute_with(verb, args, &seams)
    }

    /// Run `postretro map <verb> <words>…`, the map among them.
    pub(crate) fn run_words(&self, verb: &str, words: &[String]) -> Output {
        let args = words.iter().map(OsString::from).collect();
        let detector = Fixed(self.detection);
        let seams = Seams {
            cache: Some(self.cache.path().to_path_buf()),
            detector: &detector,
            prl_build: None,
            stops: Default::default(),
        };
        crate::map::verbs::execute_with(verb, args, &seams)
    }

    /// Run `postretro map brush <shape> <this map> <rest>…`.
    pub(crate) fn run_brush(&self, shape: &str, rest: &[&str]) -> Output {
        let mut args: Vec<OsString> = vec![OsString::from(shape), OsString::from(&self.path)];
        args.extend(rest.iter().map(OsString::from));
        let detector = Fixed(self.detection);
        let seams = Seams {
            cache: Some(self.cache.path().to_path_buf()),
            detector: &detector,
            prl_build: None,
            stops: Default::default(),
        };
        crate::map::verbs::execute_with("brush", args, &seams)
    }

    /// Run `postretro map face <command> <this map> <rest>…`.
    pub(crate) fn run_face(&self, command: &str, rest: &[&str]) -> Output {
        let mut args: Vec<OsString> = vec![OsString::from(command), OsString::from(&self.path)];
        args.extend(rest.iter().map(OsString::from));
        let detector = Fixed(self.detection);
        let seams = Seams {
            cache: Some(self.cache.path().to_path_buf()),
            detector: &detector,
            prl_build: None,
            stops: Default::default(),
        };
        crate::map::verbs::execute_with("face", args, &seams)
    }

    /// Run `postretro map apply <this map> <a file holding recipe> <rest>…`.
    pub(crate) fn apply(&self, recipe: &str, rest: &[&str]) -> Output {
        let path = self.folder.path().join("test.recipe");
        std::fs::write(&path, recipe).expect("a recipe writes");
        let path = path.display().to_string();
        let mut words = vec![path.as_str()];
        words.extend(rest);
        self.run("apply", &words)
    }

    /// The cache root its runs keep their lost-write records under.
    pub(crate) fn cache(&self) -> PathBuf {
        self.cache.path().to_path_buf()
    }

    pub(crate) fn text(&self) -> String {
        std::fs::read_to_string(&self.path).expect("the map reads")
    }

    pub(crate) fn replace(&self, text: &str) {
        std::fs::write(&self.path, text).expect("the map writes");
    }

    /// Run `postretro map merge-brushes <this map> <rest>…` with this
    /// bench's lost-write cache and editor detection.
    pub(crate) fn merge_brushes(&self, rest: &[&str]) -> Output {
        let mut args: Vec<OsString> = vec![OsString::from(&self.path)];
        args.extend(rest.iter().map(OsString::from));
        let detector = Fixed(self.detection);
        let seams = Seams {
            cache: Some(self.cache.path().to_path_buf()),
            detector: &detector,
            prl_build: None,
            stops: Default::default(),
        };
        crate::map::merge_brushes::execute_with(args, &seams)
    }

    #[allow(dead_code)]
    pub(crate) fn folder(&self) -> PathBuf {
        self.folder.path().to_path_buf()
    }
}

pub(crate) fn json(output: &Output) -> serde_json::Value {
    serde_json::from_str(&output.stdout)
        .unwrap_or_else(|error| panic!("stdout is one JSON value ({error}): {output:?}"))
}

/// A light the compiler accepts: it carries `_falloff_range` unless
/// `extra` gives one.
pub(super) fn light(number: usize, origin: &str, extra: &[(&str, &str)]) -> String {
    let mut keys = vec![("classname", "light"), ("origin", origin)];
    keys.extend_from_slice(extra);
    if !extra.iter().any(|(key, _)| *key == "_falloff_range") {
        keys.push(("_falloff_range", "256"));
    }
    entity(number, &keys, &[])
}

/// Worldspawn with one brush, then `lights`, numbered from 1.
fn lights(lights: &[(&str, &[(&str, &str)])]) -> String {
    let mut entities = vec![worldspawn(&[plain([0.0; 3], [64.0; 3])])];
    for (number, (origin, keys)) in lights.iter().enumerate() {
        entities.push(light(number + 1, origin, keys));
    }
    map(&entities)
}

/// The lines of `after` that differ from `before`, which must have as
/// many lines: the edit changed values in place and nothing else.
pub(crate) fn changed_lines(before: &str, after: &str) -> Vec<(String, String)> {
    let (old, new): (Vec<_>, Vec<_>) = (before.lines().collect(), after.lines().collect());
    assert_eq!(old.len(), new.len(), "{after}");
    old.iter()
        .zip(&new)
        .filter(|(a, b)| a != b)
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .collect()
}

fn pair(old: &str, new: &str) -> (String, String) {
    (old.to_string(), new.to_string())
}

pub(super) fn assert_refused_unchanged(
    bench: &Bench,
    before: &str,
    output: &Output,
    says: &[&str],
) {
    assert_eq!(output.code, 1, "{output:?}");
    assert_eq!(bench.text(), before, "a refusal writes nothing");
    for text in says {
        assert!(
            output.stderr.contains(text),
            "`{text}` in {}",
            output.stderr
        );
    }
}

#[test]
fn set_relative_ops_scale_each_light_once_refuse_strings_and_add_per_component() {
    let before = lights(&[
        ("0 0 64", &[("light", "100")]),
        ("64 0 64", &[("light", "200")]),
        ("128 0 64", &[("light", "300"), ("_color", "100 100 100")]),
    ]);
    let bench = Bench::new(&before);
    let output = bench.run("set", &["class:light", "--all", "light*=1.5"]);
    assert_eq!(output.code, 0, "{output:?}");
    assert_eq!(
        changed_lines(&before, &bench.text()),
        [
            pair("\"light\" \"100\"", "\"light\" \"150\""),
            pair("\"light\" \"200\"", "\"light\" \"300\""),
            pair("\"light\" \"300\"", "\"light\" \"450\""),
        ]
    );

    let output = bench.run("set", &["light@0,0,64", "label=big"]);
    assert_eq!(output.code, 0, "{output:?}");
    let before = bench.text();
    let output = bench.run("set", &["light@0,0,64", "label*=2"]);
    assert_refused_unchanged(&bench, &before, &output, &["label:big", "\"big\""]);

    let output = bench.run("set", &["light@128,0,64", "_color+=10 20 30"]);
    assert_eq!(output.code, 0, "{output:?}");
    assert!(bench.text().contains("\"_color\" \"110 120 130\""));
}

#[test]
fn set_rounds_integer_and_color255_results() {
    let before = lights(&[
        ("0 0 64", &[("light", "303"), ("_color", "100 100 100")]),
        ("64 0 64", &[("light", "300"), ("_color", "230 200 160")]),
    ]);
    let bench = Bench::new(&before);
    let output = bench.run("set", &["light@0,0,64", "light*=1.5", "_color*=1.1"]);
    assert_eq!(output.code, 0, "{output:?}");
    assert_eq!(
        changed_lines(&before, &bench.text()),
        [
            pair("\"light\" \"303\"", "\"light\" \"455\""),
            pair("\"_color\" \"100 100 100\"", "\"_color\" \"110 110 110\""),
        ]
    );
    assert!(output.stdout.contains("454.5"), "{}", output.stdout);
    assert!(output.stdout.contains("wrote 455"), "{}", output.stdout);

    let before = bench.text();
    let output = bench.run("set", &["light@64,0,64", "_color+=40 40 40"]);
    assert_refused_unchanged(&bench, &before, &output, &["light@64,0,64", "_color"]);
}

#[test]
fn set_relative_op_prints_decimal_without_trailing_zeros() {
    let cases = [
        ("8", "_light_size*=1.1", "8.8"),
        ("0.2", "_light_size+=0.1", "0.3"),
        ("2.50", "_light_size*=2", "5"),
    ];
    for (start, op, end) in cases {
        let bench = Bench::new(&lights(&[("0 0 64", &[("_light_size", start)])]));
        let output = bench.run("set", &["light@0,0,64", op]);
        assert_eq!(output.code, 0, "{output:?}");
        assert!(
            bench.text().contains(&format!("\"_light_size\" \"{end}\"")),
            "{op} on {start}: {}",
            bench.text()
        );
    }
}

#[test]
fn set_assignments_compose_in_order() {
    let bench = Bench::new(&lights(&[("0 0 64", &[])]));
    let output = bench.run("set", &["light@0,0,64", "light=300", "light*=2"]);
    assert_eq!(output.code, 0, "{output:?}");
    assert!(
        bench.text().contains("\"light\" \"600\""),
        "{}",
        bench.text()
    );
}

#[test]
fn set_rounds_each_op_and_refuses_fractional_assignment() {
    let bench = Bench::new(&lights(&[("0 0 64", &[("light", "1")])]));
    let output = bench.run(
        "set",
        &["light@0,0,64", "light=301", "light*=1.5", "light*=2"],
    );
    assert_eq!(output.code, 0, "{output:?}");
    assert!(
        bench.text().contains("\"light\" \"904\""),
        "{}",
        bench.text()
    );
    assert!(output.stdout.contains("451.5"), "{}", output.stdout);
    assert!(output.stdout.contains("wrote 452"), "{}", output.stdout);

    let before = bench.text();
    let output = bench.run("set", &["light@0,0,64", "light=451.5", "light*=2"]);
    assert_refused_unchanged(&bench, &before, &output, &["451.5"]);
}

#[test]
fn set_relative_op_on_missing_key_refuses_naming_default() {
    let before = lights(&[("0 0 64", &[("light", "100")]), ("64 0 64", &[])]);
    let bench = Bench::new(&before);
    let output = bench.run("set", &["class:light", "--all", "light*=1.5"]);
    assert_refused_unchanged(
        &bench,
        &before,
        &output,
        &["light@64,0,64", "default is 300"],
    );
    assert!(!output.stderr.contains("light@0,0,64"), "{}", output.stderr);
}

#[test]
fn unset_missing_key_exits_one_with_close_match_and_refuses_under_all() {
    let before = lights(&[
        ("0 0 64", &[("_light_size", "8")]),
        ("64 0 64", &[("_light_siz", "8")]),
    ]);
    let bench = Bench::new(&before);
    let output = bench.run("unset", &["light@64,0,64", "_light_size"]);
    assert_refused_unchanged(&bench, &before, &output, &["_light_siz`"]);

    let output = bench.run("unset", &["class:light", "--all", "_light_size"]);
    assert_refused_unchanged(&bench, &before, &output, &["light@64,0,64", "did you mean"]);

    let output = bench.run("unset", &["light@0,0,64", "_light_size"]);
    assert_eq!(output.code, 0, "{output:?}");
    assert!(!bench.text().contains("\"_light_size\""));
}

#[test]
fn set_refuses_tool_owned_keys() {
    let before = lights(&[("0 0 64", &[])]);
    let bench = Bench::new(&before);
    for assignment in [
        "classname=info_null",
        "origin=0 0 0",
        "locked=1",
        "_tb_group=3",
    ] {
        let output = bench.run("set", &["light@0,0,64", assignment, "--undeclared"]);
        assert_refused_unchanged(&bench, &before, &output, &["cannot change"]);
    }
    for key in ["classname", "origin", "_tb_layer"] {
        let output = bench.run("unset", &["light@0,0,64", key]);
        assert_refused_unchanged(&bench, &before, &output, &["cannot change"]);
    }
}

#[test]
fn edit_selection_multiplicity_and_exit_statuses() {
    let before = lights(&[("0 0 64", &[]), ("64 0 64", &[])]);
    let bench = Bench::new(&before);
    let output = bench.run("set", &["class:light", "light=200"]);
    assert_refused_unchanged(
        &bench,
        &before,
        &output,
        &["--all", "light@0,0,64", "light@64,0,64"],
    );
    let output = bench.run("set", &["class:info_null", "light=200"]);
    assert_refused_unchanged(&bench, &before, &output, &["nothing matches"]);
    let output = bench.run("set", &["kind:nothing", "light=200"]);
    assert_eq!(output.code, 2, "{output:?}");
    assert_eq!(bench.text(), before);
    let output = bench.run("set", &["light=200"]);
    assert_eq!(output.code, 2, "{output:?}");
}

#[test]
fn wildcard_label_refuses_in_an_edit_and_names_the_glob_form() {
    let before = lights(&[
        ("0 0 64", &[("label", "hall_1")]),
        ("64 0 64", &[("label", "hall_2")]),
        ("128 0 64", &[("label", "attic")]),
    ]);
    let bench = Bench::new(&before);
    for (typed, glob) in [
        ("label:hall_*", "'key:label=hall_*'"),
        ("label:hall_?", "'key:label=hall_?'"),
    ] {
        for (verb, rest) in [
            ("set", vec![typed, "--all", "light=200"]),
            ("move", vec![typed, "--all", "32,0,0"]),
            ("remove", vec![typed, "--all"]),
            ("set", vec!["label:attic", "light=200", "--resolve", typed]),
        ] {
            let output = bench.run(verb, &rest);
            assert_refused_unchanged(&bench, &before, &output, &["nothing matches", glob]);
        }
    }

    let output = bench.run("set", &["key:label=hall_*", "--all", "light=200"]);
    assert_eq!(output.code, 0, "{output:?}");
    assert_eq!(bench.text().matches("\"light\" \"200\"").count(), 2);
}

#[test]
fn a_literal_wildcard_label_selects_alone() {
    let bench = Bench::new(&lights(&[
        ("0 0 64", &[("label", "lamp*"), ("light", "100")]),
        ("64 0 64", &[("label", "lamp_red"), ("light", "150")]),
    ]));
    let before = bench.text();
    let output = bench.run("set", &["label:lamp*", "light=200"]);
    assert_eq!(output.code, 0, "{output:?}");
    assert_eq!(
        changed_lines(&before, &bench.text()),
        [pair("\"light\" \"100\"", "\"light\" \"200\"")]
    );
}

#[test]
fn set_leaves_untouched_nodes_byte_identical() {
    // Odd spacing and comments a reprint would lose.
    let before = "// Game: Generic\r\n// Format: Valve\r\n// entity 0\r\n{\r\n\"classname\" \"worldspawn\"\r\n}\r\n\
        // entity 1\r\n{\r\n\"classname\" \"light\"\r\n\"origin\" \"0 0 64.000\"\r\n\"light\" \"0300\"\r\n}\r\n\
        // entity 2\r\n{\r\n\"classname\" \"light\"\r\n\"origin\" \"64 0 64\"\r\n\"light\" \"100\"\r\n}\r\n";
    let bench = Bench::new(before);
    let output = bench.run("set", &["light@64,0,64", "light=250", "_falloff_range=256"]);
    assert_eq!(output.code, 0, "{output:?}");
    let expected = before.replace(
        "\"light\" \"100\"\r\n}",
        "\"light\" \"250\"\r\n\"_falloff_range\" \"256\"\r\n}",
    );
    assert_eq!(bench.text(), expected);
}

/// The header TrenchBroom 2026.2 writes, `// Generator:` line included.
const GENERATOR_HEADER: &str = "// Game: Generic\n// Format: Valve\n\
    // Generator: TrenchBroom 2026.2 (Build v2026.2 Release Win64)\n";

/// A saved map's entity bodies, from the opening brace, with text a
/// reprint would change: a padded number, an indented key with a tab, a
/// comment between keys, an empty value and spaced face lines. The edits
/// below change only the third, `light@64,0,64`.
fn hand_written_bodies() -> [String; 4] {
    let wall = plain([0.0; 3], [64.0; 3]).replace("wall [", "wall  [");
    let lift = plain([128.0; 3], [192.0; 3]).replace("] 0 1 1", "]  0 1 1");
    [
        format!("{{\n\"classname\" \"worldspawn\"\n\"wad\"  \"\"\n// brush 0\n{{\n{wall}}}\n}}\n"),
        "{\n\"classname\" \"light\"\n// the hall's fill\n\"origin\" \"0 0 64.000\"\n  \"light\"\t\"0300\"\n\"_falloff_range\" \"256\"\n}\n".to_string(),
        "{\n\"classname\" \"light\"\n\"origin\" \"64 0 64\"\n\"name\" \"lamp\"\n\"_color\" \"255 128 0\"\n\"_falloff_range\" \"256\"\n}\n".to_string(),
        format!("{{\n\"classname\" \"kinematic_mover\"\n\"label\" \"lift\"\n// brush 0\n{{\n{lift}}}\n}}\n"),
    ]
}

/// The hand-written map in CRLF, without the body at `skip`, its
/// `// entity N` comments numbered `0..n` as TrenchBroom numbers them.
fn hand_written(skip: Option<usize>) -> String {
    let mut text = GENERATOR_HEADER.to_string();
    let kept = hand_written_bodies()
        .into_iter()
        .enumerate()
        .filter(|(index, _)| Some(*index) != skip)
        .map(|(_, body)| body);
    for (number, body) in kept.enumerate() {
        text.push_str(&format!("// entity {number}\n{body}"));
    }
    text.replace('\n', "\r\n")
}

/// Edit model 3 for `unset`, a rename, `add` and `remove`: every node the
/// verb did not touch prints as read, the `// Generator:` header included;
/// only a removal's renumbered `// entity N` comment changes.
#[test]
fn unset_rename_add_and_remove_leave_untouched_nodes_byte_identical() {
    let before = hand_written(None);
    let header = GENERATOR_HEADER.replace('\n', "\r\n");

    let bench = Bench::new(&before);
    let output = bench.run("unset", &["light@64,0,64", "_color"]);
    assert_eq!(output.code, 0, "{output:?}");
    assert_eq!(
        bench.text(),
        before.replace("\"_color\" \"255 128 0\"\r\n", ""),
        "unset"
    );

    let bench = Bench::new(&before);
    let output = bench.run("set", &["light@64,0,64", "name=beacon", "--undeclared"]);
    assert_eq!(output.code, 0, "{output:?}");
    assert_eq!(
        bench.text(),
        before.replace("\"name\" \"lamp\"", "\"name\" \"beacon\""),
        "rename"
    );

    let bench = Bench::new(&before);
    let output = bench.run(
        "add",
        &["light", "--origin", "0,64,64", "_falloff_range=256"],
    );
    assert_eq!(output.code, 0, "{output:?}");
    let after = bench.text();
    assert!(after.starts_with(&before), "add: {after:?}");
    assert!(
        after[before.len()..].starts_with(
            "// entity 4\r\n{\r\n\"classname\" \"light\"\r\n\"origin\" \"0 64 64\"\r\n"
        ),
        "add: {after:?}"
    );

    let bench = Bench::new(&before);
    let output = bench.run("remove", &["light@64,0,64"]);
    assert_eq!(output.code, 0, "{output:?}");
    let after = bench.text();
    assert_eq!(after, hand_written(Some(2)), "remove");
    assert!(after.starts_with(&header), "remove: {after:?}");
}

#[test]
fn dry_run_prints_real_report_and_writes_nothing() {
    let before = lights(&[("0 0 64", &[("light", "100")])]);
    let bench = Bench::new(&before);
    let dry = bench.run("set", &["light@0,0,64", "light*=2", "--dry-run", "--json"]);
    assert_eq!(dry.code, 0, "{dry:?}");
    assert_eq!(bench.text(), before);
    let real = bench.run("set", &["light@0,0,64", "light*=2", "--json"]);
    assert_eq!(real.code, 0, "{real:?}");
    assert!(bench.text().contains("\"light\" \"200\""));
    let (mut dry, mut real) = (json(&dry), json(&real));
    assert_eq!(dry["dry_run"], true);
    assert_eq!(dry["written"], false);
    assert_eq!(real["written"], true);
    for value in [&mut dry, &mut real] {
        let object = value.as_object_mut().expect("an object");
        object.remove("dry_run");
        object.remove("written");
    }
    assert_eq!(dry, real);
    assert_eq!(real["changed"][0]["old"], "light@0,0,64");
}

#[test]
fn edit_json_report_names_the_file_and_lists_changes_in_diff_entry_shape() {
    let bench = Bench::new(&lights(&[("0 0 64", &[("light", "100")])]));
    let output = bench.run("set", &["light@0,0,64", "light=150", "--json"]);
    let report = json(&output);
    assert_eq!(report["file"], bench.path.as_str());
    let changed = &report["changed"][0];
    assert_eq!(changed["kind"], "entity");
    assert_eq!(changed["new"], "light@0,0,64");
    assert_eq!(changed["keys"][0]["key"], "light");
    assert_eq!(changed["keys"][0]["old"], "100");
    assert_eq!(changed["keys"][0]["new"], "150");
    assert_eq!(report["removed"], serde_json::json!([]));
    assert_eq!(report["added"], serde_json::json!([]));
}

#[test]
fn diff_reads_a_brush_moved_there_and_back_as_unchanged() {
    let text = map(&[worldspawn(&[plain([0.0; 3], [64.0; 3])])]);
    let old = Bench::new(&text);
    let bench = Bench::new(&text);
    let moved = bench.run("move", &["brush[0,0,0..64,64,64]", "16,0,0"]);
    assert_eq!(moved.code, 0, "{moved:?}");
    let back = bench.run("move", &["brush[16,0,0..80,64,64]", "-16,0,0"]);
    assert_eq!(back.code, 0, "{back:?}");
    // Each locked move turned every Valve rotation once; the offsets came
    // back to where they were.
    assert_ne!(bench.text(), text);

    let output = old.run("diff", &[&bench.path, "--json"]);
    assert_eq!(output.code, 0, "{output:?}");
    let report = json(&output);
    for list in ["changed", "removed", "added"] {
        assert_eq!(report[list], serde_json::json!([]), "{list}: {report}");
    }
}

#[test]
fn set_undeclared_key_refuses_with_close_match_unless_asked() {
    let before = lights(&[("0 0 64", &[])]);
    let bench = Bench::new(&before);
    let output = bench.run("set", &["light@0,0,64", "_falloff_rnage=256"]);
    assert_refused_unchanged(
        &bench,
        &before,
        &output,
        &["_falloff_range", "--undeclared"],
    );
    let output = bench.run("set", &["light@0,0,64", "_mine=1", "--undeclared"]);
    assert_eq!(output.code, 0, "{output:?}");
    let output = bench.run("set", &["light@0,0,64", "label=hall_fill"]);
    assert_eq!(output.code, 0, "{output:?}");
    assert!(bench.text().contains("\"label\" \"hall_fill\""));
}

#[test]
fn set_value_forms_refuse_outside_plain_form_and_warn_outside_choices() {
    let before = lights(&[("0 0 64", &[("light", "100")])]);
    let bench = Bench::new(&before);
    for value in [
        "light=451.5",
        "light=bright",
        "_color=256 0 0",
        "_color=1.5 0 0",
        "_color=255.0 0 0",
    ] {
        let output = bench.run("set", &["light@0,0,64", value]);
        assert_refused_unchanged(&bench, &before, &output, &["light@0,0,64"]);
    }
    let output = bench.run("set", &["light@0,0,64", "light=30.0"]);
    assert_refused_unchanged(&bench, &before, &output, &["write 30"]);
    let output = bench.run("set", &["light@0,0,64", "light=-30"]);
    assert_eq!(output.code, 0, "{output:?}");
    assert!(bench.text().contains("\"light\" \"-30\""));

    // `carry_yaw` lists 0 and 1; the light check does not read a mover.
    let bench = Bench::new(&map(&[
        worldspawn(&[]),
        entity(
            1,
            &[("classname", "kinematic_mover"), ("label", "lift")],
            &[plain([0.0; 3], [64.0; 3])],
        ),
    ]));
    let output = bench.run("set", &["label:lift", "carry_yaw=2"]);
    assert_eq!(output.code, 0, "{output:?}");
    assert!(
        bench.text().contains("\"carry_yaw\" \"2\""),
        "written anyway"
    );
    assert!(output.stderr.contains("warning:"), "{}", output.stderr);
}

#[test]
fn set_period_ms_fraction_is_written() {
    let bench = Bench::new(&lights(&[("0 0 64", &[])]));
    let output = bench.run("set", &["light@0,0,64", "period_ms=33.5"]);
    assert_eq!(output.code, 0, "{output:?}");
    assert!(bench.text().contains("\"period_ms\" \"33.5\""));
}

#[test]
fn set_on_undeclared_class_warns_and_writes() {
    let text = map(&[
        worldspawn(&[]),
        entity(1, &[("classname", "mod_thing"), ("origin", "0 0 0")], &[]),
    ]);
    let bench = Bench::new(&text);
    let output = bench.run("set", &["mod_thing@0,0,0", "speed=3"]);
    assert_eq!(output.code, 0, "{output:?}");
    assert!(output.stderr.contains("mod_thing"), "{}", output.stderr);
    assert!(
        output.stderr.contains("not in the engine FGD"),
        "{}",
        output.stderr
    );
    assert!(bench.text().contains("\"speed\" \"3\""));
}

#[test]
fn editor_detection_warns_notes_unavailable_and_still_writes() {
    for (detection, says) in [
        (Detection::Running, Some("TrenchBroom is running")),
        (Detection::NotRunning, None),
        (Detection::Unavailable, Some("detection is unavailable")),
    ] {
        let mut bench = Bench::new(&lights(&[("0 0 64", &[("light", "100")])]));
        bench.detection = detection;
        let output = bench.run("set", &["light@0,0,64", "light=200"]);
        assert_eq!(output.code, 0, "{output:?}");
        assert!(bench.text().contains("\"light\" \"200\""));
        match says {
            Some(text) => assert!(output.stderr.contains(text), "{}", output.stderr),
            None => assert_eq!(output.stderr, ""),
        }
        assert!(output.stdout.contains("Wrote"), "{}", output.stdout);
    }
}

/// O17: a `merge-brushes` write replaces the record a `move` left, so the
/// brush it merged away does not read as an editor's lost write.
#[test]
fn merge_brushes_replaces_lost_write_record() {
    let bench = Bench::new(&map(&[worldspawn(&[
        plain([0.0; 3], [64.0; 3]),
        plain([64.0, 0.0, 0.0], [128.0, 64.0, 64.0]),
    ])]));
    // Both move, so texture lock turns both alike and they stay mergeable.
    let moved = bench.run("move", &["kind:brush", "--all", "0,0,64"]);
    assert_eq!(moved.code, 0, "{moved:?}");
    let merged = bench.merge_brushes(&[]);
    assert_eq!(merged.code, 0, "{merged:?}");
    assert!(
        bench.text().matches('{').count() == 2,
        "the moved brushes merged: {}",
        bench.text()
    );
    let next = bench.run("ls", &[]);
    assert_eq!(next.code, 0, "{next:?}");
    assert!(!next.stderr.contains("warning"), "{}", next.stderr);
    let shown = bench.run("show", &["brush[0,0,64..128,64,128]"]);
    assert_eq!(shown.code, 0, "{shown:?}");
    assert_eq!(shown.stderr, "", "no lost-write warning after the merge");
}

fn note(number: usize, label: &str, origin: &str) -> String {
    entity(
        number,
        &[
            ("classname", "map_note"),
            ("origin", origin),
            ("label", label),
            ("text", "fix this"),
        ],
        &[],
    )
}

fn warnings(report: &serde_json::Value) -> Vec<String> {
    report["warnings"]
        .as_array()
        .expect("a warnings list")
        .iter()
        .map(|warning| warning.as_str().expect("a string").to_string())
        .collect()
}

/// A merge that drops a brush ahead of other objects records each object
/// against itself, not against whatever took its place in a fresh parse: a
/// later editor save that changes only the light warns of nothing, and a
/// save from before the merge reads as a revert of all of it.
#[test]
fn merge_brushes_records_each_object_against_itself() {
    let bench = Bench::new(&map(&[
        worldspawn(&[
            plain([0.0; 3], [64.0; 3]),
            plain([64.0, 0.0, 0.0], [128.0, 64.0, 64.0]),
            plain([0.0, 0.0, 128.0], [64.0, 64.0, 192.0]),
        ]),
        light(1, "0 0 256", &[("light", "100")]),
    ]));
    let set = bench.run("set", &["light@0,0,256", "light=120"]);
    assert_eq!(set.code, 0, "{set:?}");
    let unmerged = bench.text();
    let merged = bench.merge_brushes(&[]);
    assert_eq!(merged.code, 0, "{merged:?}");
    assert_eq!(merged.stderr, "", "{merged:?}");
    let written = bench.text();
    assert_eq!(written.matches('{').count(), 4, "one merge: {written}");

    bench.replace(&written.replace("\"light\" \"120\"", "\"light\" \"150\""));
    let output = bench.run("ls", &[]);
    assert_eq!(output.code, 0, "{output:?}");
    assert_eq!(output.stderr, "", "the merge is all there");

    bench.replace(&unmerged);
    let output = bench.run("ls", &[]);
    assert!(
        output
            .stderr
            .contains("the file looks saved or checked out"),
        "{}",
        output.stderr
    );
    assert!(
        !output.stderr.contains("part of the last write"),
        "{}",
        output.stderr
    );
}

/// A brush entity moved keeps its keys: the record holds its brush alone,
/// so a checkout from before the move reads as a revert of the whole write.
#[test]
fn lost_write_record_leaves_out_an_entity_whose_keys_did_not_change() {
    let before = map(&[
        worldspawn(&[]),
        entity(
            1,
            &[("classname", "kinematic_mover"), ("label", "lift")],
            &[plain([0.0; 3], [64.0; 3])],
        ),
    ]);
    let bench = Bench::new(&before);
    let moved = bench.run("move", &["label:lift", "0,0,16"]);
    assert_eq!(moved.code, 0, "{moved:?}");
    bench.replace(&before);
    let output = bench.run("ls", &[]);
    assert!(
        output
            .stderr
            .contains("the file looks saved or checked out"),
        "{}",
        output.stderr
    );
    assert!(
        !output.stderr.contains("part of the last write"),
        "{}",
        output.stderr
    );
}

#[test]
fn merge_brushes_warns_of_a_lost_write_and_a_running_editor() {
    let start = map(&[
        worldspawn(&[
            plain([0.0; 3], [64.0; 3]),
            plain([64.0, 0.0, 0.0], [128.0, 64.0, 64.0]),
        ]),
        light(1, "0 0 128", &[("light", "100")]),
    ]);
    let mut bench = Bench::new(&start);
    let set = bench.run("set", &["light@0,0,128", "light=200"]);
    assert_eq!(set.code, 0, "{set:?}");
    // A save from before the edit drops it.
    bench.replace(&start);

    let check = bench.merge_brushes(&["--check"]);
    assert_eq!(check.code, 1, "{check:?}");
    assert!(
        check
            .stderr
            .starts_with(&format!("postretro map: {}: warning: ", bench.path)),
        "{}",
        check.stderr
    );
    assert!(
        check.stderr.contains("missing or reverted"),
        "{}",
        check.stderr
    );

    let check = bench.merge_brushes(&["--check", "--json"]);
    assert_eq!(check.code, 1, "{check:?}");
    assert!(
        check.stderr.contains("missing or reverted"),
        "{}",
        check.stderr
    );
    let listed = warnings(&json(&check));
    assert_eq!(listed.len(), 2, "the warning and its note: {listed:?}");
    assert!(
        listed[0].starts_with("warning: the last write by postretro map is missing or reverted"),
        "{listed:?}"
    );
    assert!(listed[0].contains("light@0,0,128"), "{listed:?}");

    bench.detection = Detection::Running;
    let merged = bench.merge_brushes(&["--json"]);
    assert_eq!(merged.code, 0, "{merged:?}");
    assert!(
        merged.stderr.contains("missing or reverted"),
        "{}",
        merged.stderr
    );
    assert!(
        merged.stderr.contains("TrenchBroom is running"),
        "{}",
        merged.stderr
    );
    let report = json(&merged);
    assert_eq!(report["written"], true);
    let listed = warnings(&report);
    assert!(listed[0].contains("missing or reverted"), "{listed:?}");
    assert!(
        listed
            .last()
            .is_some_and(|warning| warning.contains("TrenchBroom is running")),
        "{listed:?}"
    );

    // Text mode: the notice on stderr, the write on stdout.
    let mut bench = Bench::new(&start);
    bench.detection = Detection::Running;
    let merged = bench.merge_brushes(&[]);
    assert_eq!(merged.code, 0, "{merged:?}");
    assert!(
        merged.stderr.contains(&format!(
            "postretro map: {}: warning: TrenchBroom is running",
            bench.path
        )),
        "{}",
        merged.stderr
    );
    assert!(merged.stdout.contains("Wrote"), "{}", merged.stdout);
}

#[test]
fn edit_json_lists_a_lost_write_among_its_warnings() {
    let start = lights(&[("0 0 64", &[("light", "100")])]);
    let bench = Bench::new(&start);
    let set = bench.run("set", &["light@0,0,64", "light=200"]);
    assert_eq!(set.code, 0, "{set:?}");
    bench.replace(&start);

    let output = bench.run("set", &["light@0,0,64", "light=300", "--json"]);
    assert_eq!(output.code, 0, "{output:?}");
    assert!(
        output.stderr.contains("missing or reverted"),
        "{}",
        output.stderr
    );
    let listed = warnings(&json(&output));
    assert!(
        listed[0].starts_with("warning: the last write by postretro map is missing or reverted"),
        "{listed:?}"
    );
    assert!(
        listed[0].contains("\n  changed: light@0,0,64"),
        "{listed:?}"
    );
    assert!(
        listed[1].starts_with("note: this is information, not an error"),
        "{listed:?}"
    );
}

#[test]
fn an_option_selection_refusal_joins_the_runs_other_problems() {
    let before = lights(&[("0 0 64", &[])]);
    let bench = Bench::new(&before);
    let output = bench.run(
        "set",
        &[
            "light@0,0,64",
            "_falloff_rnage=256",
            "--resolve",
            "label:nothing",
        ],
    );
    assert_refused_unchanged(
        &bench,
        &before,
        &output,
        &["--undeclared", "--resolve: nothing matches `label:nothing`"],
    );
}

#[test]
fn add_into_refusal_joins_the_runs_other_problems() {
    let before = lights(&[("0 0 64", &[])]);
    let bench = Bench::new(&before);
    let output = bench.run(
        "add",
        &[
            "light",
            "--origin",
            "0,0,128",
            "_falloff_rnage=256",
            "--into",
            "label:nothing",
        ],
    );
    assert_refused_unchanged(
        &bench,
        &before,
        &output,
        &["--undeclared", "--into: nothing matches `label:nothing`"],
    );
}

#[test]
fn add_into_matching_several_objects_does_not_offer_all() {
    let before = map(&[
        worldspawn(&[]),
        note(1, "first", "0 0 96"),
        note(2, "second", "0 0 128"),
    ]);
    let bench = Bench::new(&before);
    let output = bench.run(
        "add",
        &["light", "--origin", "0,0,64", "--into", "class:map_note"],
    );
    assert_refused_unchanged(
        &bench,
        &before,
        &output,
        &["--into: `class:map_note` matches 2 objects; name one"],
    );
    assert!(!output.stderr.contains("--all"), "{}", output.stderr);
}

#[test]
fn an_option_matching_several_objects_asks_for_one_without_offering_all() {
    let before = map(&[
        worldspawn(&[]),
        light(1, "0 0 64", &[]),
        note(2, "first", "0 0 96"),
        note(3, "second", "0 0 128"),
    ]);
    let bench = Bench::new(&before);
    let output = bench.run(
        "set",
        &["light@0,0,64", "light=200", "--resolve", "class:map_note"],
    );
    assert_refused_unchanged(
        &bench,
        &before,
        &output,
        &[
            "--resolve: `class:map_note` matches 2 objects; name one",
            "label:first",
            "label:second",
        ],
    );
    assert!(!output.stderr.contains("--all"), "{}", output.stderr);
}

#[test]
fn lost_write_kept_dropped_refused_dry_run() {
    let start = lights(&[
        ("0 0 64", &[("light", "100")]),
        ("64 0 64", &[("light", "100")]),
    ]);
    let bench = Bench::new(&start);
    assert_eq!(
        bench
            .run("set", &["class:light", "--all", "light=200"])
            .code,
        0
    );
    let written = bench.text();

    // O4: saved again with the edit kept and another object changed.
    bench.replace(&format!("{written}// a comment an editor would drop\n"));
    let output = bench.run("ls", &[]);
    assert!(!output.stderr.contains("warning"), "{}", output.stderr);

    // O5: a save that drops part of the edit names only that part.
    let partial = written.replacen("\"light\" \"200\"", "\"light\" \"100\"", 1);
    bench.replace(&partial);
    let output = bench.run("get", &["light@64,0,64", "light"]);
    assert!(
        output.stderr.contains("part of the last write"),
        "{}",
        output.stderr
    );
    assert!(output.stderr.contains("light@0,0,64"), "{}", output.stderr);
    assert!(
        !output.stderr.contains("light@64,0,64"),
        "{}",
        output.stderr
    );

    // O6: a refused run and a dry run leave the record; the warning repeats.
    let refused = bench.run("set", &["light@0,0,64", "light=1.5"]);
    assert_eq!(refused.code, 1);
    assert!(
        refused.stderr.contains("part of the last write"),
        "{}",
        refused.stderr
    );
    let dry = bench.run("set", &["light@0,0,64", "light=300", "--dry-run"]);
    assert!(
        dry.stderr.contains("part of the last write"),
        "{}",
        dry.stderr
    );
    assert!(
        bench
            .run("ls", &[])
            .stderr
            .contains("part of the last write")
    );

    // O7: a write warns once more, then replaces the record.
    let write = bench.run("set", &["light@0,0,64", "light=300"]);
    assert_eq!(write.code, 0, "{write:?}");
    assert!(
        write.stderr.contains("part of the last write"),
        "{}",
        write.stderr
    );
    assert_eq!(bench.run("ls", &[]).stderr, "");

    // A checkout from before the write warns as missing or reverted.
    bench.replace(&partial);
    let output = bench.run("ls", &[]);
    assert!(
        output.stderr.contains("missing or reverted"),
        "{}",
        output.stderr
    );
}
