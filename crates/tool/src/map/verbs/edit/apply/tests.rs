//! `apply` as a caller sees it: what a recipe writes against its lines run
//! one at a time, what stops it, and what its report says.
//!
//! See: context/lib/testing_guide.md

use super::recipe::words;
use crate::map::output::Output;
use crate::map::test_maps::{entity, map, plain, worldspawn};
use crate::map::verbs::args::map_place;
use crate::map::verbs::edit::face_carry_tests::in_mod;
use crate::map::verbs::edit::tests::{Bench, json};

/// A world box, a lamp of one light and one brush in a group, a door with a
/// trigger that names it, and a locked region away from them all.
fn hall() -> String {
    map(&[
        worldspawn(&[
            plain([0.0, 0.0, -16.0], [512.0, 512.0, 0.0]),
            plain([0.0, 0.0, 256.0], [512.0, 512.0, 272.0]),
        ]),
        entity(
            1,
            &[
                ("classname", "func_group"),
                ("_tb_type", "_tb_group"),
                ("_tb_name", "lamp"),
                ("_tb_id", "1"),
            ],
            &[plain([0.0, 0.0, 0.0], [16.0, 16.0, 16.0])],
        ),
        entity(
            2,
            &[
                ("classname", "light"),
                ("origin", "8 8 24"),
                ("label", "bulb"),
                ("light", "300"),
                ("_falloff_range", "256"),
                ("_tb_group", "1"),
            ],
            &[],
        ),
        entity(
            3,
            &[
                ("classname", "kinematic_mover"),
                ("name", "door"),
                ("label", "the_door"),
            ],
            &[plain([128.0, 0.0, 0.0], [192.0, 16.0, 64.0])],
        ),
        entity(
            4,
            &[
                ("classname", "mod_trigger"),
                ("origin", "256 0 0"),
                ("label", "lever"),
                ("target", "door"),
            ],
            &[],
        ),
        entity(
            5,
            &[
                ("classname", "map_region"),
                ("name", "vault"),
                ("locked", "1"),
            ],
            &[plain([1024.0, 0.0, 0.0], [1152.0, 128.0, 128.0])],
        ),
        entity(
            6,
            &[
                ("classname", "mod_trigger"),
                ("origin", "1088 64 64"),
                ("label", "safe"),
            ],
            &[],
        ),
    ])
}

#[track_caller]
fn ok(output: &Output) {
    assert_eq!(output.code, 0, "{output:?}");
}

/// The one texture whose size a recipe here reads.
const SIZED: &[&str] = &["trim/edge"];

/// `before` in a mod with that texture and a prefab `lamp`.
fn hall_in_mod(before: &str) -> (tempfile::TempDir, Bench) {
    let (root, bench) = in_mod(before, SIZED);
    let prefab = map(&[
        worldspawn(&[]),
        entity(
            1,
            &[
                ("classname", "light"),
                ("origin", "0 0 16"),
                ("label", "glow"),
                ("light", "300"),
                ("_falloff_range", "256"),
                ("_tb_protected_properties", "light"),
            ],
            &[],
        ),
    ]);
    let folder = root.path().join("prefabs");
    std::fs::create_dir_all(&folder).expect("prefabs");
    std::fs::write(folder.join("lamp.prefab.map"), prefab).expect("the prefab writes");
    (root, bench)
}

/// The map after `lines`, each run as a command of its own.
#[track_caller]
fn singly(before: &str, lines: &str) -> String {
    let (_root, bench) = hall_in_mod(before);
    for line in lines.lines() {
        let mut words = words(line).expect("the line splits");
        if words.is_empty() {
            continue;
        }
        let verb = words.remove(0);
        words.insert(map_place(&verb).min(words.len()), bench.path.clone());
        let output = bench.run_words(&verb, &words);
        assert_eq!(output.code, 0, "{line}: {output:?}");
    }
    bench.text()
}

/// The map after `recipe`, which must write.
#[track_caller]
fn applied(before: &str, recipe: &str) -> String {
    let (_root, bench) = hall_in_mod(before);
    ok(&bench.apply(recipe, &[]));
    bench.text()
}

/// `recipe` refuses, says each of `says`, and leaves the map alone.
#[track_caller]
fn refused(before: &str, recipe: &str, says: &[&str]) {
    stopped(before, recipe, 1, says);
}

#[track_caller]
fn stopped(before: &str, recipe: &str, code: i32, says: &[&str]) {
    let bench = Bench::new(before);
    let output = bench.apply(recipe, &[]);
    assert_eq!(output.code, code, "{output:?}");
    assert_eq!(bench.text(), before, "nothing is written");
    for text in says {
        assert!(
            output.stderr.contains(text),
            "`{text}` in {}",
            output.stderr
        );
    }
}

