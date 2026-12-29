// A swing whose client's stream stalls under it. The host's machine runs on host
// ticks and the hit window on client ticks, so the host may finish the swing with
// its window still to come.

use super::*;

const START: u32 = 1000;

fn single(swing_ms: u32, window_ms: (u32, u32)) -> WeaponDescriptor {
    blade(json!({
        "trigger": "press", "recoveryMs": 400,
        "steps": [{
            "kind": "strike", "name": "sweep", "arc": 90, "swingMs": swing_ms,
            "window": { "startMs": window_ms.0, "endMs": window_ms.1 },
        }],
    }))
}

fn host_swings(fixture: &Fixture) -> bool {
    let registry = fixture.host.borrow();
    let weapon = registry.get_component::<WeaponComponent>(fixture.host_actors.weapon);
    weapon.is_ok_and(|weapon| weapon.state.activation_cursor().is_some())
}

/// Swing on `START` past a body the turning client meets on tick `contact` of the
/// swing, and stall its stream for `stall` ticks from just after the start.
/// `on_tick` runs before each tick, told whether the host's swing has begun.
fn swing(
    link: LinkConfig,
    blade: WeaponDescriptor,
    contact: u32,
    stall: u32,
    mut on_tick: impl FnMut(&mut Fixture, bool),
) -> (Fixture, bool) {
    let mut fixture = Fixture::new(link, blade);
    fixture.stand_target(at(70.0, 1.5), Vec3::splat(0.05));
    fixture.idle(START - 60, 60);
    let last = START + contact;
    let mut finished_early = false;
    for offset in 0..stall + 160 {
        if offset == 1 {
            fixture.stall_uplink();
        }
        if offset == 1 + stall {
            fixture.end_stall();
        }
        let begun = !fixture.authorized.is_empty();
        finished_early |= begun && !host_swings(&fixture) && resolved_on(&fixture, last).is_none();
        on_tick(&mut fixture, begun);
        // The arc's edge passes the body as the yaw passes 25 degrees or so.
        let yaw = if offset >= contact { 60.0 } else { 0.0 };
        let command = if offset == 0 { press() } else { neutral() };
        fixture.step(START + offset, turned(command, yaw));
    }
    let contacts: Vec<_> = fixture
        .melee
        .declared
        .iter()
        .map(|d| d.client_tick)
        .collect();
    assert_eq!(contacts, [last], "fixture: the client strikes it");
    (fixture, finished_early)
}

/// The swing's contact on tick `contact` lands through a stall of each length.
fn keeps_its_window(blade: &WeaponDescriptor, contact: u32, stalls: [u32; 2]) {
    for link in links() {
        for stall in stalls {
            let (fixture, finished_early) = swing(link, blade.clone(), contact, stall, |_, _| {});
            let label = format!("a stall of {stall}, {link:?}");
            assert!(finished_early, "fixture: {label}");
            near(fixture.damage(), 5.0);
            assert_eq!(fixture.verdicts.len(), 1, "{label}");
            assert!(fixture.verdicts[0].hit_accepted, "{label}");
        }
    }
}

// Regression: P15. The host took a swing it had finished for one that was cut, and
// refused every contact its client made on the ticks still to come.
#[test]
fn conditioned_melee_swing_the_host_finishes_in_a_stall_keeps_its_whole_window() {
    keeps_its_window(&single(400, (100, 200)), 10, [40, 60]);
}

// Regression: P15. Here the ticks a host holds through a short gap are enough.
#[test]
fn conditioned_melee_swing_as_long_as_its_window_keeps_it_through_a_short_freeze() {
    keeps_its_window(&single(150, (0, 150)), 8, [12, 16]);
}

// Regression: P15, in a stall: the host cuts the swing it still runs, or one it has
// finished, on a tick its client has already swung past.
#[test]
fn conditioned_melee_swing_cut_in_a_stall_lands_nothing_from_the_ticks_after() {
    type Cut = fn(&mut Fixture);
    let cuts: [(&str, Cut); 2] = [
        ("a death", |fixture| {
            let mut registry = fixture.host.borrow_mut();
            let pawn = fixture.host_actors.pawn;
            let mut dead = registry
                .get_component::<HealthComponent>(pawn)
                .unwrap()
                .clone();
            dead.current = 0.0;
            registry.set_component(pawn, dead).unwrap();
        }),
        ("a hot reload", |fixture| {
            let weapon = WeaponComponent::from_descriptor_with_canonical(
                &single(400, (100, 200)),
                Some("conditioned-weapon"),
            );
            let mut registry = fixture.host.borrow_mut();
            registry
                .set_component(fixture.host_actors.weapon, weapon)
                .unwrap();
        }),
    ];
    for link in links() {
        for (what, cut) in cuts {
            for finished in [false, true] {
                let mut done = false;
                let (fixture, _) =
                    swing(link, single(400, (100, 200)), 10, 60, |fixture, begun| {
                        if begun && !done && host_swings(fixture) != finished {
                            assert_eq!(resolved_on(fixture, START + 10), None);
                            cut(fixture);
                            done = true;
                        }
                    });
                assert!(done, "fixture: {what}");
                assert_eq!(fixture.damage(), 0.0, "{what}, finished {finished}");
            }
        }
    }
}
