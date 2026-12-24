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
    malformed("set a b=c\nmove a", 2, "move");
    malformed("brush ball 0,0,0..8,8,8 --texture a", 1, "ball");
    malformed("face set a offset=x", 1, "offset");
    malformed("set a b=c\nadd", 2, "add needs");
}

#[test]
fn verbs_that_write_or_read_elsewhere_refuse_and_say_to_run_alone() {
    for verb in [
        "new",
        "merge-brushes",
        "rename-texture",
        "find",
        "leaks",
        "apply",
    ] {
        let (line, is_malformed, message) = fault(&format!("set a b=c\n{verb} x"));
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