/// What each name holds at the end, by descriptor.
fn names(before: &str, recipe: &str) -> serde_json::Value {
    let bench = Bench::new(before);
    let output = bench.apply(recipe, &["--json"]);
    ok(&output);
    json(&output)["names"].clone()
}

/// The first slice: a brush made, cut in two, and one piece's face pushed,
/// as one write and as three.
#[test]
fn a_brush_made_cut_and_pushed_writes_what_three_runs_write() {
    let recipe = "\
brush box 64,64,0..128,128,64 --texture metal/plate
clip 'brush[64,64,0..128,128,64]' z=32 --keep both
push 'brush[64,64,0..128,128,32]:+x' 16
";
    let one = applied(&hall(), recipe);
    assert_eq!(one, singly(&hall(), recipe));
    assert_ne!(one, hall());
}

/// Every verb `apply` takes, each face and brush form among them.
const EVERY_VERB: &str = "\
# a hall, every verb once
set label:lever 'message=mind the gap' target=door
unset label:lever message
add light --origin 300,300,64 label=spare light=200 _falloff_range=128
add map_note --origin 300,300,80 'text=two words  here'
move label:spare 0,0,16
protect label:spare light
protect label:spare _falloff_range
unprotect label:spare light
brush box 64,64,0..128,128,64 --texture metal/plate
brush ramp 200,200,0..264,264,32 --rise +x --texture metal/plate
brush stairs 200,300,0..264,364,32 --rise +x --steps 2 --texture metal/plate
brush cylinder 300,400,0..364,464,64 --axis z --sides 8 --texture metal/plate
brush convex 400,64,0 464,64,0 400,128,0 400,64,64 --texture metal/plate
brush room 600,0,0..700,100,96 --wall 8 --texture metal/plate
clip 'brush[64,64,0..128,128,64]' z=32 --keep both
push 'brush[64,64,0..128,128,32]:+x' 16
brush box 64,64,16..96,96,48 --texture metal/cutter
carve 'brush[64,64,0..144,128,32]' --cutter 'brush[64,64,16..96,96,48]'
brush box 80,80,40..96,96,96 --texture metal/cutter
intersect 'brush[64,64,32..128,128,64]' --cutter 'brush[80,80,40..96,96,96]'
retexture 'brush[80,80,40..96,96,64]' trim/edge
face set 'brush[80,80,40..96,96,64]:+z' offset=8,8
face align 'brush[80,80,40..96,96,64]:+x' reset
face align 'brush[80,80,40..96,96,64]:+y' fit 1,1
face copy 'brush[80,80,40..96,96,64]:+x' 'brush[80,80,40..96,96,64]:-x'
group label:spare --name niche
layer --name lights
put group#2 --into layer#3
clone group#1 --linked --by 0,64,0
clone group#1 --by 0,128,0
rotate group#4 90 --about 8,72,0
mirror group#5 x --about 8
unlink group#4
ungroup group#5
remove label:the_door label:lever --resolve map_note@300,300,80
place lamp --at 900,900,0 glow.light=450
";

/// The names of the verbs in `recipe`.
fn verbs_in(recipe: &str) -> Vec<String> {
    recipe
        .lines()
        .filter_map(|line| words(line).expect("the line splits").into_iter().next())
        .collect()
}

#[test]
fn a_recipe_of_every_verb_writes_what_its_lines_write_run_singly() {
    let taken = super::super::EDIT_VERBS.iter().filter(|verb| {
        ![
            "new",
            "rename-texture",
            "apply",
            "extract",
            "update-prefabs",
        ]
        .contains(verb)
    });
    let covered = verbs_in(EVERY_VERB);
    for verb in taken {
        assert!(
            covered.iter().any(|held| held == verb),
            "`{verb}` is not covered"
        );
    }
    let one = applied(&hall(), EVERY_VERB);
    assert_eq!(one, singly(&hall(), EVERY_VERB));
    let crlf = EVERY_VERB.replace('\n', "\r\n");
    assert_eq!(applied(&hall(), &crlf), one);
}

/// `text` as hands and other tools leave a map: comments of their own, nodes
/// without a number or misnumbered, and no line ending after the last brace.
fn untidy(text: &str) -> String {
    text.replacen("// entity 1\n", "// the lamp\n\n// entity 41\n", 1)
        .replacen("// entity 3\n", "", 1)
        .replacen("// entity 4\n", "// entity 4\n// entity 4\n", 1)
        .replacen("// brush 0\n", "// floor\n// brush 0\n", 1)
        .replacen("// brush 1\n", "  // brush 01 \n", 1)
        .trim_end()
        .to_string()
}

