//! A recipe's text: how a line splits, what it binds, and what is malformed.
//!
//! See: context/lib/testing_guide.md

use super::recipe::{Line, parse, words};
use crate::map::output::Failure;

const MAP: &str = "maps/foundry.map";

fn read(text: &str) -> Vec<Line> {
    parse(text, MAP).unwrap_or_else(|(line, failure)| panic!("line {line}: {failure:?}"))
}

/// The line at fault and why, with whether it is malformed or refused.
fn fault(text: &str) -> (usize, bool, String) {
    match parse(text, MAP).expect_err("the recipe is at fault") {
        (line, Failure::Input(message)) => (line, true, message),
        (line, Failure::Refused(message)) => (line, false, message),
        (_, other) => panic!("{other:?}"),
    }
}

#[track_caller]
fn malformed(text: &str, line: usize, says: &str) {
    let (at, is_malformed, message) = fault(text);
    assert!(is_malformed, "{message}");
    assert_eq!(at, line, "{message}");
    assert!(message.contains(says), "`{says}` in {message}");
}

#[test]
fn words_split_as_a_shell_splits_them() {
    let split = |line: &str| words(line).expect("the line splits");
    assert_eq!(
        split("set label:a  'message=two words'\t\"other=it's\""),
        ["set", "label:a", "message=two words", "other=it's"]
    );
    assert_eq!(split("a'b c'd\"e\"f\\ g"), ["ab cdef g"]);
    assert_eq!(
        split("put group#2 --into layer#1"),
        ["put", "group#2", "--into", "layer#1"]
    );
    assert_eq!(split("move x 1,0,0 # a comment"), ["move", "x", "1,0,0"]);
    assert_eq!(split("'#a' \\#b"), ["#a", "#b"]);
    assert_eq!(split(r#""a\"b\\c\$d\e""#), [r#"a"b\c$d\e"#]);
    assert_eq!(split("'light@1,2,3' '' x"), ["light@1,2,3", "", "x"]);
    assert_eq!(split("'don'\\''t'"), ["don't"]);
    assert!(split("  # only a comment").is_empty());
    assert!(split("").is_empty());
}

#[test]
fn what_a_shell_would_act_on_is_malformed_with_a_way_out() {
    malformed("remove $lamp class:light --all", 1, "`@lamp` selects");
    malformed("remove \"$lamp\"", 1, "`@lamp` selects");
    malformed("set a x=$5", 1, "single quotes");
    for active in [";", "&", "|", "<", ">", "(", ")", "`"] {
        malformed(&format!("remove a{active}b"), 1, "single quotes");
        assert_eq!(
            words(&format!("'a{active}b'")).expect("quoted"),
            [format!("a{active}b")]
        );
    }
    malformed("move a 1,0,0 \\\n  --all", 1, "on one line");
    malformed("set a 'x=y", 1, "never closed");
    malformed("set a \"x=y", 1, "never closed");
}

#[test]
fn lines_bind_names_and_skip_blanks_and_comments() {
    let blank = |text: &str| read(text).is_empty();
    let lines = read("# a lamp\n\nlamp = group --name sconce\n  add light --origin 1,2,3\n");
    let read: Vec<_> = lines
        .iter()
        .map(|line| (line.number, line.binds.as_deref(), line.verb.as_str()))
        .collect();
    assert_eq!(read, [(3, Some("lamp"), "group"), (4, None, "add")]);
    assert!(blank("") && blank("# nothing\n\n"));
}

#[test]
fn a_binding_that_does_not_stand_apart_is_malformed() {
    malformed("lamp=group --name a", 1, "`lamp = <verb> …`");
    malformed("lamp =group --name a", 1, "`lamp = <verb> …`");
    malformed("lamp= group --name a", 1, "`lamp = <verb> …`");
    malformed("@lamp = group --name a", 1, "takes the bare name");
    malformed("2nd = group --name a", 1, "a letter, then");
    malformed("wall-lamp = group --name a", 1, "a letter, then");
    malformed("lamp =", 1, "needs an edit verb");
}

#[test]
fn a_line_is_an_edit_verb_without_its_map() {
    malformed("\npostretro map set a b=c", 2, "starts at the verb");
    malformed("map set a b=c", 1, "starts at the verb");
    malformed("sett a b=c", 1, "unknown map command `sett`");
    malformed("set maps/foundry.map a b=c", 1, "is a map");
    malformed("brush box other.map 0,0,0..8,8,8", 1, "is a map");
    malformed("set a b=c --dry-run", 1, "belongs to the whole run");
    malformed("set a b=c --json", 1, "belongs to the whole run");
    malformed("set --help", 1, "--help");
    malformed("set a b=c --wrong", 1, "unknown set option");
}

#[test]
fn bad_arguments_are_malformed_before_any_line_runs() {
    malformed("set label:a b=c\nmove label:a", 2, "move");
    malformed("brush ball 0,0,0..8,8,8 --texture a", 1, "ball");
    malformed("face set label:a offset=x", 1, "offset");
    malformed("set label:a b=c\nadd", 2, "add needs");
}

/// A term no map could spell, wherever a line holds it. One that a class of
/// the map's own may spell waits for the map.
#[test]
fn a_term_no_map_can_print_is_malformed_before_any_line_runs() {
    for line in [
        "remove bounds:1,2",
        "remove kind:lamp",
        "remove @2x",
        "remove lever",
        "remove light@1,2",
        "remove group#1/kind:lamp",
        "face copy label:a:+z kind:lamp",
        "put label:lever --into bounds:1",
        "add light --origin 0,0,0 --into kind:lamp",
        "carve label:a --cutter bounds:1,2",
        "set label:lever a=b --resolve kind:lamp",
        // Beside a word that only a line, or the map, can tell about.
        "remove @lamp kind:lamp",
        "remove @lamp/kind:lamp",
        "brush box 0,0,0..8,8,8 --texture a --into @hall/kind:lamp",
        "remove 'mod/lamp@1,2,3' kind:lamp",
        "add func_wall 'mod/a[0,0,0..1,1,1]' kind:lamp",
        // Beside a fault of the edit's own.
        "retexture region:R kind:lamp a",
        "face set region:R kind:lamp offset=1,1",
        "set kind:lamp origin=1,2,3",
        "unset kind:lamp classname",
        "remove 'brush[0,0,0..1,1,1]lamp'",
        "remove 'brush[0,0,0..1,1,1]:+q'",
        "push @lamp:+q 8",
        "push @lamp: 8",
        "remove '@lamp:+z lamp'",
    ] {
        malformed(
            &format!("remove label:nobody\n{line}"),
            2,
            "is not a descriptor or selection term",
        );
    }
    for line in [
        "remove 'mod/lamp@1,2,3' 'mod/door[0,0,0..8,8,8]~2'",
        "remove @lamp/kind:brush @lamp @lamp:+z '@lamp:(0,0,1)~2' '@lamp/mod/lamp@1,2,3'",
    ] {
        assert_eq!(read(line).len(), 1);
    }
}

#[test]
fn a_malformed_line_stops_the_run_before_one_no_recipe_takes() {
    let text = "find label:lever\na = group --name x\na = group --name y\nmove a";
    let (line, is_malformed, _) = fault(text);
    assert_eq!((line, is_malformed), (4, true));
    let (line, is_malformed, _) = fault(text.rsplit_once('\n').expect("four lines").0);
    assert_eq!((line, is_malformed), (1, false));
}

#[test]
fn verbs_that_write_or_read_elsewhere_refuse_and_say_to_run_alone() {
    for verb in [
        "new",
        "merge-brushes",
        "rename-texture",
        "extract",
        "update-prefabs",
        "find",
        "leaks",
        "check",
        "apply",
    ] {
        let (line, is_malformed, message) = fault(&format!("set label:a b=c\n{verb} x"));
        assert_eq!((line, is_malformed), (2, false), "{message}");
        assert!(message.contains("run it alone"), "{message}");
    }
}

#[test]
fn a_name_binds_once() {
    let (line, is_malformed, message) =
        fault("a = group --name x\nb = group --name y\na = group --name z");
    assert_eq!((line, is_malformed), (3, false));
    assert!(message.contains("line 1 binds `a` already"), "{message}");
}
