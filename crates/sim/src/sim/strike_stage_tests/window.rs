// Which ticks a strike sweeps on, whom each tick may still hit, and in what
// order.

use super::*;
use postretro_entities::ContactHit;
use postretro_entities::components::wieldable_state::WieldableState;
use postretro_foundation::UNIT_SPEED_THOUSANDTHS;

/// Step `ticks` ticks and list those that swept, counted from the first. A
/// fresh body stands in reach on each, so only a sweep hurts it.
fn swept_ticks(arena: &mut Arena, ticks: u32, step: impl Fn(&mut Arena, u32)) -> Vec<u32> {
    (0..ticks)
        .filter(|&offset| {
            let body = arena.body(AHEAD);
            step(arena, offset);
            let hurt = arena.hurt(body);
            arena.registry.borrow_mut().despawn(body).unwrap();
            hurt
        })
        .collect()
}

fn windowed(start_ms: u32, end_ms: u32) -> WeaponDescriptor {
    blade(json!([{
        "kind": "strike", "name": "slash", "arc": 90, "swingMs": 400,
        "window": { "startMs": start_ms, "endMs": end_ms },
    }]))
}

// Pinned ordering P1: every tick the window touches, first and last included.
#[test]
fn a_strike_sweeps_on_every_tick_its_window_touches_at_each_rate() {
    for (rate, first, last) in [(30, 3, 6), (60, 7, 12), (240, 28, 48)] {
        let mut arena = Arena::new(&windowed(120, 200));
        // Activation ticks run at one rate; the swing's own are re-timed.
        let step = |arena: &mut Arena, offset: u32| {
            arena.step(offset == 0);
            if offset > 0 {
                return;
            }
            let mut registry = arena.registry.borrow_mut();
            let mut weapon = registry
                .get_component::<WeaponComponent>(arena.weapon)
                .unwrap()
                .clone();
            let WieldableState::Executing(cursor) = &mut weapon.state else {
                panic!("the swing is live: {:?}", weapon.state);
            };
            let strike = cursor.strike.as_mut().expect("a strike runs");
            strike.ticks = weapon
                .activation_programs
                .lane(None, ActivationLane::Primary)
                .unwrap()
                .strikes[0]
                .timing
                .ticks(UNIT_SPEED_THOUSANDTHS, rate, false);
            cursor.due_tick = START + strike.ticks.live_last;
            registry.set_component(arena.weapon, weapon).unwrap();
        };
        assert_eq!(
            swept_ticks(&mut arena, rate / 2, step),
            (first..=last).collect::<Vec<_>>(),
            "{rate} Hz"
        );
    }
}

/// The ticks one swing of `blade`, begun at `speed` thousandths, sweeps on.
fn swept_at_speed(blade: &WeaponDescriptor, speed: u16) -> Vec<u32> {
    swept_ticks(&mut Arena::new(blade), 30, |arena, offset| match offset {
        0 => arena.start_at_speed(speed),
        _ => {
            arena.step(false);
        }
    })
}

impl Arena {
    /// A start that declares its speed, as a wielder with an attack speed's does.
    fn start_at_speed(&mut self, thousandths: u16) {
        let input = ActivationInput {
            initiation: Some(ActivationToken {
                start_tick: self.tick,
                lane: ActivationLane::Primary,
            }),
            strike: DeclaredStrike {
                speed_thousandths: thousandths,
                index: 0,
            },
            ..Default::default()
        };
        self.step_with(
            input,
            false,
            LiveFriendlyFire::engine_defaults(),
            &mut |_| {},
        );
    }
}

// Pinned ordering P2: a window that falls between two ticks still sweeps.
#[test]
fn a_window_shorter_than_a_tick_sweeps_once_on_the_tick_it_starts_in() {
    let between = windowed(3, 5);
    assert_eq!(swept_at_speed(&between, 1_000), [0]);
    let later = windowed(20, 22);
    assert_eq!(swept_at_speed(&later, 1_000), [1]);
    assert_eq!(swept_at_speed(&between, 10_000), [0]);
    assert_eq!(swept_at_speed(&windowed(120, 121), 10_000), [0]);
    assert_eq!(swept_at_speed(&chop(), 1_000), [0], "no window at all");
}

/// Open for ten ticks from its start.
fn long_blade() -> WeaponDescriptor {
    windowed(0, 150)
}

const FAR: Vec3 = Vec3::new(0.0, 0.0, -9.0);