/// Each line rereads only what it changed; a run alone rereads the file.
#[test]
fn a_recipe_over_an_untidy_map_writes_what_its_lines_write_run_singly() {
    let untidy = untidy(&hall());
    // Near half the lines in each ending, so an edit can turn which is most.
    let mixed = |crlf: usize| -> String {
        let lines = untidy.split_inclusive('\n').enumerate();
        lines
            .map(|(at, line)| match at < crlf {
                true => line.replace('\n', "\r\n"),
                false => line.to_string(),
            })
            .collect()
    };
    let half = untidy.lines().count() / 2;
    let maps = [untidy.clone(), untidy.replace('\n', "\r\n")];
    for before in maps.into_iter().chain((half - 6..half + 6).map(mixed)) {
        assert_eq!(applied(&before, EVERY_VERB), singly(&before, EVERY_VERB));
    }
}

/// What a removal leaves can read otherwise than it did: the text before
/// the removed node, and which line ending most lines take.
#[test]
fn a_line_after_a_removal_reads_the_map_the_removal_wrote() {
    // The lever's stray comment comes to number the region, which had no
    // number: the map is numbered throughout again, so the next line
    // renumbers it.
    let commented = hall()
        .replacen("// entity 4\n", "// entity 4\n// entity 4\n", 1)
        .replacen("// entity 5\n", "", 1)
        .replacen("\"locked\" \"1\"\n", "", 1);
    let recipe = "\
remove label:lever label:safe
remove label:the_door
";
    let written = applied(&commented, recipe);
    assert_eq!(written, singly(&commented, recipe));
    assert!(
        written.contains("// entity 3\n{\n\"classname\" \"map_region\""),
        "{written}"
    );

    // CRLF through the door: most lines by two, until the door goes.
    let (crlf, lf) = hall()
        .replacen("\"target\" \"door\"\n", "", 1)
        .split_once("// entity 4\n")
        .map(|(crlf, lf)| (crlf.replace('\n', "\r\n"), format!("// entity 4\n{lf}")))
        .expect("the hall has a lever");
    let notes = "// a note\n".repeat(crlf.lines().count() - lf.lines().count() - 2);
    let recipe = "\
remove label:the_door label:bulb
add light --origin 300,300,64 label=spare light=200 _falloff_range=128
";
    let before = crlf + &lf + &notes;
    let written = applied(&before, recipe);
    assert_eq!(written, singly(&before, recipe));
    assert!(written.contains("\"label\" \"spare\"\n"), "{written:?}");
}

/// A value of many lines, rewritten, keeps the file's line endings, so the
/// next line's new text takes them too.
#[test]
fn a_rewritten_value_of_many_lines_keeps_the_files_line_endings() {
    let many = format!("\"tar\nget\" \"door x{}\"", " \n y".repeat(200));
    let long = hall().replace("\"target\" \"door\"", &many);
    assert_ne!(long, hall());
    let long = long.replace('\n', "\r\n");
    let recipe = "\
set label:the_door name=gate --with-refs
add light --origin 300,0,64 label=new light=300 _falloff_range=64
";
    let text = applied(&long, recipe);
    assert_eq!(text, singly(&long, recipe));
    assert!(text.contains("\"gate x"));
    assert_eq!(text.matches('\n').count(), text.matches("\r\n").count());
}

/// The text before an entity stays where it was when the entity moves up,
/// though the file's last line has no ending.
#[test]
fn text_left_at_the_end_starts_a_line_of_its_own() {
    for left in ["\n", "// my lamp\n", "// my lamp\n\n"] {
        let lamp = "{\n\"classname\" \"light\"\n\"origin\" \"300 0 64\"\n\"label\" \"last\"\n\
                    \"light\" \"9\"\n\"_falloff_range\" \"64\"\n}";
        let before = format!("{}{left}{lamp}", hall());
        let recipe = "\
group label:last --name g
add light --origin 300,0,96 label=new light=300 _falloff_range=64
clone group:g --linked --by 0,0,8
";
        assert_eq!(
            applied(&before, recipe),
            singly(&before, recipe),
            "{left:?}"
        );
    }
}

