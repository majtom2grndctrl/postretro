use super::*;

const SEEN: [&str; 4] = ["cash", "slugs", "sold", "denied"];

/// What a refused player hears is one `openMenu` on their own screen: it goes
/// where a sound from the same reaction would.
#[test]
fn counter_opens_for_activator_only_and_buy_button_sells_or_buzzes_for_presser_only() {
    for (who, other) in [
        (Who::Guest(NEAR), Who::Host),
        (Who::Host, Who::Guest(NEAR)),
        (Who::Guest(FAR), Who::Guest(NEAR)),
    ] {
        let mut party = open(&[NEAR, FAR]);
        stand_at(&mut party, who, on_plate("counter"));
        party.frames(12);
        assert_eq!(menus_of(&party, who), ["shop"], "{who:?}");
        assert!(menus_of(&party, other).is_empty(), "{who:?}");

        hold(&party, who, "cash", 50);
        press_shop(&mut party, who, "vend");
        party.frames(4);
        assert_eq!(counts(&party, who, SEEN), [0, 8, 1, 0], "{who:?}");
        assert_eq!(counts(&party, other, SEEN), [0; 4], "{who:?}");
        assert_eq!(menus_of(&party, who), ["shop"], "{who:?}: no buzzer");

        // Short of cash, and then with no room for what it sells.
        for (round, (cash, slugs)) in [(49, 8), (50, 24)].into_iter().enumerate() {
            hold(&party, who, "cash", cash);
            hold(&party, who, "slugs", slugs);
            press_shop(&mut party, who, "vend");
            party.frames(4);
            let refused = 1 + round as u32;
            assert_eq!(
                counts(&party, who, SEEN),
                [cash, slugs, 1, refused],
                "{who:?}"
            );
            assert_eq!(counts(&party, other, SEEN), [0; 4], "{who:?}");
            assert_eq!(menus_of(&party, who), ["shop", "buzzer"], "{who:?}");
            assert!(menus_of(&party, other).is_empty(), "{who:?}");
            clear_menus(&mut party, who);
        }
    }
}

#[test]
fn a_lone_player_buys_from_the_menu_their_counter_opened() {
    let mut app = seam_app();
    equip(&mut app, SchedulerRole::Host, &shop_mod(SHOP));
    let mut solo = Solo::playing(app, market);
    let pawn = local_pawn(&solo.app);
    hold_in(&solo.app, pawn, "cash", 60);
    solo.stand(on_plate("counter"));
    solo.frames(2);
    assert_eq!(menus(&solo.app), ["shop"]);
    press_at(&mut solo.app, "shop", "vend");
    solo.frame();
    let held = SEEN.map(|resource| count_in(&solo.app, pawn, resource));
    assert_eq!(held, [10, 8, 1, 0]);
}

#[test]
fn host_and_guest_at_counter_each_charge_and_supply_themselves() {
    let (host, guest) = (Who::Host, Who::Guest(NEAR));
    let mut party = open(&[NEAR]);
    stand_at(&mut party, host, on_plate("counter"));
    stand_at(&mut party, guest, on_plate("counter") + Vec3::Z * 1.5);
    hold(&party, host, "cash", 70);
    hold(&party, guest, "cash", 90);
    party.frames(12);

    press_shop(&mut party, guest, "vend");
    party.frames(4);
    assert_eq!(counts(&party, guest, SEEN), [40, 8, 1, 0]);
    assert_eq!(counts(&party, host, SEEN), [70, 0, 0, 0]);

    press_shop(&mut party, host, "vend");
    party.frames(4);
    assert_eq!(counts(&party, guest, SEEN), [40, 8, 1, 0]);
    assert_eq!(counts(&party, host, SEEN), [20, 8, 1, 0]);
}
