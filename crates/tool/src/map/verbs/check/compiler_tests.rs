//! What `check` makes of the compiler's report and warnings.
//!
//! See: context/lib/testing_guide.md

use super::finding::Rule;
use super::tests::{
    Bench, Said, brushes, found, group, light, on_floor, point, sealed, seeded, world,
};
use crate::map::test_maps::{cuboid, plain};
use crate::map::verbs::prl_build::SeedOutcome;

#[test]
fn the_compilers_warnings_are_relayed_once_with_a_count_and_their_objects() {
    // In metres on the engine's axes: (-y, z, -x) * 0.0254.
    let said: Said = (
        vec![
            "entity 1 'light' missing '_color'; defaulting to white",
            "two of a kind",
            "two of a kind",
            "entity 2 'switch' is odd",
            "entity 2 'light' is another map's",
            "light @ (-0.813, 0.813, -0.813) is dim",
            // Where its feet stand, 24 units under its origin.
            "player_spawn @ (-12.192, 0.203, -12.192) faces oddly",
            "kinematic_mover `door` has no lock",
            "brush 0 (tex 'kit/wall') wins over brush 1 (tex 'trim/cap')",
        ],
        sealed,
    );
    let text = world(
        &[cuboid([64.0; 3], [96.0; 3], ["trim/cap"; 6])],
        &[
            light("32 32 32", &[]),
            brushes("switch", &[], plain([128.0; 3], [160.0; 3])),
            brushes(
                "kinematic_mover",
                &[("name", "door")],
                plain([192.0; 3], [224.0; 3]),
            ),
        ],
    );
    let checked = Bench::new(&text).check(&said);
    let rows: Vec<(usize, Vec<&str>)> = checked
        .rows
        .iter()
        .map(|row| {
            assert_eq!(row.rule, Rule::CompilerWarning, "{}", row.message);
            (row.count, row.objects.iter().map(String::as_str).collect())
        })
        .collect();
    let switch = "switch[128,128,128..160,160,160]";
    let (floor, cap) = ("brush[0,0,-16..512,512,0]", "brush[64,64,64..96,96,96]");
    assert_eq!(
        rows,
        [
            (2, vec![]),
            (1, vec![switch]),
            (1, vec![]),
            (1, vec!["light@32,32,32"]),
            (1, vec!["player_spawn@480,480,32"]),
            (1, vec!["name:door"]),
            (1, vec![floor, cap]),
        ]
    );
    assert!(
        checked
            .to_text()
            .contains("warning [compiler-warning] (2 times): two of a kind\n"),
        "{}",
        checked.to_text()
    );
}

#[test]
fn a_fault_the_tool_names_is_not_said_again() {
    let text = on_floor(&[
        group("3", "hall", &[("message", "hi")]),
        group("3", "door", &[]),
        light("32 32 32", &[("_reach", "9")]),
        point(
            "light_dynamic",
            "64 32 32",
            &[
                ("light", "9"),
                ("_falloff_range", "99"),
                ("carrier", "lift"),
            ],
        ),
    ]);
    let text = text.replacen(
        "\"classname\" \"worldspawn\"\n",
        "\"classname\" \"worldspawn\"\n\"_lightmap_density\" \"fine\"\n",
        1,
    );
    let said: Said = (
        vec![
            "duplicate func_group `_tb_id` `3`; every marker with this id",
            "entity 3 'light': `_reach` does not apply; it is ignored",
            "dynamic light at DVec3(-0.8128, 0.8128, -1.6256) carrier `lift` matches no \
             kinematic_mover; leaving it unbound",
            "worldspawn `_lightmap_density` value `fine` is not a valid float (x); falling back",
            // Like the above, and none of them.
            "duplicate func_group `_tb_id` `4`; every marker with this id",
            "entity 3 'light': `_hue` does not apply; it is ignored",
        ],
        sealed,
    );
    let found = found(&text, &said);
    let relayed: Vec<&str> = found
        .iter()
        .filter(|(rule, ..)| *rule == Rule::CompilerWarning)
        .map(|(.., message)| message.as_str())
        .collect();
    assert_eq!(relayed, said.0[4..], "{found:#?}");
}

#[test]
fn what_has_no_place_is_no_leak_past_the_walls_and_a_lamp_there_is() {
    let door = |class| on_floor(&[point(class, "64 64 900", &[("name", "open")])]);
    let outside: Said = (vec!["No interior empty leaves remain after"], || {
        seeded(SeedOutcome::Outside)
    });
    let found_there = found(&door("light_dynamic"), &outside);
    let leak = found_there.iter().find(|(rule, ..)| *rule == Rule::Leak);
    let (_, objects, message) = leak.expect("a leak");
    assert_eq!(objects, &["name:open"]);
    assert!(
        message.contains("stands outside the map's walls"),
        "{message}"
    );
    assert!(
        !found_there
            .iter()
            .any(|(rule, ..)| *rule == Rule::CompilerWarning),
        "the compiler's word for the same fault: {found_there:#?}"
    );
    for class in ["kinematic_waypoint", "light_sun", "ai_attack_pool"] {
        let found = found(&door(class), &outside);
        assert!(
            !found.iter().any(|(rule, ..)| *rule == Rule::Leak),
            "{found:#?}"
        );
    }
}

#[test]
fn a_map_whose_points_all_lie_in_solid_was_not_tested() {
    let found = found(&on_floor(&[]), &(vec![], || seeded(SeedOutcome::Solid)));
    let [(Rule::LeaksUntested, _, message)] = &found[..] else {
        panic!("{found:#?}");
    };
    assert!(message.contains("inside a brush"), "{message}");
}