#[test]
fn suffixes_and_comments_follow_line_by_line() {
    // Two lights at one point tie; removing the first leaves the second
    // without a suffix, and the next line names it so.
    let recipe = "\
add light --origin 300,0,64 light=1 _falloff_range=128
add light --origin 300,0,64 light=2 _falloff_range=128
remove 'light@300,0,64~1'
set light@300,0,64 light=5
";
    assert_eq!(applied(&hall(), recipe), singly(&hall(), recipe));
}

#[test]
fn a_refusal_or_a_malformed_line_writes_nothing() {
    let good = "set label:lever message=hi\n";
    refused(
        &hall(),
        &format!("{good}remove label:nobody"),
        &[
            "test.map: line 2: nothing matches `label:nobody`",
            "nothing written; line 2 names",
        ],
    );
    // Said once where the verb says it, and not of a line that never ran.
    let said = |recipe: &str, code: i32| {
        let output = Bench::new(&hall()).apply(recipe, &[]);
        assert_eq!(output.code, code, "{output:?}");
        output.stderr
    };
    let own = said("set label:bulb _falloff_rnge=5", 1);
    assert_eq!(own.matches("nothing written").count(), 1, "{own}");
    assert!(own.contains("  line 1 names objects"), "{own}");
    let unread = said("find label:lever", 1);
    assert!(!unread.contains("names objects"), "{unread}");
    stopped(
        &hall(),
        &format!("remove label:nobody\n{good}move label:lever\n"),
        2,
        &["test.recipe: line 3: move"],
    );
    stopped(
        &hall(),
        &format!("{good}set label:lever a=b --dry-run"),
        2,
        &["line 2"],
    );
    refused(
        &hall(),
        &format!("{good}find label:lever"),
        &["line 2: ", "run it alone"],
    );
    let bench = Bench::new(&hall());
    let output = bench.apply(&format!("{good}remove label:nobody"), &["--json"]);
    let error = json(&output)["error"].clone();
    assert_eq!(
        (error["kind"].as_str(), error["line"].as_u64()),
        (Some("refused"), Some(2))
    );
}

#[test]
fn a_dry_run_reports_and_writes_nothing() {
    let bench = Bench::new(&hall());
    let output = bench.apply("remove label:lever", &["--dry-run"]);
    ok(&output);
    assert_eq!(bench.text(), hall());
    assert!(output.stdout.contains("Dry run;"), "{}", output.stdout);
}

#[test]
fn references_are_judged_on_the_last_map() {
    let rename = "set label:the_door name=gate\n";
    let repaired = applied(&hall(), &format!("{rename}set label:lever target=gate"));
    assert!(repaired.contains("\"target\" \"gate\""));
    refused(
        &hall(),
        &format!("{rename}set label:lever message=hi"),
        &[
            "line 1: renaming `door` to `gate`",
            "label:lever: target = door",
        ],
    );
    // Dropped with its trigger, or its trigger gone later.
    applied(&hall(), "remove label:the_door\nremove label:lever");
    refused(
        &hall(),
        "remove label:the_door\nset label:lever message=hi",
        &[
            "line 1: label:the_door no longer carries `door`",
            "target = door",
        ],
    );
    // A name one line adds, a second refers to and a third drops.
    refused(
        &hall(),
        "set label:safe name=vent --force-lock\nset label:lever target=vent\n\
         unset label:safe name --force-lock",
        &[
            "line 3: label:safe no longer carries `vent`",
            "target = vent",
        ],
    );
    // Renamed twice: --with-refs on one line rewrites that line's alone.
    refused(
        &hall(),
        "set label:the_door name=gate --with-refs\nset label:the_door name=hatch",
        &[
            "line 2: renaming `gate` to `hatch`",
            "label:lever: target = gate",
        ],
    );
    let twice = "set label:the_door name=gate --with-refs\n\
                 set label:the_door name=hatch --with-refs";
    assert!(applied(&hall(), twice).contains("\"target\" \"hatch\""));
    // A copy of a broken reference is as broken.
    refused(
        &hall(),
        &format!("{rename}clone label:lever --by 64,0,0\nset mod_trigger@256,0,0 target=gate"),
        &["line 1: renaming", "target = door"],
    );
}

