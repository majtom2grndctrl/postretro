//! What a name a recipe binds holds, and what a line may do with it.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use super::tests::{applied, hall, names, refused, singly};
use crate::map::verbs::edit::tests::Bench;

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
fn a_scope_on_a_name_that_holds_nothing_refuses() {
    refused(
        &hall(),
        "lamp = clone group:lamp --by 0,64,0\nremove @lamp\nset @lamp/label:bulb light=77",
        &["line 3: ", "holds nothing"],
    );
}
