// A gunner's strike attack: held at a pane as its gun is, and swung beside a
// burst in flight.
// See: context/lib/entity_model.md §7c

use super::*;
use postretro_foundation::{ActivationCharge, StrikeDescriptor};
use serde_json::json;

const BASH: &str = "bash";
const BASH_DAMAGE: f32 = 7.0;
/// Clear of the pane at [`NEAR`], on the gunner's side.
const NEAR_SIDE: Vec3 = Vec3::new(0.7, 1.0, -0.3);
const FAR_AWAY: Vec3 = Vec3::new(9.0, 1.0, -0.3);

/// A strike reaching past [`IN_REACH`], open for `window_ms` from its start.
fn bash(window_ms: u32) -> AttackParams {
    let strike: StrikeDescriptor = serde_json::from_value(json!({
        "name": BASH, "arc": 90, "reach": 2, "damage": BASH_DAMAGE,
        "window": { "startMs": 0, "endMs": window_ms },
    }))
    .unwrap();
    AttackParams {
        strike: Some(Box::new(strike)),
        weapon: None,
        cooldown_ms: Some(0.0),
        ..rifle_attack()
    }
}

/// A player beside the scene's own, wearing the same body.
fn bystander(scene: &mut Scene, at: Vec3) -> EntityId {
    let body = scene
        .reg
        .get_component::<HealthComponent>(scene.pawn)
        .unwrap()
        .hitbox
        .expect("the scene's player wears a hitbox");
    let player = spawn_player(&mut scene.reg, at);
    set_enemy_hitbox(&mut scene.reg, player, body);
    player
}

fn strikes_in(result: &AiTickResult) -> usize {
    result
        .events
        .iter()
        .filter(|event| event.address.as_deref() == Some(ENEMY_ATTACK_EVENT))
        .count()
}

#[test]
fn a_swing_is_held_at_glass_and_lands_past_a_fence() {
    let graph = clip_graph(
        "bash",
        vec![("bash", act("aim", Some(untimed(BASH))))],
        vec![],
        vec![(BASH, bash(0))],
    );
    for (surface, lands, holds) in [
        (glass(), false, 1),
        (TextureSurface::Opaque, false, 0),
        (fence(), true, 0),
    ] {
        let world = pane(NEAR, surface);
        let mut scene = scene_at(single_rifle(), IN_REACH);
        let enemy = spawn_gunner(&mut scene, 0, &graph, "bash");
        let strikes: usize = (0..20)
            .map(|_| strikes_in(&tick_in(&mut scene, &world)))
            .sum();
        let expected = if lands { 100.0 - BASH_DAMAGE } else { 100.0 };
        assert_eq!(
            (
                player_hp(&scene.reg, scene.pawn),
                strikes,
                held(&scene, enemy, 0)
            ),
            (expected, usize::from(lands), holds),
            "{surface:?}"
        );
    }
}

#[test]
fn a_swing_ends_its_hold_whether_or_not_it_hits() {
    let mut graph = swapping_graph(
        act("aim", Some(untimed(BASH))),
        act("aim", Some(untimed(BASH))),
        200.0,
    );
    for lands in [true, false] {
        // A strike that opens after the player is gone hits nobody.
        let mut attack = bash(100);
        if !lands {
            let strike = attack.strike.as_mut().unwrap();
            strike.window.as_mut().unwrap().start_ms = 100;
        }
        graph.attacks.insert(BASH.to_string(), attack);
        let (open, glazed) = (CollisionWorld::new(), pane(NEAR, glass()));
        let mut scene = scene_at(single_rifle(), IN_REACH);
        let pawn = scene.pawn;
        let enemy = spawn_gunner(&mut scene, 0, &graph, "engage");
        let (mut strikes, mut counts) = (0, Vec::new());
        for tick in 0..40 {
            // Clear for one tick, in the second leaf.
            let world = if tick == 18 { &open } else { &glazed };
            strikes += strikes_in(&tick_in(&mut scene, world));
            counts.push(held(&scene, enemy, 0));
        }
        assert_eq!(strikes, 1, "lands {lands}");
        assert_eq!(player_hp(&scene.reg, pawn) < 100.0, lands);
        assert_eq!(counts[17], 1, "one hold before it: {counts:?}");
        assert_eq!(*counts.last().unwrap(), 2, "and one after: {counts:?}");
    }
}