/// A reference a later line made to a name the recipe took is one more it
/// leaves dangling, though it is none the taking broke.
#[test]
fn a_reference_made_to_a_name_a_line_took_refuses() {
    let rename = "set label:the_door name=gate\n";
    let bare = "unset label:lever target\n";
    let named = "set label:lever target=door";
    refused(
        &hall(),
        &format!("{rename}{bare}set label:lever landmark=door --undeclared"),
        &[
            "line 1: renaming `door` to `gate` on label:the_door",
            "a later line made label:lever: landmark = door",
        ],
    );
    refused(
        &hall(),
        &format!(
            "{rename}remove label:lever\nadd mod_trigger --origin 256,0,0 label=lever target=door"
        ),
        &["line 1: renaming `door` to `gate`", "= door"],
    );
    // Nothing named it when it went, the last time it went: the reference is
    // the author's own.
    applied(&hall(), &format!("{bare}{rename}{named}"));
    applied(
        &hall(),
        &format!("{rename}set label:the_door name=door\n{bare}{rename}{named}"),
    );
    // An owner another line relabelled is named as the map on disk has it.
    refused(
        &hall(),
        "set label:the_door label=x\nset label:x name=gate",
        &["line 2: renaming `door` to `gate` on label:the_door"],
    );
}

#[test]
fn what_later_lines_undo_is_not_told() {
    let bench = Bench::new(&hall());
    let back = "set label:the_door name=gate\nset label:the_door name=door\n";
    let made = "b = brush box 64,64,0..96,96,32 --texture zz/plain\nremove @b\n";
    let named = "add mod_trigger --origin 0,0,300 target=door\n";
    let output = bench.apply(&format!("{back}{named}{made}"), &[]);
    ok(&output);
    for said in ["left ", "new faces", "zz/plain"] {
        assert!(!output.stdout.contains(said), "{}", output.stdout);
    }
    let kept = bench.apply(made.lines().next().expect("a line"), &[]);
    assert!(kept.stdout.contains("zz/plain: scale"), "{}", kept.stdout);
}

#[test]
fn a_reference_the_author_left_dangling_does_not_refuse() {
    let dangling = hall().replace("\"target\" \"door\"", "\"target\" \"attic\"");
    applied(
        &dangling,
        "set label:safe name=attic --force-lock\nunset label:safe name --force-lock",
    );
    applied(&dangling, "remove label:the_door");
}

#[test]
fn lights_are_judged_on_the_last_map() {
    let add = "add light --origin 300,0,64 label=new light=300\n";
    let completed = applied(&hall(), &format!("{add}set label:new _falloff_range=64"));
    assert!(completed.contains("\"_falloff_range\" \"64\""));
    refused(
        &hall(),
        &format!("{add}set label:lever message=hi"),
        &["line 1: ", "the compiler refuses this light"],
    );
    // The line that broke it answers for it, not a later one that touched it.
    refused(
        &hall(),
        "set label:bulb light=250\nunset label:bulb _falloff_range\nset label:bulb light=200",
        &["line 2: label:bulb: the compiler refuses this light"],
    );
    // One that mends a fault and makes another answers for that one.
    refused(
        &hall(),
        "unset label:bulb _falloff_range\nset label:bulb _falloff_range=0",
        &["line 2: label:bulb: the compiler refuses this light"],
    );
}

#[test]
fn a_force_lock_covers_its_own_line() {
    let forced = "set label:safe message=a --force-lock\n";
    let written = applied(&hall(), forced);
    assert!(written.contains("\"message\" \"a\""));
    refused(
        &hall(),
        &format!("{forced}set label:safe message=b"),
        &["line 2: ", "locked region"],
    );
    let bench = Bench::new(&hall());
    let output = bench.apply(forced, &[]);
    assert!(
        output
            .stdout
            .contains("note: line 1: label:safe: changed inside"),
        "{output:?}"
    );
}

const ROW: &str = "row = clone group:lamp --by 0,64,0 --count 3\n";

#[test]
fn a_name_holds_the_outermost_objects_its_line_made() {
    assert_eq!(
        names(&hall(), ROW)["row"],
        serde_json::json!(["group#2", "group#3", "group#4"])
    );
    assert_eq!(
        names(&hall(), &format!("{ROW}remove group#3"))["row"],
        serde_json::json!(["group#2", "group#4"])
    );
    refused(
        &hall(),
        &format!("{ROW}remove @row\nmove @row 1,0,0"),
        &["line 3: ", "holds nothing"],
    );
    // Every group of the row, with no --all.
    let moved = applied(&hall(), &format!("{ROW}move @row 64,0,0"));
    let singles = "clone group:lamp --by 0,64,0 --count 3\nmove group#2 group#3 group#4 64,0,0";
    assert_eq!(moved, singly(&hall(), singles));
}

