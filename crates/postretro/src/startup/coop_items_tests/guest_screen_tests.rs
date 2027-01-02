//! Limits, health and a full loadout as a guest's own screen shows them: while
//! an upgrade changes them, in the next level, and after a dropped connection.

use super::*;

const BOX: Spot = [160, 0];
const UPGRADE: Spot = [288, 0];

/// A count or health on `who`'s screen, and the limit beside it.
fn shown(coop: &Coop, who: usize, count: &str, limit: &str) -> [f32; 2] {
    [count, limit].map(|slot| coop.number(who, slot))
}

fn shells(coop: &Coop, who: usize) -> [f32; 2] {
    shown(
        coop,
        who,
        "player.resource.shells",
        "player.resource.shells.max",
    )
}

fn health(coop: &Coop, who: usize) -> [f32; 2] {
    shown(coop, who, "player.health", "player.maxHealth")
}

#[test]
fn a_belt_raises_its_owners_limit_on_their_own_screen_and_a_refused_box_then_fits() {
    let mut map = room();
    add_point(&mut map, "shell_box", BOX, &[]);
    add_point(&mut map, "belt", UPGRADE, &[]);
    let source = mod_of("{ loadout: [], slots: 2 }", "");
    let mut coop = Coop::with(source, map, &[Some(1), Some(2)]);
    for who in [1, 2] {
        coop.give(who, "shells", 50);
        coop.stand(who, BOX);
    }
    coop.frames(ROUND_TRIP);
    assert_eq!(coop.who_sees("shell_box", BOX), [0, 1, 2], "both are full");
    coop.stand(2, ASIDE[2]);

    coop.stand(1, UPGRADE);
    coop.frames(ROUND_TRIP);
    assert_eq!(shells(&coop, 1), [50.0, 60.0], "more room, no more shells");
    assert_eq!(shells(&coop, 2), [50.0, 50.0]);

    // Two boxes hold more than the room there is now.
    for count in [58.0, 60.0] {
        coop.fire("shell_box");
        coop.stand(1, BOX);
        coop.frames(ROUND_TRIP);
        assert!(coop.who_sees("shell_box", BOX).is_empty());
        assert_eq!(shells(&coop, 1), [count, 60.0]);
        coop.stand(1, ASIDE[1]);
        coop.frames(ROUND_TRIP);
    }

    // What no longer fits is kept until the level ends.
    coop.set_own(1, "skills.belt", 0.0);
    coop.frames(ROUND_TRIP);
    assert_eq!(shells(&coop, 1), [60.0, 50.0]);
    coop.change_level();
    assert_eq!(shells(&coop, 1), [50.0, 50.0]);
    coop.assert_counts_agree("in the next level");
}

#[test]
fn a_tonic_raises_its_owners_maximum_health_on_their_own_screen_and_heals_nothing() {
    let mut map = room();
    add_point(&mut map, "medkit", BOX, &[]);
    add_point(&mut map, "tonic", UPGRADE, &[]);
    let source = mod_of("{ loadout: [], slots: 2 }", "");
    let mut coop = Coop::with(source, map, &[Some(1), Some(2)]);
    coop.set_health(1, 90.0);
    coop.stand(1, UPGRADE);
    coop.frames(ROUND_TRIP);
    assert_eq!(health(&coop, 1), [90.0, 110.0]);
    assert_eq!(health(&coop, 2), [100.0, 100.0]);

    coop.face(1, BOX);
    coop.tap(1, KeyCode::KeyE);
    assert!(coop.who_sees("medkit", BOX).is_empty());
    assert_eq!(
        health(&coop, 1),
        [110.0, 110.0],
        "above what the level started with"
    );

    coop.set_own(1, "skills.vigor", -3.0);
    coop.frames(ROUND_TRIP);
    assert_eq!(health(&coop, 1), [70.0, 70.0]);
    coop.change_level();
    assert_eq!(
        health(&coop, 1),
        [70.0, 70.0],
        "their own maximum there too"
    );
    assert_eq!(health(&coop, 2), [100.0, 100.0]);
}

#[test]
fn a_guest_starts_with_what_refills_full_and_keeps_their_cash_and_the_rest() {
    let source = mod_of("{ loadout: [shotgun], slots: 2 }", "");
    let mut coop = Coop::with(source, room(), &[Some(1), Some(2)]);
    let counts = |coop: &Coop, who: usize| {
        ["cells", "shells", "slugs", "cash"]
            .map(|name| coop.number(who, &format!("player.resource.{name}")))
    };
    for who in [1, 2] {
        assert_eq!(counts(&coop, who), [4.0, 20.0, 0.0, 0.0], "player {who}");
    }

    coop.give(1, "cash", 30);
    coop.give(1, "shells", 12);
    coop.change_level();
    assert_eq!(counts(&coop, 1), [4.0, 12.0, 0.0, 30.0], "the next level");
    assert_eq!(counts(&coop, 2), [4.0, 20.0, 0.0, 0.0]);

    coop.leave(1);
    coop.rejoin(1);
    coop.frames(ROUND_TRIP);
    assert_eq!(counts(&coop, 1), [4.0, 12.0, 0.0, 30.0], "back again");
    coop.assert_counts_agree("back again");
}

#[test]
fn a_guest_cycles_to_their_sixty_fourth_weapon_fires_it_and_still_holds_it_later() {
    let source = mod_ending(
        r#"
        const guns = Array.from({ length: 64 }, (_, n) => defineEntity({
          canonicalName: `gun_${n}`,
          components: {
            weapon: {
              damage: 1, range: 64, resolution: "hitscan", primary: shot,
              ammo: { resource: slugs, costPerShot: 2 },
            },
          },
        }));
        export default defineMod({
          ...base, entities: [...items, ...guns, body({ loadout: guns, slots: 64 })],
        });
        "#,
    );
    let mut coop = Coop::with(source, room(), &[Some(1)]);
    coop.give(1, "slugs", 9);
    coop.scroll_up(1);
    let check = |coop: &mut Coop, left: u32, when: &str| {
        assert_eq!(coop.arms(1).len(), 64, "{when}");
        assert_eq!(coop.in_hand(1).0, "gun_63", "{when}: to the host");
        let held = coop.text(1, "player.weapon.current");
        assert_eq!(held, "gun_63", "{when}: on their own screen");
        coop.pull(1);
        assert_eq!(coop.carries(1, "slugs").0, left, "{when}");
        coop.assert_counts_agree(when);
    };
    check(&mut coop, 7, "cycled to");
    coop.change_level();
    check(&mut coop, 5, "the next level");
    coop.leave(1);
    coop.rejoin(1);
    coop.frames(ROUND_TRIP);
    check(&mut coop, 3, "back again");
}
