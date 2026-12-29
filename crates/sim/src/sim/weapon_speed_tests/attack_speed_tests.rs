// The attack entry of `weaponSpeed`: resolved like the switch and reload ones.

use postretro_entities::components::weapon_speed::attack_speed;

use super::*;

fn attack(speed: NumberOrIr) -> Option<WeaponSpeedDescriptor> {
    Some(WeaponSpeedDescriptor {
        attack: Some(speed),
        ..Default::default()
    })
}

#[test]
fn attack_speed_clamps_keeps_its_last_good_value_and_warns_once() {
    let capture = LogCapture::start();
    let ctx = session(vec![npc(
        "slasher",
        attack(expr(div(input("tune.speed"), input("tune.divisor")))),
    )]);
    let id = spawn_npc(&ctx, "slasher");
    let read_attack = || attack_speed(&ctx.registry.borrow(), id);

    for (authored, clamped) in [(50.0, 10.0), (0.01, 0.1), (2.5, 2.5)] {
        set_global(&ctx, "tune.speed", authored);
        tick(&ctx);
        assert!(approx(read_attack(), clamped), "authored {authored}");
    }
    set_global(&ctx, "tune.divisor", 0.0);
    for _ in 0..30 {
        tick(&ctx);
    }
    assert!(approx(read_attack(), 2.5), "a fault keeps the last good");
    assert_eq!(fault_warnings(&capture, "slasher", "attack"), 1);
    assert_eq!(read(&ctx, id), (1.0, 1.0), "the other two stay neutral");
}

#[test]
fn a_wielder_without_an_attack_speed_swings_at_one() {
    let ctx = session(vec![
        npc("plain", None),
        npc("brisk", speeds(Some(lit(2.0)), Some(lit(2.0)))),
    ]);
    for name in ["plain", "brisk"] {
        let id = spawn_npc(&ctx, name);
        assert!(approx(attack_speed(&ctx.registry.borrow(), id), 1.0));
    }
}
