// Which pose a declared strike is judged by, ahead of its tick and behind it.

use super::*;

const START: u32 = 1000;

/// A 90 degree arc open for 150 ms: ticks 0 to 9.
fn sweeping_blade() -> WeaponDescriptor {
    blade(json!({
        "trigger": "press", "recoveryMs": 400,
        "steps": [{
            "kind": "strike", "name": "sweep", "arc": 90,
            "swingMs": 300, "window": { "startMs": 0, "endMs": 150 },
        }],
    }))
}

/// The tick `client_tick` resolved on, once it has.
fn resolved_on(fixture: &Fixture, client_tick: u32) -> Option<u32> {
    fixture
        .playout
        .iter()
        .find(|&&(_, tick, _)| tick == client_tick)
        .map(|&(host_tick, _, _)| host_tick)
}

// Regression: P11. The turning client's leading edge meets the victim on one
// tick; the declaration waits for the host to resolve that tick, and lands on
// it, though the client has turned past the victim by then.
#[test]
fn conditioned_melee_declaration_ahead_of_its_tick_lands_when_the_tick_resolves() {
    for link in links() {
        let mut fixture = Fixture::new(link, sweeping_blade());
        // 70 degrees to the left: the edge reaches it once the yaw passes 20.
        let bearing = 70.0_f32.to_radians();
        fixture.stand_target(
            Vec3::new(-bearing.sin() * 1.5, 0.0, -bearing.cos() * 1.5),
            Vec3::splat(0.1),
        );
        fixture.idle(START - 40, 40);
        let yaw = |offset: u32| (20.0 * offset as f32).min(160.0);
        let mut ahead = false;
        let mut landed = None;
        for offset in 0..90 {
            let tick = START + offset;
            let command = if offset == 0 { press() } else { neutral() };
            fixture.step(tick, turned(command, yaw(offset)));
            if let Some(declaration) = fixture.melee.declared.first() {
                ahead |= fixture
                    .queues
                    .has_pending_tick_for_test(CLIENT, declaration.client_tick);
            }
            if fixture.damage() > 0.0 {
                landed.get_or_insert((fixture.tick.wrapping_sub(1), offset));
            }
        }
        assert_eq!(
            fixture.melee.declared.len(),
            1,
            "one victim, one declaration"
        );
        let contact = fixture.melee.declared[0].client_tick;
        assert!(contact > START, "the edge meets the victim mid-window");
        assert!(ahead, "the declaration must wait for its tick");
        let (host_tick, offset) = landed.expect("the strike lands");
        assert_eq!(resolved_on(&fixture, contact), Some(host_tick));
        assert!(
            yaw(offset) > 70.0 + 45.0,
            "the client has turned past the victim: {}",
            yaw(offset)
        );
        near(fixture.damage(), 5.0);
        assert_eq!(fixture.verdicts.len(), 1);
        assert!(fixture.verdicts[0].accept && fixture.verdicts[0].hit_accepted);
    }
}

// Regression: P12. The host trims past the declared tick while nine turning
// commands wait, so the pawn faces 54 degrees on when the declaration arrives.
#[test]
fn conditioned_melee_declaration_behind_its_tick_is_judged_by_that_ticks_yaw() {
    for link in links() {
        let mut fixture = Fixture::new(link, sweeping_blade());
        // On the arc's left edge at the declared tick, before a turn to the right.
        let bearing = 40.0_f32.to_radians();
        fixture.stand_target(
            Vec3::new(-bearing.sin() * 1.5, 0.0, -bearing.cos() * 1.5),
            Vec3::splat(0.1),
        );
        fixture.melee.hold = true;
        fixture.idle(START - 60, 50);
        // The stream stops short of the start, so its tick is not filled in,
        // and returns with the start and the nine turning commands after it.
        fixture.cut_up = true;
        fixture.idle(START - 10, 10);
        let yaw = |offset: u32| -6.0 * offset.min(9) as f32;
        let mut sent = false;
        for offset in 0..120 {
            fixture.cut_up = offset < 9;
            let command = if offset == 0 { press() } else { neutral() };
            fixture.step(START + offset, turned(command, yaw(offset)));
            let cursor = fixture.queues.resolved_cursor_for_test(CLIENT);
            if !sent && cursor.is_some_and(|cursor| cursor.wrapping_sub(START + 9) as i32 >= 0) {
                near(fixture.damage(), 0.0);
                fixture.send_swing_declarations();
                sent = true;
            }
        }
        assert_eq!(fixture.melee.declared.len(), 1);
        assert_eq!(fixture.melee.declared[0].client_tick, START);
        assert_eq!(
            resolved_on(&fixture, START),
            None,
            "the trim must pass the declared tick unresolved"
        );
        let (_, facing) = *fixture.host_facing.last().unwrap();
        near(facing.to_degrees(), -54.0);
        near(fixture.damage(), 5.0);
    }
}