// Pinned ordering P3: who stands in reach while the window runs.
#[test]
fn a_body_is_hit_on_the_first_window_tick_it_stands_in_reach_and_once() {
    let mut arena = Arena::new(&windowed(40, 150));
    let [stays, enters, leaves] = [AHEAD, FAR, AHEAD].map(|place| arena.body(place));
    // The window opens on the third tick.
    arena.step(true);
    arena.step(false);
    arena.move_to(leaves, FAR);
    arena.step(false);
    assert_eq!(arena.health(stays), HEALTH - DAMAGE, "on the first tick");
    assert!(!arena.hurt(enters));
    arena.move_to(enters, AHEAD);
    arena.step(false);
    assert_eq!(arena.health(enters), HEALTH - DAMAGE, "on the second");
    for _ in 0..12 {
        arena.step(false);
    }
    assert_eq!(arena.health(stays), HEALTH - DAMAGE, "hit once");
    assert_eq!(arena.health(enters), HEALTH - DAMAGE, "hit once");
    assert!(!arena.hurt(leaves), "gone before the window opened");
}

// Pinned ordering P4: the near body's policies run before the far one's damage.
#[test]
fn one_tick_hits_nearest_first_and_settles_each_before_the_next() {
    let mut arena = Arena::new(&chop());
    // The far one is the older entity, so slot order would take it first.
    let far = arena.body(AHEAD);
    let near = arena.body(Vec3::new(0.0, 0.0, -0.8));
    let mut seen = Vec::new();
    arena.step_under(true, LiveFriendlyFire::engine_defaults(), &mut |registry| {
        seen.push((health(registry, near), health(registry, far)))
    });
    let taken = HEALTH - DAMAGE;
    assert_eq!(seen, [(taken, HEALTH), (taken, taken)]);
}

// Pinned ordering P5: once per strike, not once per combo.
#[test]
fn a_body_in_reach_all_swing_is_hit_once_and_the_next_strike_may_hit_it_again() {
    let strike = |name: &str| {
        json!({
            "kind": "strike", "name": name, "arc": 90, "swingMs": 200,
            "window": { "startMs": 0, "endMs": 80 },
            "chain": { "startMs": 100, "endMs": 400 },
        })
    };
    let mut arena = Arena::new(&blade(json!([strike("left"), strike("right")])));
    let target = arena.body(AHEAD);
    for tick in 0..6 {
        arena.step(tick == 0);
        assert_eq!(arena.health(target), HEALTH - DAMAGE, "tick {tick}");
    }
    arena.step(true);
    assert_eq!(arena.health(target), HEALTH - 2.0 * DAMAGE, "the second");
    for _ in 0..12 {
        arena.step(false);
    }
    assert_eq!(arena.health(target), HEALTH - 2.0 * DAMAGE);
}

#[test]
fn a_strike_hits_its_nearest_thirty_two_of_forty_and_no_more_all_window() {
    let mut arena = Arena::new(&long_blade());
    // Slots run farthest first.
    let mut bodies: Vec<_> = (0..40)
        .rev()
        .map(|rank| arena.body_of(Vec3::new(0.0, 0.0, -0.5 - rank as f32 * 0.03), 0.01))
        .collect();
    bodies.reverse();
    for tick in 0..12 {
        arena.step(tick == 0);
        let hurt: Vec<_> = bodies.iter().map(|&body| arena.hurt(body)).collect();
        assert_eq!(hurt[..32], [true; 32], "tick {tick}");
        assert_eq!(hurt[32..], [false; 8], "tick {tick}");
    }
}

#[test]
fn a_swing_sounds_once_and_each_victim_on_the_tick_it_is_hit() {
    let mut arena = Arena::new(&long_blade());
    let first = arena.body(AHEAD);
    let second = arena.body(FAR);
    let heard = |events: Vec<WeaponEmission>| -> Vec<(&'static str, Vec<EntityId>)> {
        events
            .into_iter()
            .map(|event| {
                let struck = match event.emitter {
                    Emitter::Contacts(contacts) => contacts
                        .iter()
                        .filter_map(|contact| match contact.hit {
                            ContactHit::Entity(target) => Some(target),
                            _ => None,
                        })
                        .collect(),
                    _ => Vec::new(),
                };
                (event.address, struck)
            })
            .collect()
    };
    assert_eq!(
        heard(arena.step(true)),
        [("activate", vec![]), ("impact", vec![first])]
    );
    assert_eq!(heard(arena.step(false)), []);
    arena.move_to(second, AHEAD);
    assert_eq!(heard(arena.step(false)), [("impact", vec![second])]);
    assert_eq!(heard(arena.step(false)), []);
}