#[test]
fn a_name_holds_the_pieces_of_what_a_line_cut() {
    let bricks = "bricks = clone 'brush[0,0,0..16,16,16]' --by 64,0,0 --count 2\n";
    let cut = format!("{bricks}clip 'brush[64,0,0..80,16,16]' z=8 --keep both\n");
    let held = names(&hall(), &cut)["bricks"].clone();
    assert_eq!(
        held,
        serde_json::json!([
            "brush[64,0,0..80,16,8]",
            "brush[64,0,8..80,16,16]",
            "brush[128,0,0..144,16,16]"
        ])
    );
    let again = format!("{cut}clip 'brush[64,0,0..80,16,8]' x=72 --keep both\n");
    let held = names(&hall(), &again)["bricks"].clone();
    assert_eq!(held.as_array().map(Vec::len), Some(4), "{held}");
    // All four at once, with no --all.
    let gone = applied(&hall(), &format!("{again}remove @bricks"));
    assert_eq!(
        gone.matches("// brush").count(),
        hall().matches("// brush").count()
    );
    assert_eq!(gone, hall());
}

/// A group whose brush is cut stays the name's, with its pieces inside; one
/// cut alone gives the name its pieces.
#[test]
fn a_row_of_groups_keeps_its_name_through_cuts() {
    let cut = format!("{ROW}clip 'brush[0,64,0..16,80,16]' z=8 --keep both\n");
    assert_eq!(
        names(&hall(), &cut)["row"],
        serde_json::json!(["group#2", "group#3", "group#4"])
    );
    let moved = applied(&hall(), &format!("{cut}move @row 0,0,64\nremove @row"));
    assert_eq!(moved, hall());
}

/// What a turn leaves can be cut, moved and removed by later lines, by the
/// descriptor it then has or by name.
#[test]
fn later_lines_work_on_what_a_line_turned() {
    let slab = "slab = brush box 64,64,0..128,96,32 --texture metal/plate\n";
    for (turn, brush) in [
        (
            "rotate @slab 90 --about 96,80,16",
            "brush[80,48,0..112,112,32]",
        ),
        ("rotate @slab 180 --about 96,80,16", "@slab"),
        ("mirror @slab x --about 200", "brush[272,64,0..336,96,32]"),
    ] {
        let recipe = format!(
            "{slab}{turn}\nclip '{brush}' z=16 --keep both\nmove @slab 0,0,8\nset label:lever message=hi\n"
        );
        let text = applied(&hall(), &recipe);
        assert_eq!(
            text.matches("// brush").count(),
            hall().matches("// brush").count() + 2,
            "{turn}"
        );
        let gone = applied(
            &hall(),
            &format!("{recipe}remove @slab\nunset label:lever message"),
        );
        assert_eq!(gone, hall(), "{turn}");
    }
}

#[test]
fn names_that_hold_nothing_or_are_not_bound_refuse() {
    refused(
        &hall(),
        "remove @row",
        &["line 1: no line before this one binds `row`"],
    );
    refused(
        &hall(),
        "a = set label:lever message=hi",
        &["line 1: `a` would hold nothing"],
    );
    refused(
        &hall(),
        "a = group --name x\na = group --name y",
        &["test.recipe: line 2: line 1 binds `a` already"],
    );
    // Outside a recipe the grammar reads no such word.
    let bench = Bench::new(&hall());
    assert_eq!(bench.run("remove", &["@row"]).code, 2);
}

#[test]
fn a_name_scopes_a_term_to_the_one_group_it_holds() {
    let lamp = "lamp = clone group:lamp --by 0,64,0\n";
    let text = applied(&hall(), &format!("{lamp}set @lamp/label:bulb light=77"));
    assert_eq!(text.matches("\"light\" \"77\"").count(), 1);
    assert!(text.contains("\"light\" \"300\""));
    refused(
        &hall(),
        &format!("{ROW}set @row/label:bulb light=77"),
        &["line 2: ", "`@row` holds 'group#2', 'group#3', 'group#4'"],
    );
    refused(
        &hall(),
        "slab = brush box 64,64,0..128,128,64 --texture a\nset @slab/label:bulb light=77",
        &["looks inside one group", "brush[64,64,0..128,128,64]"],
    );
    // A filter beside the group itself is advised into its scope.
    refused(
        &hall(),
        &format!("{lamp}remove @lamp class:light"),
        &["@lamp/class:light"],
    );
}

