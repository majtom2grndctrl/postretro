//! What a press does once its player has walked off, or the level has changed.

use super::*;
use crate::startup::{LevelRequest, LevelSource};

const SEEN: [&str; 2] = ["cash", "slugs"];

#[test]
fn a_press_sells_at_the_counter_and_nothing_once_its_player_has_left_it() {
    for who in [Who::Host, Who::Guest(NEAR)] {
        let mut party = open(&[NEAR]);
        hold(&party, who, "cash", 200);
        for _ in 0..3 {
            stand_at(&mut party, who, on_plate("counter"));
            party.frames(6);
            stand_at(&mut party, who, aside(1));
            party.frames(6);
        }
        assert_eq!(menus_of(&party, who), ["shop"], "{who:?}: still open");
        press_shop(&mut party, who, "vendHere");
        party.frames(4);
        assert_eq!(counts(&party, who, SEEN), [200, 0], "{who:?}: walked off");

        clear_menus(&mut party, who);
        stand_at(&mut party, who, on_plate("counter"));
        party.frames(6);
        press_shop(&mut party, who, "vendHere");
        party.frames(4);
        assert_eq!(counts(&party, who, SEEN), [150, 8], "{who:?}: at it");
    }
}

#[test]
fn p16_a_press_as_the_level_changes_sells_nothing_in_the_next() {
    for who in [Who::Host, Who::Guest(NEAR)] {
        let mut party = open(&[NEAR]);
        hold(&party, who, "cash", 200);
        press_shop(&mut party, who, "vend");
        let next = LevelRequest::Load(LevelSource::Catalog(DESTINATION.into()));
        party.app().enqueue_level_request(next);
        party.until_all_play_at(DESTINATION);
        assert_eq!(counts(&party, who, SEEN), [200, 0], "{who:?}");

        // It is the ask that went, not the shop.
        press_shop(&mut party, who, "vend");
        party.frames(4);
        assert_eq!(counts(&party, who, SEEN), [150, 8], "{who:?}");
    }
}
