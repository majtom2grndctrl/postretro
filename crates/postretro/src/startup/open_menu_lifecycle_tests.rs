//! How long a menu stays up: an event opens it once, and a level's own menus
//! end with it, while a pause menu lasts through a seam.
//! See: context/lib/ui.md §4 · context/lib/entity_model.md §7e

use postretro_entities::SystemReactionCommand;
use postretro_net::harness::LinkConfig;

use super::lifecycle_test_fixtures::script_ctx;
use super::open_menu_test_fixtures::*;
use super::seam_party_test_fixtures::*;
use super::seam_test_fixtures::*;
use super::*;
use crate::startup::LevelRequest;

const NEAR: u64 = 41;
const FAR: u64 = 42;

/// How the party leaves the level.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Way {
    /// A seam, with no loading screen for the host.
    Swap,
    /// A seam, behind one.
    Classic,
    LoadLevel,
    RestartLevel,
}

impl Way {
    const ALL: [Self; 4] = [
        Self::Swap,
        Self::Classic,
        Self::LoadLevel,
        Self::RestartLevel,
    ];

    /// The host leaves by it, `inside` beside them at a seam. No frame after the
    /// one that asks.
    fn leave(self, party: &mut Party, inside: &[u64]) {
        match self {
            Self::Swap => party.swap(inside),
            Self::Classic => {
                party.reads_ahead = false;
                party.stand_in_the_door(inside);
                party.app().enqueue_level_request(LevelRequest::Seam {
                    catalog_id: DESTINATION.into(),
                    seam: DOOR.into(),
                    held: None,
                });
                party.frame();
            }
            Self::LoadLevel => self.run(
                party,
                SystemReactionCommand::LoadLevel {
                    map: DESTINATION.into(),
                    dispatch_source: "test".into(),
                },
            ),
            Self::RestartLevel => self.run(
                party,
                SystemReactionCommand::RestartLevel {
                    dispatch_source: "test".into(),
                },
            ),
        }
    }

    fn run(self, party: &mut Party, command: SystemReactionCommand) {
        let ctx = script_ctx(party.app());
        ctx.system_commands.push(command);
        party.app().dispatch_system_commands();
        party.frame();
    }

    fn is_a_seam(self) -> bool {
        matches!(self, Self::Swap | Self::Classic)
    }
}

fn slow() -> LinkConfig {
    LinkConfig {
        // Ten of the party's frames on the way to a guest.
        delay: 600,
        jitter: 0,
        loss_probability: 0.0,
        seed: 1,
    }
}

#[test]
fn p18_duplicate_suppression_p19_seam_closes_event_menus_and_children_keeps_pause_and_load_closes_all()
 {
    // Twice at the counter before the first menu arrives.
    let mut party = shopping(shops, &[NEAR]);
    party.relay.condition(NEAR, slow());
    for _ in 0..2 {
        party.stand(NEAR, plate("counter"));
        party.frames(2);
        party.stand(NEAR, aside(1));
        party.frames(2);
        assert!(guest_menus(&party, NEAR).is_empty(), "it is on its way");
    }
    party.frames(60);
    assert_eq!(guest_menus(&party, NEAR), ["shop"]);
    close(guest_app(&mut party, NEAR));
    party.frames(30);
    assert!(guest_menus(&party, NEAR).is_empty());

    for way in Way::ALL {
        let mut party = shopping(shops, &[NEAR, FAR]);
        // A shop over a pause menu, and a menu its own button opened over that.
        party.app().toggle_pause_menu();
        guest_app(&mut party, NEAR).toggle_pause_menu();
        party.stand_host(plate("counter"));
        party.stand(NEAR, plate("counter") + Vec3::Z * 1.5);
        party.frames(12);
        press(party.app(), "shop.confirm");
        press(guest_app(&mut party, NEAR), "shop.confirm");
        let all = [PAUSE, "shop", "confirm"];
        assert_eq!(menus(&party.relay.app), all, "{way:?}");
        assert_eq!(guest_menus(&party, NEAR), all, "{way:?}");

        // And one on its way as the host leaves.
        party.relay.condition(FAR, slow());
        party.stand(FAR, plate("counter") - Vec3::Z * 1.5);
        party.frame();
        assert!(guest_menus(&party, FAR).is_empty(), "{way:?}");

        way.leave(&mut party, &[NEAR]);
        party.until_all_play();
        let stays: &[&str] = if way.is_a_seam() { &[PAUSE] } else { &[] };
        assert_eq!(menus(&party.relay.app), stays, "{way:?}: the host");
        assert_eq!(guest_menus(&party, NEAR), stays, "{way:?}: the guest");
        assert!(guest_menus(&party, FAR).is_empty(), "{way:?}: on its way");
    }
}

#[test]
fn p40_same_tick_open_menu_and_load_level_clears_while_level_load_and_seam_arrive_stay_up() {
    for (levels, greeting) in [
        (shops as Levels, &[][..]),
        (shops_then_a_greeting, &["welcome"][..]),
    ] {
        for tag in ["ask_go", "go_ask"] {
            let mut party = shopping(levels, &[NEAR]);
            party.stand(NEAR, plate(tag));
            party.until_all_play_at(DESTINATION);
            assert_eq!(menus(&party.relay.app), greeting, "{tag}: the host");
            assert_eq!(guest_menus(&party, NEAR), greeting, "{tag}: the guest");

            let mut solo = Solo::of(levels);
            solo.stand(plate(tag));
            solo.frames(30);
            assert_eq!(solo.app.running_level_identity(), identity(DESTINATION));
            assert_eq!(menus(&solo.app), greeting, "{tag}: alone");
        }
    }

    for way in [Way::Swap, Way::Classic] {
        let mut party = shopping(shops_then_a_greeting_at_the_door, &[NEAR, FAR]);
        party.stand_host(plate("counter"));
        party.frames(12);
        assert_eq!(menus(&party.relay.app), ["shop"]);
        way.leave(&mut party, &[NEAR]);
        party.until_all_play();
        assert_eq!(menus(&party.relay.app), ["welcome"], "{way:?}: the host");
        assert_eq!(guest_menus(&party, NEAR), ["welcome"], "{way:?}: with them");
        assert!(guest_menus(&party, FAR).is_empty(), "{way:?}: left behind");
    }
}

#[test]
fn a_menu_opened_as_the_level_restarts_is_not_up_in_it() {
    let mut party = shopping(shops, &[NEAR]);
    party.stand(NEAR, plate("again"));
    party.frames(3);
    party.until_all_play();
    assert!(menus(&party.relay.app).is_empty());
    assert!(guest_menus(&party, NEAR).is_empty());
}

// A press a `wait` holds back is a press still.
#[test]
fn a_menu_a_button_opened_stays_up_through_a_seam_even_after_a_wait() {
    let mut party = shopping(shops, &[]);
    press(party.app(), "shop.slow");
    party.frames(30);
    assert_eq!(menus(&party.relay.app), ["confirm"]);
    Way::Classic.leave(&mut party, &[]);
    party.until_all_play();
    assert_eq!(menus(&party.relay.app), ["confirm"]);
}
