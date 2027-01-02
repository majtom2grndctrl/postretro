use super::*;

#[test]
fn p26_two_players_one_tick_last_shared_stock_charges_winner_only() {
    for pair in [
        [Who::Host, Who::Guest(NEAR)],
        [Who::Guest(NEAR), Who::Host],
        [Who::Guest(NEAR), Who::Guest(FAR)],
    ] {
        let mut party = open(&[NEAR, FAR]);
        for who in pair {
            hold(&party, who, "cash", 20);
            press_shop(&mut party, who, "bomb");
        }
        assert_eq!(shared(&party, "stock.bombs"), 1.0, "nothing is sold yet");
        party.frame();

        let seen = pair.map(|who| counts(&party, who, ["cash", "xp", "sold", "denied"]));
        let (supplied, refused) = ([0, 1, 1, 0], [20, 0, 0, 1]);
        assert!(
            seen == [supplied, refused] || seen == [refused, supplied],
            "{pair:?}: {seen:?}"
        );
        assert_eq!(shared(&party, "stock.bombs"), 0.0, "{pair:?}");
    }
}
