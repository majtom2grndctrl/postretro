// A swing across a teleporter that turns the pawn.

use super::*;

const START: u32 = 1000;
const ARRIVAL: u32 = START + 4;

// Regression: P44. The arrival tick's command was built before the turn and the
// next tick's after it; the host judges both in the turned frame.
#[test]
fn conditioned_melee_swing_across_a_turning_teleporter_lands_on_both_ticks() {
    let turn = 90.0_f32.to_radians();
    let blade = blade(json!({
        "trigger": "press", "recoveryMs": 400,
        "steps": [{
            "kind": "strike", "name": "sweep", "arc": 40,
            "swingMs": 400, "window": { "startMs": 0, "endMs": 250 },
            "knockback": { "speed": 4, "direction": { "forward": 1 } },
        }],
    }));
    for link in links() {
        for late in [false, true] {
            let mut fixture = Fixture::new(link, blade.clone());
            // Ahead once turned: one on the arrival tick, one as the client
            // turns on by 25 degrees on the next.
            fixture.stand_target(at(90.0, 1.5), Vec3::splat(0.1));
            let next = at(125.0, 1.5);
            let next = fixture.add_body(next, next);
            fixture.melee.teleport = Some((ARRIVAL, turn));
            fixture.melee.hold = late;
            fixture.idle(START - 60, 60);
            let mut arrived = false;
            for offset in 0..150 {
                let tick = START + offset;
                if !arrived && fixture.about_to_resolve(ARRIVAL) {
                    let pawn = fixture.host_actors.pawn;
                    let mut registry = fixture.host.borrow_mut();
                    let mut movement = registry
                        .get_component::<PlayerMovementComponent>(pawn)
                        .unwrap()
                        .clone();
                    movement.teleport.accumulated_yaw = turn;
                    registry.set_component(pawn, movement).unwrap();
                    arrived = true;
                }
                if offset == 60 {
                    fixture.send_swing_declarations();
                }
                let yaw = match tick {
                    ..=ARRIVAL => 0.0,
                    _ => 90.0 + 25.0,
                };
                let command = if offset == 0 { press() } else { neutral() };
                fixture.step(tick, turned(command, yaw));
            }
            assert!(arrived);
            let ticks: Vec<_> = fixture
                .melee
                .declared
                .iter()
                .map(|made| made.client_tick)
                .collect();
            assert_eq!(ticks, [ARRIVAL, ARRIVAL + 1], "late {late}");
            near(fixture.damage(), 5.0);
            near(fixture.hurt(next), 5.0);
        }
    }
}
