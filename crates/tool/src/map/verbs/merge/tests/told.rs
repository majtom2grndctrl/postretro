//! What a merge writes and warns of, as it is printed.

use super::bench::{HALL, from, merge};

#[test]
fn each_doubt_it_writes_over_is_printed_with_both_sides() {
    let lift = [
        "g = group --name lift",
        "b = brush box 700,0,0..732,32,8 --texture test/grid64 --into @g",
        "add kinematic_mover @b --into @g",
    ];
    /// More of the base, each side's recipe, and the words looked for.
    type Case<'c> = [&'c [&'c str]; 4];
    let cases: [Case<'_>; 7] = [
        [
            &[],
            &["add light --origin 408,8,8 light=90 _falloff_range=256"],
            &["brush box 400,0,0..416,16,16 --texture test/grid64"],
            &[
                "changed by ours",
                "changed by theirs",
                "now stand in one place",
            ],
        ],
        [
            &[],
            &["brush box 400,0,0..464,16,16 --texture test/grid64"],
            &["brush box 432,0,0..496,16,16 --texture test/grid64"],
            &[
                "'brush[400,0,0..464,16,16]' (changed by ours)",
                "'brush[432,0,0..496,16,16]' (changed by theirs)",
            ],
        ],
        [
            &[],
            &["add light --origin 400,0,0 light=90 _falloff_range=256"],
            &["add light --origin 400,0,0 light=70 _falloff_range=256"],
            &[
                "'light@400,0,0~1' (changed by ours)",
                "'light@400,0,0~2' (changed by theirs)",
            ],
        ],
        [
            &["brush box 400,0,0..416,16,16 --texture test/wide128x32"],
            &[
                "remove brush[400,0,0..416,16,16]",
                "brush box 500,0,0..516,16,48 --texture test/wide128x32",
            ],
            &["remove brush[400,0,0..416,16,16]"],
            &[
                "brush[400,0,0..416,16,16]",
                "both sides removed it",
                "ours alone added",
                "brush[500,0,0..516,16,48]",
            ],
        ],
        [
            &["add light --origin 400,0,0 name=gate light=90 _falloff_range=256 --undeclared"],
            &["set name:gate name=portal --undeclared"],
            &[
                "b = brush box 700,0,0..732,32,32 --texture test/grid64",
                "add mod_trigger @b target=gate --undeclared",
            ],
            &[
                "target=gate now reaches nothing",
                "in theirs it reached name:portal",
            ],
        ],
        // Each adds one, and the reference of ours reached its own.
        [
            &lift,
            &[
                "add kinematic_waypoint --origin 700,0,200 name=go",
                "set members:lift class:kinematic_mover path=go",
            ],
            &["add kinematic_waypoint --origin 700,0,300 name=go"],
            &[
                "path=go now finds 2 equally close",
                "and reaches none of them; in ours it reached",
            ],
        ],
        [
            &lift,
            &["set members:lift class:kinematic_mover name=lift"],
            &["add light_dynamic --origin 716,16,40 light=5 _falloff_range=128 --into group:lift"],
            &["light_dynamic@716,16,40", "now rides name:lift"],
        ],
    ];
    for [more, ours, theirs, wanted] in cases {
        let base = super::bench::applied(HALL, more);
        let output = merge(&from(&base, ours, theirs), &[]);
        assert_eq!(output.code, 0, "{}", output.stderr);
        let said = &output.stderr;
        assert_eq!(said.matches("warning: ").count(), 1, "{said}");
        for part in wanted {
            assert!(said.contains(part), "{part}: {said}");
        }
    }
}
