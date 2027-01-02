use super::*;

/// A mod whose players hear nothing at all.
const NO_EVENTS: &str = "export default shopWith([]);";

/// Longer than the button's `wait`.
const A_WAIT: usize = 24;

#[test]
fn click_fire_close_and_delayed_wait_fire_sell_once_even_with_no_player_events() {
    for rest in [SHOP, NO_EVENTS] {
        for (who, other) in [(Who::Host, Who::Guest(NEAR)), (Who::Guest(NEAR), Who::Host)] {
            let mut party = open_as(rest, market, &[NEAR]);
            hold(&party, who, "cash", 200);
            hold(&party, other, "cash", 200);
            let both =
                |party: &Party| [who, other].map(|who| counts(party, who, ["cash", "slugs"]));

            press_shop(&mut party, who, "buyAndClose");
            assert!(menus_of(&party, who).is_empty(), "{who:?}: it closes");
            wait_at(&mut party, who, A_WAIT);
            assert_eq!(both(&party), [[150, 8], [200, 0]], "{who:?}");

            press_shop(&mut party, who, "buyLater");
            wait_at(&mut party, who, 4);
            assert_eq!(both(&party), [[150, 8], [200, 0]], "{who:?}: it waits");
            wait_at(&mut party, who, A_WAIT);
            assert_eq!(both(&party), [[100, 16], [200, 0]], "{who:?}");
        }
    }
}