#[test]
fn a_name_reaches_options_and_a_brushs_faces() {
    let recipe = "\
lamp = group --name sconce
plate = brush box 64,64,0..128,128,64 --texture metal/plate --into @lamp
add light --origin 96,96,80 light=300 _falloff_range=512 --into @lamp
push @plate:+z 16
hole = brush box 80,80,0..96,96,128 --texture metal/plate
carve @plate --cutter @hole
";
    let singles = "\
group --name sconce
brush box 64,64,0..128,128,64 --texture metal/plate --into group#2
add light --origin 96,96,80 light=300 _falloff_range=512 --into group#2
push 'brush[64,64,0..128,128,64]:+z' 16
brush box 80,80,0..96,96,128 --texture metal/plate
carve 'brush[64,64,0..128,128,80]' --cutter 'brush[80,80,0..96,96,128]'
";
    assert_eq!(applied(&hall(), recipe), singly(&hall(), singles));
    // A face reads as it does after a descriptor: any spelling of a normal.
    assert_eq!(
        applied(&hall(), &recipe.replace("@plate:+z", "'@plate:(0,0,1)'")),
        applied(&hall(), recipe)
    );
    refused(
        &hall(),
        "lamp = clone group:lamp --by 0,64,0\npush @lamp:+z 16",
        &["names a face of a brush", "holds 'group#2'"],
    );
}

#[test]
fn a_name_in_a_linked_copy_holds_the_copy_its_line_named() {
    let recipe = "\
clone group:lamp --linked --by 0,64,0 --count 2
shade = brush box 16,64,0..32,80,16 --texture a --into group#2
clip @shade z=8 --keep both
";
    assert_eq!(
        names(&hall(), recipe)["shade"],
        serde_json::json!(["brush[16,64,0..32,80,8]", "brush[16,64,8..32,80,16]"])
    );
    let text = applied(&hall(), recipe);
    assert_eq!(text.matches("\"_tb_group\" \"1\"").count(), 1);
    let brushes = |text: &str| text.matches("// brush").count();
    // Two copies of the lamp's brush, and two pieces in each of the three.
    assert_eq!(brushes(&text), brushes(&hall()) + 2 + 6);
}

#[test]
fn the_report_compares_the_first_map_with_the_last() {
    let bench = Bench::new(&hall());
    let output = bench.apply(
        "a = brush box 64,64,0..128,128,64 --texture metal/plate\n\
         b = clone @a --by 128,0,0\n\
         remove @a\n\
         add mod_trigger --origin 0,0,0 label=gone\n\
         remove label:gone\n\
         clip @b z=32 --keep both\n\
         retexture @b trim/edge",
        &["--json"],
    );
    ok(&output);
    let report = json(&output);
    let added = report["added"].as_array().expect("a list").clone();
    assert_eq!(added.len(), 2, "{added:?}");
    // Both sources are gone, and stood in no map the reader has.
    assert!(
        added.iter().all(|entry| entry.get("source").is_none()),
        "{added:?}"
    );
    assert_eq!(report["removed"], serde_json::json!([]));
    assert_eq!(report["face_edits"][0]["line"], 7);
    assert_eq!(report["names"]["a"], serde_json::json!([]));
    assert_eq!(report["names"]["b"].as_array().map(Vec::len), Some(2));
    assert_eq!(report["written"], true);
}

#[test]
fn a_piece_of_a_piece_names_the_brush_the_first_map_holds() {
    let bench = Bench::new(&hall());
    let output = bench.apply(
        "clip 'brush[0,0,0..16,16,16]' z=8 --keep both\n\
         clip 'brush[0,0,0..16,16,8]' x=8 --keep both",
        &["--json"],
    );
    ok(&output);
    let report = json(&output);
    let added = report["added"].as_array().expect("a list");
    assert_eq!(added.len(), 3);
    for entry in added {
        assert_eq!(entry["source"], "brush[0,0,0..16,16,16]", "{entry}");
    }
}

#[test]
fn a_lights_mover_is_reported_once_or_not_at_all() {
    let ride = "group label:the_door label:bulb --name lift --all";
    let loose = hall()
        .replace("\"_tb_group\" \"1\"\n", "")
        .replace("\"classname\" \"light\"", "\"classname\" \"light_dynamic\"");
    let notes = |recipe: &str| {
        let bench = Bench::new(&loose);
        let output = bench.apply(recipe, &["--json"]);
        ok(&output);
        json(&output)["notes"].to_string()
    };
    let told = notes(&format!("{ride}\nset label:lever message=hi"));
    assert_eq!(told.matches("now rides").count(), 1, "{told}");
    let undone = notes(&format!("{ride}\nungroup group:lift"));
    assert_eq!(undone.matches("rides").count(), 0, "{undone}");
    // A copy of a copy rides the copy of its own mover, whatever became of
    // the copy between.
    let copies = notes(&format!(
        "{ride}\none = clone group:lift --by 0,0,512\nset @one/class:kinematic_mover name=door1\n\
         two = clone @one --by 0,0,512\nset @two/class:kinematic_mover name=door2\n\
         unset @one/class:light_dynamic label\nset @one/class:light_dynamic carrier=door"
    ));
    assert!(!copies.contains("door2"), "{copies}");
}

