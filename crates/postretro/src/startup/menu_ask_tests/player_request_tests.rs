use log::Level;
use postretro_foundation::asks::Ask;
use postretro_scripting_core::data_descriptors::RegisteredUiTree;
use postretro_scripting_core::runtime::{Frontend, MenuCamera};
use postretro_test_log_capture::LogCapture;
use postretro_ui::modal_stack::ModalStack;

use super::*;

/// The first start of the source level.
const START: Vec3 = Vec3::new(-10.0, 0.0, -10.0);

/// [`market`], whose first start has a box of shells on it and the machine
/// under it.
fn market_at_the_start(id: &str) -> LevelWorld {
    let mut world = with_a_box(market(id), START + Vec3::Y * 0.3);
    let mut machine = plate_volume("machine", START + Vec3::Y * 1.2);
    machine.name = "machine at the start".to_owned();
    world.trigger_volumes.push(machine);
    world
}

#[test]
fn p20_opposite_when_subscriptions_toggle_once_per_press() {
    for (who, other) in [(Who::Host, Who::Guest(NEAR)), (Who::Guest(NEAR), Who::Host)] {
        let mut party = open(&[NEAR]);
        for lit in [1.0, 0.0, 1.0] {
            press_shop(&mut party, who, "useLamp");
            party.frames(4);
            assert_eq!(own(&party, who, "skills.lamp"), lit, "{who:?}");
            assert_eq!(own(&party, other, "skills.lamp"), 0.0, "{who:?}");
        }
        // Both presses are answered on one tick, each by what the last one left.
        press_shop(&mut party, who, "useLamp");
        press_shop(&mut party, who, "useLamp");
        party.frames(4);
        assert_eq!(own(&party, who, "skills.lamp"), 1.0, "{who:?}");
    }
}

#[test]
fn a_dead_players_respawn_request_brings_back_them_alone_and_a_living_ones_does_nothing() {
    for (who, other) in [(Who::Host, Who::Guest(NEAR)), (Who::Guest(NEAR), Who::Host)] {
        let mut party = open(&[NEAR]);
        party.wound(pawn(&party, who), 0.0);
        party.wound(pawn(&party, other), 0.0);
        party.frames(4);
        let health = |party: &Party| [who, other].map(|who| party.health(pawn(party, who)));
        assert_eq!(health(&party), [0.0, 0.0], "fixture: nobody gets up alone");

        press_shop(&mut party, who, "respawnMe");
        party.frames(6);
        assert_eq!(health(&party), [FULL, 0.0], "{who:?}");

        party.wound(pawn(&party, who), 60.0);
        press_shop(&mut party, who, "respawnMe");
        party.frames(6);
        assert_eq!(health(&party), [60.0, 0.0], "{who:?}: living");
    }
}

#[test]
fn a_downed_players_request_is_heard_except_where_it_asks_that_they_stand() {
    for who in [Who::Host, Who::Guest(NEAR)] {
        let mut party = open_as(WITH_STATES, market, &[NEAR]);
        for (state, heard) in [("down", [1, 0]), ("up", [2, 1])] {
            enter_state(&party, who, state);
            party.frames(2);
            press_shop(&mut party, who, "callOut");
            party.frames(4);
            let seen = counts(&party, who, ["called", "calledUp"]);
            assert_eq!(seen, heard, "{who:?}: {state}");
        }
    }
}

// What a player's components store is still the limit the tick began with.
#[test]
fn a_requests_when_reads_a_limit_as_the_sale_before_it_on_the_tick_left_it() {
    for who in [Who::Host, Who::Guest(NEAR)] {
        let mut party = open_as(WITH_GROWTH, market, &[NEAR]);
        hold(&party, who, "xp", 100);
        press_shop(&mut party, who, "callOut");
        on_machine_of(&mut party, who, |app| press_at(app, "gym", "raiseVigor"));
        press_shop(&mut party, who, "callOut");
        party.frames(4);
        assert_eq!(own(&party, who, "skills.vigor"), 1.0, "{who:?}");
        let heard = counts(&party, who, ["called", "calledUp"]);
        assert_eq!(heard, [2, 1], "{who:?}: the second call alone");
    }
}

