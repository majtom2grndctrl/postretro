//! When a crossing first compares after a swap: a level's own with what the swap
//! frame left, and a mod's on the player counts with who is there then.
//! See: context/lib/scripting.md §12

use postretro_foundation::{IrNode, IrValue};
use postretro_level_format::data_script::DataScriptSection;
use postretro_scripting_core::data_descriptors::{CrossingCondition, CrossingDescriptor};

use super::lifecycle_commit_run_fixtures::data_script_of;
use super::lifecycle_hold_test_fixtures::*;
use super::lifecycle_swap_keep_fixtures::set_health;
use super::lifecycle_test_fixtures::script_ctx;
use super::seam_doorway_test_fixtures::OUTSIDE;
use super::seam_party_test_fixtures::*;
use super::seam_test_fixtures::*;
use super::*;
use crate::startup::LevelRequest;

/// A level script with one crossing of its own, `when` the author wrote.
fn watching(when: &str) -> DataScriptSection {
    data_script_of(&format!(
        "return {{ reactions: [{}], crossings: [{{ {when}, fire: [\"level\"] }}] }};",
        level_note("level")
    ))
}

/// Health below 20, as a threshold and as a predicate.
const LOW_HEALTH: [&str; 2] = [
    "slot: \"player.health\", below: 20, max: 100",
    "predicate: { op: \"lt\", a: { op: \"input\", name: \"player.health\" }, \
     b: { op: \"const\", value: 20 } }",
];
const ALARM_GOES: &str = "slot: \"hold.alarm\", below: 0.5";

const NOTHING: [&str; 0] = [];

fn beyond(when: &str) -> postretro_level_loader::LevelWorld {
    crowd_past_the_door(&watching(when), |_| ())
}

// Production change this catches: a level's crossings that arm on the values of
// the stepper's last frame, or that fire while the level is held.
#[test]
fn a_levels_crossing_met_during_the_hold_fires_once_on_the_last_frame() {
    for when in LOW_HEALTH {
        let mut hold = Hold::before(beyond(when), ModSet::default());
        assert_eq!(hold.swap(1), NOTHING, "{when}");
        set_health(&hold.app, 10.0);
        assert_eq!(hold.play(1), NOTHING, "{when}: held");
        assert_eq!(hold.finish(1), ["level"], "{when}");
        assert_eq!(hold.play(1), NOTHING, "{when}: once");
    }
}

// Production change this catches: values taken before the player who arrived is
// published, or before the swap frame's own.
#[test]
fn a_levels_crossing_met_on_the_swap_frame_fires_nothing() {
    for when in LOW_HEALTH {
        let mut hold = Hold::before(beyond(when), ModSet::default());
        set_health(&hold.app, 10.0);
        assert_eq!(hold.swap(1), NOTHING, "{when}");
        assert_eq!(hold.play(1), NOTHING, "{when}");
        assert_eq!(hold.finish(1), NOTHING, "{when}");
        assert_eq!(hold.play(1), NOTHING, "{when}");
        // It is armed: met anew, it fires.
        set_health(&hold.app, 90.0);
        assert_eq!(hold.play(1), NOTHING, "{when}");
        set_health(&hold.app, 10.0);
        assert_eq!(hold.play(1), ["level"], "{when}");
    }
}

#[test]
fn a_levels_crossing_met_and_unmet_again_during_the_hold_fires_nothing() {
    for when in LOW_HEALTH {
        let mut hold = Hold::before(beyond(when), ModSet::default());
        hold.swap(1);
        set_health(&hold.app, 10.0);
        assert_eq!(hold.play(1), NOTHING, "{when}");
        set_health(&hold.app, 90.0);
        assert_eq!(hold.play(1), NOTHING, "{when}");
        assert_eq!(hold.finish(1), NOTHING, "{when}");
        assert_eq!(hold.play(1), NOTHING, "{when}");
    }
}

// Production change this catches: a level's crossing that takes over what the
// mod's of the same condition saw.
#[test]
fn a_levels_crossing_on_a_condition_of_the_mods_is_still_its_own() {
    let mod_set = ModSet {
        reactions: vec![note("mod")],
        crossings: vec![crossing_the_alarm(&["mod"])],
        ..Default::default()
    };
    let mut hold = Hold::before(beyond(ALARM_GOES), mod_set);
    hold.swap(1);
    hold.alarm(true);
    assert_eq!(hold.play(1), ["mod"]);
    assert_eq!(hold.finish(1), ["level"]);
    assert_eq!(hold.play(1), NOTHING);
    hold.alarm_anew();
    assert_eq!(hold.play(1), ["mod", "level"]);
}

