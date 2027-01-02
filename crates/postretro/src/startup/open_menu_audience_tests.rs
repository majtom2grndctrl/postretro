//! Whose screen a menu opens on: whoever set off the trigger or the player
//! event, or the audience the script names, over whatever link they play on.
//! See: context/lib/scripting.md §12 · context/lib/networking.md §Presentation events

use postretro_net::harness::LinkConfig;
use postretro_test_log_capture::LogCapture;

use super::open_menu_test_fixtures::*;
use super::seam_party_test_fixtures::*;
use super::seam_test_fixtures::local_pawn;
use super::*;

const NEAR: u64 = 41;
const FAR: u64 = 42;
const NONE: [&str; 0] = [];
/// Longer than the plates' `wait`, with the link on top.
const A_WAIT: usize = 60;

/// Who has which menus up: the host, [`NEAR`], [`FAR`].
#[track_caller]
fn assert_up(party: &Party, host: &[&str], near: &[&str], far: &[&str], what: &str) {
    assert_eq!(menus(&party.relay.app), host, "{what}: the host");
    assert_eq!(guest_menus(party, NEAR), near, "{what}: the near guest");
    assert_eq!(guest_menus(party, FAR), far, "{what}: the far guest");
}

/// `id` steps onto `tag`'s plate and a few frames pass.
fn step_on(party: &mut Party, id: u64, tag: &str) {
    party.stand(id, plate(tag));
    party.frames(12);
}

#[test]
fn trigger_and_player_event_audiences_post_wait_lossy_link_delivery_departed_guest_and_dialog_on_commit()
 {
    // Whoever set the trigger off, with no audience named.
    let mut party = shopping(shops, &[NEAR, FAR]);
    step_on(&mut party, NEAR, "counter");
    assert_up(&party, &[], &["shop"], &[], "a guest at the counter");
    party.stand_host(plate("counter") + Vec3::Z * 1.5);
    party.frames(12);
    assert_up(&party, &["shop"], &["shop"], &[], "the host at it too");

    // Everyone.
    let mut party = shopping(shops, &[NEAR, FAR]);
    step_on(&mut party, NEAR, "bell");
    assert_up(&party, &["shop"], &["shop"], &["shop"], "the bell");

    // Each who stands in the trigger.
    let mut party = shopping(shops, &[NEAR, FAR]);
    step_on(&mut party, FAR, "crowd");
    close(guest_app(&mut party, FAR));
    party.stand(NEAR, plate("crowd") + Vec3::Z * 1.5);
    party.frames(12);
    assert_up(&party, &[], &["shop"], &["shop"], "the crowd");

    // A link that delays and loses: it opens, and once.
    for seed in 0..6 {
        let mut party = shopping(shops, &[NEAR, FAR]);
        let link = LinkConfig {
            delay: 60,
            jitter: 90,
            loss_probability: 0.4,
            seed,
        };
        party.relay.condition(NEAR, link);
        party.stand(NEAR, plate("counter"));
        party.until("the menu opens", |party| {
            !guest_menus(party, NEAR).is_empty()
        });
        close(guest_app(&mut party, NEAR));
        party.frames(60);
        assert_up(&party, &[], &[], &[], "closed, and nothing opens it again");
    }

    // The player an event is about.
    let mut party = shopping(shops, &[NEAR, FAR]);
    party.wound(party.relay.pawn(FAR).unwrap(), 40.0);
    party.frames(12);
    assert_up(&party, &[], &[], &["perks"], "the wounded guest");
    party.wound(local_pawn(&party.relay.app), 40.0);
    party.frames(12);
    assert_up(&party, &["perks"], &[], &["perks"], "and the host");

    // After a `wait`, whoever it would have opened for before it.
    let mut party = shopping(shops, &[NEAR, FAR]);
    step_on(&mut party, NEAR, "later");
    party.stand(NEAR, aside(1));
    assert_up(&party, &[], &[], &[], "it waits");
    party.frames(A_WAIT);
    assert_up(&party, &[], &["shop"], &[], "it has waited");

    let mut party = shopping(shops, &[NEAR, FAR]);
    step_on(&mut party, NEAR, "later_all");
    assert_up(&party, &[], &[], &[], "it waits for all");
    party.frames(A_WAIT);
    assert_up(&party, &["shop"], &["shop"], &["shop"], "and opens for all");

    // A guest who left before it opened: nobody sees it in their place.
    let logged = LogCapture::start();
    let mut party = shopping(shops, &[NEAR, FAR]);
    step_on(&mut party, NEAR, "later");
    party.leave(NEAR);
    party.frames(A_WAIT);
    assert_eq!(menus(&party.relay.app), NONE, "the host");
    assert_eq!(guest_menus(&party, FAR), NONE, "the guest who stayed");
    let records = logged.records();
    let errors: Vec<_> = records
        .iter()
        .filter(|record| record.level == log::Level::Error)
        .filter(|record| record.target.starts_with("postretro"))
        .collect();
    assert!(errors.is_empty(), "{errors:?}");

    // A button opens it on the machine it was pressed on.
    let mut party = shopping(shops, &[NEAR, FAR]);
    press(&mut party.relay.app, "shop.confirm");
    party.frames(12);
    assert_up(&party, &["confirm"], &[], &[], "the host's button");
    press(guest_app(&mut party, NEAR), "shop.confirm");
    party.frames(12);
    assert_up(&party, &["confirm"], &["confirm"], &[], "the guest's");

    // A dialog goes the same ways, and what it commits runs where it opened.
    let mut party = shopping(shops, &[NEAR, FAR]);
    step_on(&mut party, NEAR, "desk");
    assert_up(&party, &[], &["offer"], &[], "a guest at the desk");
    press(
        guest_app(&mut party, NEAR),
        postretro_ui::actions::COMMIT_TEXT_ENTRY_ACTION,
    );
    party.frames(12);
    assert_up(&party, &[], &["thanks"], &[], "the offer is taken");

    let mut party = shopping(shops, &[NEAR, FAR]);
    step_on(&mut party, FAR, "shout");
    assert_up(
        &party,
        &["offer"],
        &["offer"],
        &["offer"],
        "an offer to all",
    );
    press(
        &mut party.relay.app,
        postretro_ui::actions::COMMIT_TEXT_ENTRY_ACTION,
    );
    party.frames(12);
    assert_up(
        &party,
        &["thanks"],
        &["offer"],
        &["offer"],
        "the host takes it",
    );
}

#[test]
fn a_player_alone_gets_their_triggers_and_events_menus() {
    for (tag, menu) in [
        ("counter", "shop"),
        ("bell", "shop"),
        ("desk", "offer"),
        ("later", "shop"),
        ("later_all", "shop"),
        ("crowd", "shop"),
    ] {
        let mut solo = Solo::of(shops);
        solo.stand(plate(tag));
        solo.frames(40);
        assert_eq!(menus(&solo.app), [menu], "{tag}");
    }
}