#[test]
fn a_pane_at_a_clip_moment_starts_no_swing_and_counts_a_hold_a_moment() {
    let strike_at_kick = act("strike", Some(timed(BASH, "kick")));
    let mut graph = swapping_graph(strike_at_kick, resting(), 100.0);
    graph.attacks.insert(BASH.to_string(), bash(0));
    // Whoever stands nearer than the pane is never its target.
    graph.candidate_filter = Some(at_least(CANDIDATE_DISTANCE_INPUT, NEAR));
    let idle = clip_graph("rest", vec![("rest", resting())], vec![], vec![]);
    // Swings and holds so far after each tick, and what the target and the body
    // on the gunner's side of the pane lost.
    let trace = |world: &CollisionWorld| {
        let mut scene = scene_at(single_rifle(), IN_REACH);
        let enemy = spawn_gunner(&mut scene, 0, &graph, "engage");
        let near = spawn_gunner(&mut scene, 1, &idle, "rest");
        set_crossfire_faction(&mut scene.reg, near, 7.0);
        set_enemy_position(&mut scene.reg, near, NEAR_SIDE);
        let bodies = [scene.pawn, near];
        let before = bodies.map(|body| player_hp(&scene.reg, body));
        let (mut swings, mut swung, mut holds) = (0, Vec::new(), Vec::new());
        for _ in 0..30 {
            swings += strikes_in(&tick_in(&mut scene, world)) as u32;
            swung.push(swings);
            holds.push(held(&scene, enemy, 0));
        }
        let after = bodies.map(|body| player_hp(&scene.reg, body));
        (swung, holds, [before[0] - after[0], before[1] - after[1]])
    };
    let (moments, holds, lost) = trace(&CollisionWorld::new());
    let count = *moments.last().unwrap();
    assert!(count >= 2, "fixture: the moment comes round: {moments:?}");
    assert!(holds.iter().all(|&count| count == 0));
    assert_eq!(
        lost,
        [count as f32 * BASH_DAMAGE; 2],
        "fixture: both in reach"
    );

    let (swung, holds, lost) = trace(&pane(NEAR, glass()));
    assert!(swung.iter().all(|&count| count == 0), "{swung:?}");
    assert_eq!(holds, moments, "one hold a moment, on its tick");
    assert_eq!(lost, [0.0; 2], "nobody is struck");
}

// A charge under way is a swing begun, so glass across its line is no hold.
#[test]
fn a_pane_raised_mid_charge_holds_nothing() {
    const MAUL: &str = "enemy.maul";
    let mut maul = projectile_weapon_descriptor(MAUL, 2.0, BASH_DAMAGE, 0.0);
    let mut weapon = bash(0).built_in_weapon().unwrap();
    weapon.primary.charge = Some(ActivationCharge {
        min_ms: 0.0,
        full_ms: 200.0,
        interrupted_by: None,
        view: None,
        body: None,
    });
    maul.weapon = Some(weapon);
    let graph = clip_graph(
        "maul",
        vec![("maul", act("aim", Some(untimed(BASH))))],
        vec![],
        vec![(BASH, crate::weapon_attack(MAUL))],
    );
    let (open, glazed) = (CollisionWorld::new(), pane(NEAR, glass()));
    // Raised before the press, or behind it.
    for (raised_on, swung, holds) in [(0, vec![], 1), (4, vec![12], 0)] {
        let mut scene = scene_at(maul.clone(), IN_REACH);
        let enemy = spawn_gunner(&mut scene, 0, &graph, "maul");
        let started: Vec<usize> = (0..30)
            .filter(|&tick| {
                let world = if tick < raised_on { &open } else { &glazed };
                strikes_in(&tick_in(&mut scene, world)) > 0
            })
            .collect();
        assert_eq!(started, swung, "raised on {raised_on}");
        assert_eq!(held(&scene, enemy, 0), holds, "raised on {raised_on}");
        assert_eq!(player_hp(&scene.reg, scene.pawn), 100.0, "glass stops it");
    }
}

