use super::*;

#[test]
fn p31_same_tick_last_shell_spend_and_purchase_fires_no_empty_becomes() {
    for who in [Who::Host, Who::Guest(NEAR)] {
        for (buys, left) in [(true, [8, 0]), (false, [0, 1])] {
            let mut party = open(&[NEAR]);
            hold(&party, who, "slugs", 1);
            hold(&party, who, "cash", 50);
            party.frames(3);
            let empty = counts(&party, who, ["empty"]);
            stand_at(&mut party, who, on_plate("drain"));
            if buys {
                press_shop(&mut party, who, "vend");
            }
            party.frame();
            assert_eq!(counts(&party, who, ["slugs"]), [left[0]], "{who:?}, {buys}");
            party.frames(3);
            let now = counts(&party, who, ["empty"]);
            assert_eq!(now[0] - empty[0], left[1], "{who:?}, {buys}");
        }
    }
}