#[test]
fn an_empty_recipe_writes_nothing_and_one_record_covers_a_recipe() {
    let bench = Bench::new(&hall());
    let output = bench.apply("# nothing yet\n\n", &[]);
    ok(&output);
    assert_eq!(bench.text(), hall());
    assert!(output.stdout.contains("Nothing changed;"), "{output:?}");

    ok(&bench.apply("set label:lever message=hi\nset label:bulb light=77", &[]));
    bench.replace(&hall());
    let output = bench.run("find", &["class:light"]);
    for lost in ["label:lever", "label:bulb"] {
        assert!(
            output.stderr.contains(lost),
            "`{lost}` in {}",
            output.stderr
        );
    }
}

#[test]
fn a_map_changed_on_disk_during_the_run_is_not_written() {
    use crate::map::editor::Detection;
    use crate::map::verbs::edit::chain::{Chain, FromLine, How};
    use crate::map::verbs::edit::opening::{Map, MapSource, open};
    use crate::map::verbs::edit::tests::Fixed;
    use crate::map::verbs::edit::{Seams, plan};

    let bench = Bench::new(&hall());
    let (opened, opening) = open(&bench.path).ok().expect("the map opens");
    let opening = opening.for_recipe();
    let mut chain = Chain::new(&opening);
    for line in super::recipe::parse("set label:lever message=hi", &bench.path).expect("reads") {
        let map = Map::of(MapSource::Standing(&opening));
        let session = plan(&line.verb, &line.args, &map).ok().expect("it plans");
        let (step, _) = session.close().ok().expect("it closes");
        let number = line.number;
        chain.take(
            Some(FromLine {
                number,
                binds: None,
            }),
            step,
        );
    }
    let theirs = hall().replace("bulb", "globe");
    bench.replace(&theirs);
    let seams = Seams {
        cache: None,
        detector: &Fixed(Detection::NotRunning),
        prl_build: None,
    };
    let how = How {
        dry_run: false,
        json: false,
    };
    let refusal = chain.finish(&opened, &how, &seams, None).err();
    let output = refusal.expect("it refuses").output(false);
    assert_eq!(output.code, 1, "{output:?}");
    assert!(output.stderr.contains("changed on disk"), "{output:?}");
    assert_eq!(bench.text(), theirs);
}

#[test]
fn what_several_lines_say_alike_is_said_once() {
    let bench = Bench::new(&hall());
    let place = |x: usize| {
        format!(
            "brush box {x},64,0..{},128,64 --texture metal/plate\n",
            x + 64
        )
    };
    let recipe: String = (0..5).map(|bay| place(bay * 64)).collect();
    let output = bench.apply(&recipe, &[]);
    ok(&output);
    let warnings: Vec<&str> = output.stderr.lines().collect();
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    let says = "test.map: lines 1, 2, 3 and 2 more: texture `metal/plate`";
    assert!(warnings[0].contains(says), "{warnings:?}");
}

/// The brief's own example, run on a map `new` makes.
#[test]
fn the_documented_recipe_builds_a_row_of_linked_lamps() {
    let empty = map(&[worldspawn(&[])]);
    let recipe = "\
# runs/hall.recipe
lamp = group --name sconce
brush box 0,0,0..8,16,24 --texture metal/plate --into @lamp
add light --origin 12,8,12 light=300 _falloff_range=512 --into @lamp
row = clone @lamp --linked --by 128,0,0 --count 5
rotate @row 180 --about 512,384,0
";
    let singles = "\
group --name sconce
brush box 0,0,0..8,16,24 --texture metal/plate --into group#1
add light --origin 12,8,12 light=300 _falloff_range=512 --into group#1
clone group#1 --linked --by 128,0,0 --count 5
rotate group#2 group#3 group#4 group#5 group#6 180 --about 512,384,0
";
    assert_eq!(applied(&empty, recipe), singly(&empty, singles));
    let held = names(&empty, recipe);
    assert_eq!(held["lamp"], serde_json::json!(["group#1"]));
    assert_eq!(held["row"].as_array().map(Vec::len), Some(5));
}

#[test]
fn a_scope_on_a_name_that_holds_nothing_refuses() {
    refused(
        &hall(),
        "lamp = clone group:lamp --by 0,64,0\nremove @lamp\nset @lamp/label:bulb light=77",
        &["line 3: ", "holds nothing"],
    );
}
