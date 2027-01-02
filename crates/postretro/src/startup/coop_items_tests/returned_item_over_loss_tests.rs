//! An item taken away from one guest and given back, over links that lose and
//! reorder what says so.

use super::*;

const AT: Spot = [160, 0];

#[test]
fn an_item_returned_again_and_again_over_a_lossy_link_ends_up_where_the_host_has_it() {
    let mut map = room();
    // Back before a lost removal has been made good.
    let keys = [("per_player", "1"), ("respawn_ms", "100")];
    add_point(&mut map, "shell_box", AT, &keys);
    let source = mod_of("{ loadout: [], slots: 2 }", "");
    let mut coop = Coop::with(source, map, &[Some(1), Some(2)]);
    coop.worsen_the_links();
    coop.stand(1, AT);
    coop.until("the first guest has taken five", |coop| {
        coop.carries(1, "shells").0 >= 40
    });
    coop.until("they carry all they may", |coop| {
        coop.carries(1, "shells").0 == 50
    });

    coop.until("it is back, and everyone sees it", |coop| {
        coop.takes("shell_box") == 0 && coop.who_sees("shell_box", AT) == [0, 1, 2]
    });
    coop.frames(3 * ROUND_TRIP);
    assert_eq!(coop.who_sees("shell_box", AT), [0, 1, 2], "no late removal");

    coop.give(1, "shells", 0);
    coop.stand(1, ASIDE[1]);
    coop.until("their screen says so", |coop| {
        coop.number(1, "player.resource.shells") == 0.0
    });
    assert!(coop.who_sees("shell_box", AT).contains(&2));
}
