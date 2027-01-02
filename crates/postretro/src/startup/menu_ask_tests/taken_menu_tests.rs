//! A menu that an item point's `taken` event opens.

use super::*;

const BOX: Vec3 = Vec3::new(-20.0, 0.3, 30.0);

fn market_with_a_box(id: &str) -> LevelWorld {
    let world = market(id);
    if id == SOURCE {
        with_a_box(world, BOX)
    } else {
        world
    }
}

#[test]
fn a_menu_a_take_opens_is_on_the_takers_screen_alone() {
    for (who, other) in [(Who::Host, Who::Guest(NEAR)), (Who::Guest(NEAR), Who::Host)] {
        let mut party = open_as(SHOP, market_with_a_box, &[NEAR]);
        assert!(menus_of(&party, who).is_empty(), "{who:?}");
        stand_at(&mut party, who, Vec3::new(BOX.x, 1.2, BOX.z));
        party.frames(12);
        assert_eq!(counts(&party, who, ["shells"]), [8], "{who:?} took it");
        assert_eq!(menus_of(&party, who), ["welcome"], "{who:?}");
        assert!(menus_of(&party, other).is_empty(), "{who:?}");
    }
}
