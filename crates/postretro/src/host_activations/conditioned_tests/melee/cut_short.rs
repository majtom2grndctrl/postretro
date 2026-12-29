// A swing the host's pawn stops short, and declarations that come after it.

use super::*;

const START: u32 = 1000;
const CUT: u32 = START + 6;
/// Far outside any swing.
const AWAY: Vec3 = Vec3::new(0.0, 0.0, 50.0);

/// Two strikes, each a 120 degree arc open for 250 ms: ticks 0 to 15. The
/// chain opens on tick 18.
fn combo_blade() -> WeaponDescriptor {
    let strike = |name: &str| {
        json!({
            "kind": "strike", "name": name, "arc": 120,
            "swingMs": 400, "window": { "startMs": 0, "endMs": 250 },
            "chain": { "startMs": 300, "endMs": 5000 },
        })
    };
    blade(json!({
        "trigger": "press", "recoveryMs": 300, "steps": [strike("one"), strike("two")],
    }))
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Cut {
    Switch,
    Drop,
    Death,
    Vault,
    HotReload,
}

/// Cut the host's swing just ahead of `CUT`'s command.
fn cut(fixture: &Fixture, cut: Cut) {
    let mut registry = fixture.host.borrow_mut();
    let (pawn, weapon) = (fixture.host_actors.pawn, fixture.host_actors.weapon);
    match cut {
        // The client's own command brings the switch, and `vault_ticks` the vault.
        Cut::Switch | Cut::Vault => {}
        Cut::Drop => {
            let mut dropped = registry
                .get_component::<WeaponComponent>(weapon)
                .unwrap()
                .clone();
            dropped.cancel_activation();
            registry.set_component(weapon, dropped).unwrap();
            let mut inventory = registry.get_component::<Inventory>(pawn).unwrap().clone();
            inventory.wieldables[0] = None;
            registry.set_component(pawn, inventory).unwrap();
        }
        Cut::Death => {
            let mut dead = registry
                .get_component::<HealthComponent>(pawn)
                .unwrap()
                .clone();
            dead.current = 0.0;
            registry.set_component(pawn, dead).unwrap();
        }
        Cut::HotReload => {
            let reloaded = WeaponComponent::from_descriptor_with_canonical(
                &combo_blade(),
                Some("conditioned-weapon"),
            );
            registry.set_component(weapon, reloaded).unwrap();
        }
    }
}

// Regression: P15.
#[test]
fn conditioned_melee_cut_swing_lands_only_what_was_struck_before_the_cut() {
    for link in links() {
        for kind in [
            Cut::Switch,
            Cut::Drop,
            Cut::Death,
            Cut::Vault,
            Cut::HotReload,
        ] {
            let mut fixture = Fixture::new(link, combo_blade());
            fixture.equip_second(&combo_blade());
            fixture.stand_target(at(0.0, 1.5), Vec3::splat(0.1));
            // The client swings past neither, so only the test declares them.
            let before = fixture.add_body(AWAY, at(30.0, 1.5));
            let after = fixture.add_body(AWAY, at(-30.0, 1.5));
            if kind == Cut::Vault {
                fixture.vault_ticks = Some(CUT..CUT + 3);
            }
            fixture.idle(START - 60, 60);
            for offset in 0..160 {
                let tick = START + offset;
                if fixture.about_to_resolve(CUT) {
                    cut(&fixture, kind);
                }
                if offset == 80 {
                    let start = primary(START);
                    fixture.declare_struck(start, CUT - 1, before, at(30.0, 1.4));
                    fixture.declare_struck(start, CUT, after, at(-30.0, 1.4));
                }
                let mut command = if offset == 0 { press() } else { neutral() };
                if kind == Cut::Switch && tick == CUT {
                    command.select_slot = Some(1);
                }
                fixture.step(tick, command);
                if tick == CUT + 1 && kind == Cut::Switch {
                    assert_eq!(fixture.predicted.kept_for_test(), 1, "it did declare");
                }
            }
            near(fixture.damage(), 5.0);
            near(fixture.hurt(before), 5.0);
            assert_eq!(fixture.hurt(after), 0.0, "{kind:?}");
            assert_eq!(fixture.verdicts.len(), 1, "{kind:?}");
            let registry = fixture.host.borrow();
            let weapon = registry
                .get_component::<WeaponComponent>(fixture.host_actors.weapon)
                .unwrap();
            let next = weapon.continued_chain(ActivationLane::Primary, None, START + 20);
            assert!(next.is_none(), "{kind:?} ends the combo");
        }
    }
}

// Regression: P16.
#[test]
fn conditioned_melee_late_declaration_lands_by_its_stamp_while_its_shot_is_open() {
    const LAST: u32 = START + 15;
    let too_late = postretro_combat_model::MAX_OPEN_SHOT_AGE_TICKS + 10;
    for link in [LinkConfig::perfect(), links()[1]] {
        for (stamp, late, lands) in [
            (LAST, 60, true),
            (LAST + 1, 60, false),
            (START - 1, 60, false),
            (LAST, too_late, false),
        ] {
            let mut fixture = Fixture::new(link, combo_blade());
            fixture.stand_target(AWAY, Vec3::splat(0.1));
            let body = fixture.add_body(AWAY, at(0.0, 1.5));
            fixture.idle(START - 60, 60);
            for offset in 0..late + 160 {
                let closed = resolved_on(&fixture, LAST);
                if closed.is_some_and(|closed| fixture.tick == closed + late) {
                    fixture.declare_struck(primary(START), stamp, body, at(0.0, 1.4));
                }
                let command = if offset == 0 { press() } else { neutral() };
                fixture.step(START + offset, command);
            }
            assert!(fixture.melee.declared.is_empty());
            let expected = if lands { 5.0 } else { 0.0 };
            assert_eq!(fixture.hurt(body), expected, "stamp {stamp} late {late}");
        }
    }
}
