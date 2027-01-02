//! Names that reach something else once the sides are one, and lights that
//! ride another mover.
//!
//! See: context/lib/testing_guide.md

use super::bench::{edited, trio, words};
use super::loose_tests::hall;
use crate::map::prefab::test_mod::Mod;

#[test]
fn a_waypoint_of_one_name_from_each_side_is_told() {
    let side = |x: i32| {
        vec![
            format!("add kinematic_waypoint --origin {x},0,0 name=stop"),
            format!(
                "b = brush box {x},100,0..{},116,64 --texture test/grid64",
                x + 32
            ),
            format!("add kinematic_mover @b name=lift{x} path=stop"),
        ]
    };
    let (ours, theirs) = (side(700), side(900));
    let found = trio(&hall(), &words(&ours), &words(&theirs)).warned();
    assert_eq!(found.redirected.len(), 2, "{found:?}");
    assert!(found.redirected.iter().all(|held| held.key == "path"));
}

#[test]
fn a_new_reference_to_an_old_name_is_told() {
    let trio = trio(
        &hall(),
        &["set name:door name=gate"],
        &[
            "b = brush box 700,0,0..732,32,32 --texture test/grid64",
            "add mod_trigger @b target=door --undeclared",
        ],
    );
    let found = trio.warned();
    assert_eq!(found.redirected.len(), 1, "{found:?}");
    assert!(found.redirected[0].now.is_empty());
    assert_eq!(trio.swapped().warned().redirected.len(), 1);
}

#[test]
fn a_reference_that_reached_nothing_on_its_own_side_is_not_told() {
    let ours = [
        "b = brush box 700,0,0..732,32,32 --texture test/grid64",
        "add mod_trigger @b target=gate --undeclared",
    ];
    // It reaches the door now, or still nothing.
    for theirs in ["set name:door name=gate", "set name:door speed=50"] {
        let trio = trio(&hall(), &ours, &[theirs]);
        for trio in [&trio, &trio.swapped()] {
            let found = trio.warned();
            assert!(found.redirected.is_empty(), "{found:?}");
        }
    }
}

#[test]
fn a_light_that_comes_to_ride_a_mover_is_told() {
    let base = edited(
        &Mod::new(),
        &hall(),
        &[
            "g = group --name lift",
            "b = brush box 700,0,0..732,32,8 --texture test/grid64 --into @g",
            "add kinematic_mover @b --into @g",
        ],
    );
    let found = trio(
        &base,
        &["set members:lift class:kinematic_mover name=lift"],
        &["add light_dynamic --origin 716,16,40 light=5 _falloff_range=128 --into group:lift"],
    )
    .warned();
    assert_eq!(found.ridden.len(), 1, "{found:?}");
}

/// A switch drives two lifts over one path: with one gone, the command still
/// finds the stop through the other.
#[test]
fn a_command_that_lost_one_of_its_movers_is_not_told() {
    let lift = |x: i32| {
        [
            format!(
                "b{x} = brush box {x},100,0..{},116,64 --texture test/grid64",
                x + 32
            ),
            format!("add kinematic_mover @b{x} name=lift{x} _tags=lifts path=stop"),
        ]
    };
    let mut recipe = vec![
        "add kinematic_waypoint --origin 700,0,0 name=stop".to_string(),
        "s = brush box 600,0,0..616,16,16 --texture test/grid64".to_string(),
        "add switch @s target_tag=lifts command=go_to_path_node command_arg=stop".to_string(),
    ];
    recipe.extend(lift(700));
    recipe.extend(lift(900));
    let base = edited(&Mod::new(), &hall(), &words(&recipe));
    let trio = trio(
        &base,
        &["set light@64,64,96 light=7"],
        &["remove name:lift700"],
    );
    for trio in [&trio, &trio.swapped()] {
        assert!(trio.warned().redirected.is_empty(), "{:?}", trio.told());
    }
}
