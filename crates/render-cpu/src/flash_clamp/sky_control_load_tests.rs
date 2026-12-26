// What each control may switch in a second, from the layers its helpers are on.
// See: context/plans/in-progress/living-sky/index.md (Limits)

use serde_json::json;

use super::*;
use crate::sky::test_fixtures::{CLOUDS, POWER, STRIKE, TOWER, control, driven, every_rule};

/// How many passes with no stutter a second has room for, after its streaks
/// have spent `streaks`.
fn most_passes(load: &Load, streaks: u32) -> u32 {
    let mut passes = Passes::default();
    while load.takes_pass(&passes, 1, streaks) {
        passes.push(1);
    }
    passes.count()
}

/// The most its streaks may spend beside `count` passes.
fn most_streaks(load: &Load, count: u32) -> u32 {
    let mut passes = Passes::default();
    for _ in 0..count {
        passes.push(1);
    }
    let has_room = |&streaks: &u32| load.takes_streaks(&passes, streaks);
    (1..=2 * BUDGET).take_while(has_room).count() as u32
}

#[test]
fn a_control_that_does_one_thing_a_texel_has_the_whole_budget() {
    // A 40 s blink lies beside the stutter, and the city's glow follows it.
    let loads = Load::of_level(&every_rule(0.0).level());
    assert_eq!(loads.len(), 4);
    for (control, load) in loads.iter().enumerate() {
        assert_eq!(load.stutters(), control == POWER);
        assert!(!load.cuts && load.draws_streaks);
    }
    for control in [POWER, CLOUDS, STRIKE] {
        // Whatever its other half has spent.
        assert_eq!(most_passes(&loads[control], 6), 6);
        assert_eq!(most_streaks(&loads[control], 6), 6);
    }
    assert!(loads[STRIKE].lights);
    // The city has a glow image, and soft texels would lose their paint first.
    assert_eq!(most_passes(&loads[TOWER], 0), 2);
}

#[test]
fn a_streak_and_a_driven_helper_share_one_budget_even_on_layers_apart() {
    let mut sky = every_rule(0.0);
    let power = control("power", 1.0);
    sky.layer(2)["glow"]["control"] = power;
    let load = &Load::of_level(&sky.level())[POWER];
    assert!(load.cuts && !load.stutters());
    // The city's glow, which the control drives, lights the streak's cloud.
    assert!(!load.lights);
    // Six in all, two a pass there, and the streaks leave the value one.
    for spent in 0..=3 {
        assert_eq!(most_passes(load, 2 * spent), 3 - spent);
        assert_eq!(most_streaks(load, spent), 4_u32.saturating_sub(2 * spent));
    }
}

#[test]
fn a_control_on_glow_and_on_visible_pays_for_both_and_never_stutters() {
    let mut sky = every_rule(0.0);
    sky.keep_only(4);
    let power = control("power", 1.0);
    sky.layer(0)["visible"] = driven(power, "cut", Some("fall"));
    sky.sky["cityGlow"]["strength"] = json!(1);
    let load = &Load::of_level(&sky.level())[0];
    assert!(!load.stutters());
    // Three a pass, and the 40 s blink takes one of the six.
    assert_eq!(most_passes(load, 0), 1);
}

// The city's stutter needs all six; the signs' blink leaves room for two cuts.
#[test]
fn a_pass_needs_room_on_every_layer_its_control_drives() {
    let mut sky = every_rule(0.0);
    let mut signs = sky.layer(4).clone();
    signs["glow"][1]["seconds"] = json!(3);
    sky.sky["layers"] = json!([sky.layer(4).clone(), signs]);
    let load = &Load::of_level(&sky.level())[POWER];
    assert!(load.stutters());
    let mut passes = Passes::default();
    assert!(load.takes_pass(&passes, STUTTER_SWITCHES, 0));
    passes.push(STUTTER_SWITCHES);
    assert!(load.takes_pass(&passes, 1, 0));
    assert!(!load.takes_pass(&passes, 2, 0), "the city is full");
    let mut passes = Passes::default();
    passes.push(1);
    passes.push(1);
    assert!(!load.takes_pass(&passes, 1, 0), "the signs are full");
}
