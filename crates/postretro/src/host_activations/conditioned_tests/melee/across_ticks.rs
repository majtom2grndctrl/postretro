// One swing's contacts over several client ticks: what each declaration lands,
// and what the client keeps of the swing once it can declare no more.

use super::*;

const START: u32 = 1000;
/// Far outside any swing.
const AWAY: Vec3 = Vec3::new(0.0, 0.0, 50.0);

/// A 60 degree arc open for 250 ms: ticks 0 to 15.
fn long_blade() -> WeaponDescriptor {
    blade(json!({
        "trigger": "press", "recoveryMs": 300,
        "steps": [{
            "kind": "strike", "name": "sweep", "arc": 60,
            "swingMs": 400, "window": { "startMs": 0, "endMs": 250 },
        }],
    }))
}

/// Turning 10 degrees a tick to the left from the press.
fn turning(offset: u32) -> sim::SimCommand {
    let command = if offset == 0 { press() } else { neutral() };
    turned(command, 10.0 * offset.min(15) as f32)
}

fn declared_ticks(fixture: &Fixture) -> Vec<u32> {
    let declared = &fixture.melee.declared;
    declared.iter().map(|made| made.client_tick).collect()
}

#[test]
fn conditioned_melee_swing_declares_once_per_tick_that_met_a_body_and_draws_one_verdict() {
    for link in links() {
        let mut fixture = Fixture::new(link, long_blade());
        fixture.stand_target(at(0.0, 1.5), Vec3::splat(0.1));
        let bodies = [45.0, 90.0].map(|degrees| {
            let there = at(degrees, 1.5);
            fixture.add_body(there, there)
        });
        fixture.idle(START - 60, 60);
        for offset in 0..150 {
            fixture.step(START + offset, turning(offset));
        }
        let ticks = declared_ticks(&fixture);
        assert_eq!(ticks.len(), 3, "{ticks:?}");
        assert!(ticks.is_sorted_by(|a, b| a < b), "{ticks:?}");
        assert_eq!(ticks[0], START);
        for hurt in [
            fixture.damage(),
            fixture.hurt(bodies[0]),
            fixture.hurt(bodies[1]),
        ] {
            near(hurt, 5.0);
        }
        assert_eq!(fixture.verdicts.len(), 1, "one verdict for the swing");
        assert!(fixture.verdicts[0].accept && fixture.verdicts[0].hit_accepted);
        assert_eq!(fixture.predicted.kept_for_test(), 0);
    }
}

// Regression: P36.
#[test]
fn conditioned_melee_refused_contact_leaves_the_swing_open_for_the_next_ticks() {
    for link in links() {
        for refused in [false, true] {
            let mut fixture = Fixture::new(link, long_blade());
            fixture.stand_target(at(0.0, 1.5), Vec3::splat(0.1));
            // The leading edge meets it on the tick after the press.
            let second = at(36.0, 1.5);
            let second = fixture.add_body(second, second);
            if refused {
                fixture.melee.forge = Some(|declaration| {
                    if declaration.client_tick == START {
                        declaration.records[0].point = [0.0, 0.0, 1.5];
                    }
                });
            }
            fixture.idle(START - 60, 60);
            for offset in 0..120 {
                fixture.step(START + offset, turning(offset));
            }
            assert_eq!(declared_ticks(&fixture), [START, START + 1]);
            near(fixture.damage(), if refused { 0.0 } else { 5.0 });
            near(fixture.hurt(second), 5.0);
            assert_eq!(fixture.verdicts.len(), 1);
        }
    }
}

// Regression: P13.
#[test]
fn conditioned_melee_victim_that_has_since_run_off_is_hit_where_the_client_struck_it() {
    for link in links() {
        let mut fixture = Fixture::new(link, long_blade());
        fixture.stand_target(at(0.0, 1.5), Vec3::splat(0.1));
        place_body(&fixture.host, fixture.host_actors.target, at(0.0, 7.5));
        fixture.idle(START - 60, 60);
        for offset in 0..120 {
            fixture.step(START + offset, turning(offset));
        }
        near(fixture.damage(), 5.0);
    }
}