#[test]
fn a_request_nothing_listens_for_warns_once_naming_it() {
    let mut party = open(&[NEAR]);
    let log = LogCapture::start();
    for who in [Who::Host, Who::Guest(NEAR), Who::Host] {
        press_shop(&mut party, who, "nobodyHears");
        party.frames(4);
    }
    log.assert_logged_once(Level::Warn, "player request `nobodyHears` did nothing");
}

#[test]
fn with_no_level_a_request_warns_once_and_a_transaction_sells_nothing() {
    let mut app = at_the_frontend();
    let log = LogCapture::start();
    for _ in 0..2 {
        press_at(&mut app, "shop", "respawnMe");
        press_at(&mut app, "shop", "vend");
    }
    log.assert_logged_once(Level::Warn, "player request `respawnMe` did nothing");
    log.assert_logged_once(Level::Warn, "transaction `vend` sold nothing");
    assert!(script_ctx(&app).asks.borrow_mut().take().is_empty());
}

/// The same level played shows that only the menu over it holds its shop shut.
#[test]
fn behind_the_frontend_menu_nothing_is_sold_heard_or_taken() {
    let seen = ["cash", "slugs", "snacks", "shells", "sold"];
    for backdrop in [true, false] {
        let mut app = at_the_frontend();
        if backdrop {
            app.session.as_mut().unwrap().frontend = Some(Frontend {
                menu_tree: "shop".to_owned(),
                background_level: Some(SOURCE.to_owned()),
                camera: MenuCamera {
                    position: [0.0; 3],
                    yaw: 0.0,
                    pitch: 0.0,
                },
            });
            assert!(app.present_frontend_menu());
        }
        let log = LogCapture::start();
        let mut solo = Solo::installed(app, market_at_the_start);
        assert_eq!(solo.app.backdrop_installed, backdrop);
        let pawn = local_pawn(&solo.app);
        hold_in(&solo.app, pawn, "cash", 100);
        press_at(&mut solo.app, "shop", "vend");
        press_at(&mut solo.app, "shop", "respawnMe");
        solo.frames(12);

        let held = seen.map(|resource| count_in(&solo.app, pawn, resource));
        if backdrop {
            assert_eq!(held, [100, 0, 0, 0, 0]);
            log.assert_logged_once(Level::Warn, "player request `respawnMe` did nothing");
            log.assert_logged_once(Level::Warn, "transaction `vend` sold nothing");
        } else {
            assert_eq!(held, [0, 8, 1, 8, 2]);
        }
    }
}

#[test]
fn a_guests_ask_that_no_button_names_is_dropped_with_one_warning() {
    let guest = Who::Guest(NEAR);
    let mut party = open(&[NEAR]);
    hold(&party, guest, "cash", 550);
    let log = LogCapture::start();
    for _ in 0..3 {
        on_machine_of(&mut party, guest, |app| {
            app.raise_ask(Ask::transaction("openVault"));
            app.raise_ask(Ask::transaction("no such thing"));
        });
        party.frames(4);
    }
    assert_eq!(counts(&party, guest, ["cash", "xp"]), [550, 0]);
    log.assert_logged_once(Level::Warn, "which no button or text entry here names");

    // What a button does name still sells to them.
    press_shop(&mut party, guest, "vend");
    party.frames(4);
    assert_eq!(counts(&party, guest, ["cash", "slugs"]), [500, 8]);
}

#[test]
fn what_a_guest_may_ask_for_follows_the_menus_as_they_are_replaced() {
    let guest = Who::Guest(NEAR);
    let mut party = open(&[NEAR]);
    hold(&party, guest, "cash", 100);
    let shop = mod_trees(&mut party).tree("shop").unwrap().clone();
    let shop = RegisteredUiTree {
        name: "shop".into(),
        tree: shop,
        always_on: false,
        hide_below: false,
    };
    // The host hears one first, so that it knows what was for sale before.
    for (menus, bought) in [
        (Some(vec![shop.clone()]), 1),
        (None, 1),
        (Some(vec![shop]), 2),
    ] {
        mod_trees(&mut party).replace_script_tree_tier(menus.into_iter().flatten(), ScopeTier::Mod);
        on_machine_of(&mut party, guest, |app| {
            app.raise_ask(Ask::transaction("penny"));
        });
        party.frames(4);
        assert_eq!(
            counts(&party, guest, ["cash", "xp"]),
            [100 - bought, bought]
        );
    }
}

fn mod_trees(party: &mut Party) -> &mut ModalStack {
    &mut party.relay.app.session.as_mut().unwrap().modal_stack
}