// Production change this catches: a level behind a loading screen whose
// crossings compare with anything but what they find.
#[test]
fn behind_a_loading_screen_a_levels_crossing_arms_on_what_it_finds() {
    let mut hold = Hold::in_source(ModSet::default(), |_| ());
    hold.alarm(true);
    hold.load(beyond(ALARM_GOES));
    assert_eq!(hold.play(1), NOTHING);
    hold.alarm_anew();
    assert_eq!(hold.play(1), ["level"]);
}

const GUEST: u64 = 41;
const IN_PLAY: &str = "session.playerCounts.inPlay";
const ALARM: &str = "hold.alarm";

/// Fewer, or more, than so many are in play.
fn in_play(condition: CrossingCondition, fire: &str) -> CrossingDescriptor {
    CrossingDescriptor {
        slot: Some(IN_PLAY.to_string()),
        condition,
        max: 1.0,
        edge: None,
        fire: vec![fire.to_string()],
    }
}

fn below(slot: &str, value: f32) -> Box<IrNode> {
    Box::new(IrNode::Lt {
        a: Box::new(IrNode::Input {
            name: slot.to_string(),
            owner: None,
        }),
        b: Box::new(IrNode::Const {
            value: IrValue::Number(value),
        }),
    })
}

/// Someone is alone in play while the alarm is on.
fn alone_in_alarm(fire: &str) -> CrossingDescriptor {
    let both = IrNode::And {
        a: below(ALARM, 0.5),
        b: below(IN_PLAY, 2.0),
    };
    CrossingDescriptor {
        slot: None,
        condition: CrossingCondition::Ir(both),
        max: 1.0,
        edge: None,
        fire: vec![fire.to_string()],
    }
}

/// The host and a guest go through the door. What a mod said that watches how
/// many are in play, as they crossed and once the guest left.
fn watched(swaps: bool) -> [Vec<String>; 2] {
    let mut app = seam_app();
    let heard = Heard::default();
    register_what_reactions_say(&mut app, &heard);
    let mod_set = ModSet {
        reactions: ["alone", "both", "alone in alarm"].map(note).into(),
        crossings: vec![
            in_play(CrossingCondition::Below { threshold: 2.0 }, "alone"),
            in_play(CrossingCondition::Above { threshold: 1.0 }, "both"),
            alone_in_alarm("alone in alarm"),
        ],
        ..Default::default()
    };
    declare(&mut app, mod_set);
    let mut party = Party::hosted_by(app, level);
    party.stand_host(OUTSIDE);
    party.gather(&[GUEST]);
    party.frames(5);
    let ctx = script_ctx(party.app());
    let on = Some(postretro_entities::SlotValue::Number(0.0));
    let mut slots = ctx.slot_table.borrow_mut();
    slots.get_mut(ALARM).unwrap().write_value(on);
    drop(slots);
    party.frames(5);
    assert_eq!(heard.take(), ["both"], "they came together");

    if swaps {
        party.swap(&[GUEST]);
        assert_eq!(heard.take(), NOTHING, "the swap frame");
        party.until("the last frame", |party| {
            party.relay.app.swap_under_way().is_none()
        });
        assert_eq!(heard.take(), NOTHING, "the guest still loads");
    } else {
        party.reads_ahead = false;
        party.stand_in_the_door(&[GUEST]);
        party.app().enqueue_level_request(LevelRequest::Seam {
            catalog_id: DESTINATION.into(),
            seam: DOOR.into(),
            held: None,
        });
        party.frame();
    }
    party.until_all_play_at(DESTINATION);
    let crossed = heard.take();
    party.leave(GUEST);
    party.until("the guest is gone", |party| {
        slot(&party.relay.app, IN_PLAY) == 1.0
    });
    party.frames(5);
    [crossed, heard.take()]
}

fn slot(app: &App, name: &str) -> f32 {
    let ctx = script_ctx(app);
    let slots = ctx.slot_table.borrow();
    match slots.get(name).unwrap().value {
        Some(postretro_entities::SlotValue::Number(value)) => value,
        ref other => panic!("{name} is {other:?}"),
    }
}

// Production change this catches: a mod's watcher of the player counts that keeps
// its memory across a swap, where every guest is loading for a while, or one that
// no longer fires for the next change.
#[test]
fn a_mods_crossing_on_the_player_counts_says_at_a_swap_what_it_says_behind_a_loading_screen() {
    let swapped = watched(true);
    // Two are in play again: a new change, on either way.
    assert_eq!(swapped[0], ["both"]);
    assert_eq!(swapped[1], ["alone", "alone in alarm"]);
    assert_eq!(swapped, watched(false));
}
