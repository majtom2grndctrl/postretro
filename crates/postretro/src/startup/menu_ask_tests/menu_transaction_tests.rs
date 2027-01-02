//! What a transaction's own rules come to when a button asks for it.

use super::*;

/// The price the gym's menu shows on the host's screen.
fn shown_price(app: &mut App) -> String {
    let stack = &mut app.session.as_mut().unwrap().modal_stack;
    if stack.active_name() != Some("gym") {
        stack.push_named("gym", None);
    }
    let texts = draw_data(app).texts.into_iter().map(|text| text.content);
    texts
        .filter(|text| text.trim().parse::<f32>().is_ok())
        .collect::<Vec<_>>()
        .join(" ")
}

#[test]
fn a_menu_shows_what_the_next_level_costs_and_the_host_refuses_past_the_last() {
    let host = Who::Host;
    let mut party = open(&[]);
    hold(&party, host, "xp", 350);
    for (price, left, vigor) in [("100", 250, 1.0), ("200", 50, 2.0)] {
        assert_eq!(shown_price(party.app()), price);
        press_at(party.app(), "gym", "raiseVigor");
        party.frames(2);
        assert_eq!(counts(&party, host, ["xp"]), [left]);
        assert_eq!(own(&party, host, "skills.vigor"), vigor);
    }
    clear_menus(&mut party, host);
    hold(&party, host, "xp", 900);
    press_at(party.app(), "gym", "raiseVigor");
    party.frames(2);
    assert_eq!(counts(&party, host, ["xp", "sold", "denied"]), [900, 2, 1]);
}

#[test]
fn a_button_that_would_take_twenty_slugs_to_give_eight_is_refused() {
    for who in [Who::Host, Who::Guest(NEAR)] {
        let armed = "export default shopWith(events, body([tradeGun]));";
        let mut party = open_as(armed, market, &[NEAR]);
        hold(&party, who, "slugs", 20);
        hold(&party, who, "cash", 50);
        press_shop(&mut party, who, "gunForSlugs");
        party.frames(4);
        let seen = ["slugs", "cash", "denied"];
        assert_eq!(counts(&party, who, seen), [20, 50, 1], "{who:?}");

        // Paid in something else, the same gun's slugs are for sale.
        hold(&party, who, "slugs", 0);
        press_shop(&mut party, who, "gunForCash");
        party.frames(4);
        assert_eq!(counts(&party, who, seen), [8, 0, 1], "{who:?}");
    }
}

#[test]
fn p42_a_request_that_sells_then_loads_a_level_is_heard_selling_first() {
    for who in [Who::Host, Who::Guest(NEAR)] {
        let mut party = open(&[NEAR]);
        hold(&party, who, "cash", 50);
        press_shop(&mut party, who, "shopAndGo");
        party.frame();
        let seen = ["cash", "slugs", "vended"];
        assert_eq!(counts(&party, who, seen), [0, 8, 1], "{who:?}");
        assert!(!party.app().level_requests.is_empty(), "{who:?}: it leaves");
        party.until_all_play_at(DESTINATION);
    }
}

#[test]
fn p23_a_machine_stepped_on_sells_before_a_button_pressed_the_same_tick() {
    for who in [Who::Host, Who::Guest(NEAR)] {
        let mut party = open(&[NEAR]);
        hold(&party, who, "cash", 60);
        press_shop(&mut party, who, "vend");
        stand_at(&mut party, who, on_plate("machine"));
        party.frame();
        let seen = ["cash", "snacks", "slugs", "sold", "denied"];
        assert_eq!(counts(&party, who, seen), [10, 1, 0, 1, 1], "{who:?}");
    }
}

#[test]
fn a_dead_player_and_one_who_may_not_touch_buy_nothing_by_button() {
    for who in [Who::Host, Who::Guest(NEAR)] {
        let seen = ["cash", "slugs", "denied"];
        let mut party = open(&[NEAR]);
        hold(&party, who, "cash", 50);
        party.wound(pawn(&party, who), 0.0);
        press_shop(&mut party, who, "vend");
        party.frames(4);
        assert_eq!(counts(&party, who, seen), [50, 0, 1], "{who:?}: dead");

        let mut party = open_as(WITH_STATES, market, &[NEAR]);
        hold(&party, who, "cash", 50);
        for (state, left) in [("down", [50, 0, 1]), ("up", [0, 8, 1])] {
            enter_state(&party, who, state);
            party.frames(2);
            press_shop(&mut party, who, "vend");
            party.frames(4);
            assert_eq!(counts(&party, who, seen), left, "{who:?}: {state}");
            clear_menus(&mut party, who);
        }
    }
}