fn place_body(registry: &RefCell<EntityRegistry>, body: EntityId, position: Vec3) {
    let transform = Transform {
        position,
        ..Default::default()
    };
    registry
        .borrow_mut()
        .set_component(body, transform)
        .unwrap();
}

#[test]
fn conditioned_melee_client_keeps_no_record_of_a_swing_that_can_declare_no_more() {
    #[derive(Debug, PartialEq)]
    enum Swing {
        Hits,
        Misses,
        CutBeforeContact,
    }
    for link in links() {
        for swing in [Swing::Hits, Swing::Misses, Swing::CutBeforeContact] {
            let mut fixture = Fixture::new(link, long_blade());
            // Met on the third tick, unless the swing is cut on the second.
            let body = if swing == Swing::Misses {
                AWAY
            } else {
                at(50.0, 1.5)
            };
            fixture.stand_target(body, Vec3::splat(0.1));
            let cut = START + 1..START + 3;
            if swing == Swing::CutBeforeContact {
                fixture.vault_ticks = Some(cut.clone());
            }
            fixture.idle(START - 60, 60);
            for offset in 0..150 {
                let tick = START + offset;
                if swing == Swing::CutBeforeContact {
                    let pawn = fixture.local_actors.pawn;
                    let vaulting = cut.contains(&tick);
                    set_vault(&mut fixture.local.borrow_mut(), pawn, vaulting, false);
                }
                fixture.step(tick, turning(offset));
                if offset == 0 {
                    assert_eq!(fixture.predicted.kept_for_test(), 1, "{swing:?}");
                }
                if offset == 16 && swing != Swing::Hits {
                    assert_eq!(fixture.predicted.kept_for_test(), 0, "{swing:?}");
                }
            }
            let declared = usize::from(swing == Swing::Hits);
            assert_eq!(fixture.melee.declared.len(), declared, "{swing:?}");
            assert_eq!(fixture.verdicts.len(), declared, "{swing:?}");
            assert_eq!(fixture.predicted.kept_for_test(), 0, "{swing:?}");
        }
    }
}

/// Swing past a body the arc covers only on the press's tick, and deliver that
/// tick's declaration `age` host ticks after the window's last tick resolved.
fn deliver_first_tick_late(age: u32) -> f32 {
    let mut fixture = Fixture::new(LinkConfig::perfect(), long_blade());
    fixture.stand_target(at(-25.0, 1.5), Vec3::splat(0.1));
    fixture.melee.hold = true;
    fixture.idle(START - 60, 60);
    let mut sent = false;
    for offset in 0..age + 60 {
        let closed = resolved_on(&fixture, START + 15);
        if closed.is_some_and(|closed| fixture.tick == closed + age) {
            fixture.send_swing_declarations();
            sent = true;
        }
        fixture.step(START + offset, turning(offset));
    }
    assert!(sent);
    assert_eq!(declared_ticks(&fixture), [START]);
    fixture.damage()
}

#[test]
fn conditioned_melee_first_ticks_declaration_lands_until_the_last_tick_its_shot_is_open() {
    let open_for = postretro_combat_model::MAX_OPEN_SHOT_AGE_TICKS;
    near(deliver_first_tick_late(open_for), 5.0);
    near(deliver_first_tick_late(open_for + 1), 0.0);
}

#[test]
fn conditioned_melee_declaration_for_a_tick_whose_command_never_left_is_refused() {
    for withheld in [false, true] {
        let mut fixture = Fixture::new(LinkConfig::perfect(), long_blade());
        fixture.stand_target(at(50.0, 1.5), Vec3::splat(0.1));
        fixture.idle(START - 60, 60);
        for offset in 0..60 {
            let tick = START + offset;
            let mut command = turning(offset);
            if withheld && fixture.melee.declared.is_empty() && offset == 2 {
                fixture.predict(tick, &mut command);
                fixture.host_tick();
            } else {
                fixture.step(tick, command);
            }
        }
        assert_eq!(declared_ticks(&fixture), [START + 2]);
        near(fixture.damage(), if withheld { 0.0 } else { 5.0 });
    }
}