#[test]
fn a_strike_and_a_burst_each_run_out_whichever_starts_first() {
    let ticks = burst_ticks();
    let (shooting, striking) = (firing("shoot"), act("aim", Some(untimed(BASH))));
    for strike_first in [false, true] {
        let (first, second) = if strike_first {
            (striking.clone(), shooting.clone())
        } else {
            (shooting.clone(), striking.clone())
        };
        // It takes no turn, which the burst's own would keep from it.
        let bash = AttackParams {
            draws: Some(Vec::new()),
            ..bash(400)
        };
        let graph = clip_graph(
            "first",
            vec![("first", first), ("second", second)],
            // Mid-burst and mid-window either way.
            vec![("first", vec![edge("second", after_ms(60.0))])],
            vec![(VOLLEY, rifle_attack()), (BASH, bash)],
        );
        let mut scene = scene_at(burst_rifle(), IN_REACH);
        let late = bystander(&mut scene, FAR_AWAY);
        let enemy = spawn_gunner(&mut scene, 0, &graph, "first");
        let open = CollisionWorld::new();
        let (mut shots, mut strikes) = (Vec::new(), Vec::new());
        for tick in 0..60 {
            // Inside the window and past the burst's first shot.
            if tick == 20 {
                set_enemy_position(&mut scene.reg, late, Vec3::new(1.3, 1.0, -1.0));
            }
            let result = tick_in(&mut scene, &open);
            shots.extend(record(&scene, enemy, tick, &result));
            if strikes_in(&result) > result.projectile_spawns.len() {
                strikes.push(tick);
            }
        }
        let label = format!("strike first {strike_first}");
        let from = ticks_of(&shots)[0];
        let expected: Vec<usize> = ticks.iter().map(|tick| tick - ticks[0] + from).collect();
        assert_eq!(ticks_of(&shots), expected, "{label}: the whole burst");
        assert_eq!(strikes.len(), 1, "{label}: {strikes:?}");
        assert_eq!(
            player_hp(&scene.reg, late),
            100.0 - BASH_DAMAGE,
            "{label}: its window stays open"
        );
    }
}

// P42: the first of two overlapping attacks to end frees nothing. A nearer
// player, there from the second's start on, is taken on the first decide after
// the last of them.
#[test]
fn the_target_is_kept_until_the_last_of_two_overlapping_attacks_ends() {
    // The strike's window closes mid-burst, or outlasts the burst.
    for (label, window_ms, last_live) in [
        ("the claw ends first", 50, *burst_ticks().last().unwrap()),
        ("the burst ends first", 600, 40),
    ] {
        let bash = AttackParams {
            draws: Some(Vec::new()),
            ..bash(window_ms)
        };
        let graph = clip_graph(
            "shoot",
            vec![
                ("shoot", firing("shoot")),
                ("claw", act("aim", Some(untimed(BASH)))),
                // Engaged, so that it holds a target between attacks.
                ("rest", authored_state("aim", MotionVerb::ChaseTarget, None)),
            ],
            vec![
                ("shoot", vec![edge("claw", after_ms(60.0))]),
                ("claw", vec![edge("rest", after_ms(0.0))]),
            ],
            vec![(VOLLEY, rifle_attack()), (BASH, bash)],
        );
        let mut scene = scene_at(burst_rifle(), IN_REACH);
        let nearer = bystander(&mut scene, FAR_AWAY);
        let enemy = spawn_gunner(&mut scene, 0, &graph, "shoot");
        let open = CollisionWorld::new();
        let (mut fired, mut kept) = (Vec::new(), Vec::new());
        for tick in 0..60 {
            let result = tick_in(&mut scene, &open);
            if strikes_in(&result) > 0 {
                fired.push(tick);
            }
            if tick == 0 {
                set_enemy_position(&mut scene.reg, nearer, Vec3::new(-0.3, 1.0, -0.3));
            }
            let target = enemy_acquired_target(&scene.reg, enemy);
            assert!(target.is_some(), "{label}: tick {tick}");
            if target == Some(scene.pawn) {
                kept.push(tick);
            }
        }
        assert_eq!(fired.len(), 4, "{label}: three shots and a claw: {fired:?}");
        let swung = fired.iter().find(|tick| !burst_ticks().contains(tick));
        let last = if window_ms == 600 {
            swung.unwrap() + 36
        } else {
            last_live
        };
        assert_eq!(kept, (0..=last).collect::<Vec<_>>(), "{label}: {fired:?}");
    }
}
