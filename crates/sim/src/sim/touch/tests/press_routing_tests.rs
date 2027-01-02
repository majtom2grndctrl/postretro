//! Whether a press goes to an item, or to the trigger and the seam it was
//! pressed in, through the whole fixed tick.

use glam::Vec3;
use postretro_entities::data_descriptors::WhenFull;
use postretro_entities::{TriggerFireMode, TriggerVolumeComponent};

use super::dropped_scene::Press;
use super::switches::{BOTH, NEAR, NEITHER, Switches};
use super::*;
use crate::seam_stage::SeamStage;

#[test]
fn item_beats_trigger_and_seam_trade_yields_to_switch_trades_flag_and_p11_contention() {
    // With an item to take, the press takes it, one of them, and works nothing.
    let mut switches = Switches::new(WhenFull::Trade, 2);
    let pawn = switches.scene.pawns[0];
    let first = switches.scene.place("rifle", NEAR);
    let second = switches.scene.place("shotgun", Vec3::new(0.5, 1.0, -0.6));
    switches.press(&[]);
    let taken = ItemChoice {
        item: first,
        trades: false,
        price: None,
    };
    assert_eq!(switches.choice().by_use, Some(taken), "a slot is free");
    assert_eq!(switches.press(&[(pawn, Press::Use)]), NEITHER);
    assert_eq!(switches.scene.carried(pawn), [first]);
    assert_eq!(switches.press(&[(pawn, Press::Use)]), NEITHER);
    assert_eq!(switches.scene.carried(pawn), [first, second]);

    // With none, both work, as they do for a player with no item near.
    assert_eq!(switches.choice().by_use, None);
    assert!(switches.choice().world_use);
    assert_eq!(switches.press(&[(pawn, Press::Use)]), BOTH);

    // A press that would only trade is the switch's.
    switches.rebuild_seam();
    let pistol = switches.scene.place("pistol", NEAR);
    switches.press(&[]);
    assert_eq!(switches.choice().by_use, None);
    let traded = ItemChoice {
        item: pistol,
        trades: true,
        price: None,
    };
    assert_eq!(switches.choice().by_trade, Some(traded));
    assert_eq!(switches.press(&[(pawn, Press::Use)]), BOTH);
    assert!(switches.scene.on_floor(pistol));

    // Away from it, the press trades and says so.
    switches.walk_off();
    switches.press(&[]);
    assert_eq!(switches.choice().by_use, Some(traded));
    assert!(!switches.choice().world_use);
    switches.press(&[(pawn, Press::Use)]);
    assert_eq!(switches.scene.in_hand(pawn), Some(pistol));
    assert!(switches.scene.on_floor(first));
}

#[test]
fn of_two_players_pressing_for_one_item_neither_works_the_switch() {
    let mut switches = Switches::new(WhenFull::Leave, 1);
    let local = switches.scene.pawns[0];
    let remote = switches.scene.add_player(Vec3::new(1.2, 1.3, 0.0), 1);
    let item = switches.scene.place("rifle", Vec3::new(0.6, 1.0, -0.6));

    let worked = switches.press(&[(local, Press::Use), (remote, Press::Use)]);

    assert_eq!(worked, NEITHER);
    let carried = [local, remote].map(|pawn| switches.scene.carried(pawn));
    assert_eq!(carried.concat(), [item], "one of them has it");

    // It is gone: the next press of either works the switch.
    assert_eq!(switches.press(&[(remote, Press::Use)]), BOTH);
}

#[test]
fn trade_wieldable_works_no_trigger_and_no_seam() {
    let mut switches = Switches::new(WhenFull::Leave, 1);
    let pawn = switches.scene.pawns[0];
    assert_eq!(switches.press(&[(pawn, Press::Trade)]), NEITHER);
    let held = switches.scene.give(pawn, "pistol");
    let item = switches.scene.place("rifle", NEAR);
    assert_eq!(switches.press(&[(pawn, Press::Trade)]), NEITHER);
    assert_eq!(switches.scene.in_hand(pawn), Some(item));
    assert!(switches.scene.on_floor(held));
}

#[test]
fn a_switch_that_cannot_fire_yet_is_nothing_to_press_for() {
    let mut switches = Switches::new(WhenFull::Trade, 1);
    let pawn = switches.scene.pawns[0];
    switches.seams = SeamStage::default();
    let edit = |switches: &Switches, edit: fn(&mut TriggerVolumeComponent)| {
        let mut registry = switches.scene.ctx.registry.borrow_mut();
        let trigger = registry.get_component::<TriggerVolumeComponent>(switches.trigger);
        let mut trigger = trigger.unwrap().clone();
        edit(&mut trigger);
        registry.set_component(switches.trigger, trigger).unwrap();
    };
    switches.press(&[]);
    assert!(switches.choice().world_use);
    for unable in [
        (|trigger| trigger.armed = false) as fn(&mut TriggerVolumeComponent),
        |trigger| {
            trigger.fire_mode = TriggerFireMode::Once;
            trigger.latched = true;
        },
        |trigger| trigger.rearm_remaining_ms = 5000.0,
    ] {
        edit(&switches, unable);
        switches.press(&[]);
        assert!(!switches.choice().world_use);
        edit(&switches, |trigger| {
            trigger.armed = true;
            trigger.fire_mode = TriggerFireMode::Multiple;
            trigger.latched = false;
            trigger.rearm_remaining_ms = 0.0;
        });
    }

    // So a press beside it trades.
    edit(&switches, |trigger| trigger.armed = false);
    switches.scene.give(pawn, "pistol");
    let item = switches.scene.place("rifle", NEAR);
    switches.press(&[(pawn, Press::Use)]);
    assert_eq!(switches.scene.in_hand(pawn), Some(item));
}
