// Attacks that swing a strike, through the AI tick on clip rigs at 60 Hz: whom
// a swing hits, what starts it, what closes its window, and whose turn it holds.
// See: context/lib/entity_model.md §7c

use super::*;
use crate::ai_host::{AiRun, AiSchedule};
use postretro_entities::AiCue;
use postretro_entities::components::mesh::ZeroPhaseStates;
use postretro_entities::components::weapon_speed::WeaponSpeedComponent;
use postretro_foundation::StrikeDescriptor;
use serde_json::{Value, json};

#[path = "strike_attack_warning_tests.rs"]
mod warnings;

#[path = "strike_attack_height_tests.rs"]
mod height;

#[path = "kept_target_tests.rs"]
mod kept_target;

#[path = "strike_lifecycle_tests.rs"]
mod lifecycle;

#[path = "strike_speed_tests.rs"]
mod speed;

const DAMAGE: f32 = 8.0;
/// Past every test strike's reach, on the enemy's own bearing.
const AWAY: Vec3 = Vec3::new(5.0, 0.0, 0.0);

/// A 2 m, 8 damage strike over a quarter turn, `fields` over it.
fn claw(fields: Value) -> Box<StrikeDescriptor> {
    let mut strike = json!({ "name": "claw", "arc": 90, "reach": 2, "damage": DAMAGE });
    for (key, value) in fields.as_object().unwrap() {
        strike[key] = value.clone();
    }
    Box::new(serde_json::from_value(strike).unwrap())
}

fn swinging(cooldown_ms: f32, strike: Box<StrikeDescriptor>) -> AttackParams {
    AttackParams {
        strike: Some(strike),
        damage: None,
        max_range: None,
        ..contact_attack(cooldown_ms)
    }
}

/// A body from its feet, 0.9 m under its position, to its eye 0.9 m over it.
fn stand(scene: &mut Scene, body: EntityId) {
    set_enemy_hitbox(
        &mut scene.reg,
        body,
        Hitbox {
            half_extents: Vec3::new(0.2, 0.9, 0.2),
            offset: Vec3::ZERO,
        },
    );
}

fn health(scene: &Scene, body: EntityId) -> f32 {
    scene
        .reg
        .get_component::<HealthComponent>(body)
        .unwrap()
        .current
}

fn heal(scene: &mut Scene, body: EntityId) {
    let mut full = scene
        .reg
        .get_component::<HealthComponent>(body)
        .unwrap()
        .clone();
    full.current = full.max;
    scene.reg.set_component(body, full).unwrap();
}

fn place(scene: &mut Scene, body: EntityId, at: Vec3) {
    set_enemy_position(&mut scene.reg, body, at);
}

/// Another player, standing at `at`.
fn second_player(scene: &mut Scene, at: Vec3) -> EntityId {
    let player = spawn_player(&mut scene.reg, at);
    stand(scene, player);
    player
}

/// One enemy seated in `jab` as an entry, swinging `strike` as `action`, over
/// `clip`, its player 1.5 m ahead.
fn swing_scene(
    clip: ClipSpec,
    action: ActionVerb,
    attack: AttackParams,
    rows: Vec<GuardedRow>,
) -> (Scene, EntityId) {
    let mut scene = Scene::new(vec![clip]);
    let mut graph = jab_graph(action, rows);
    graph.attacks.insert(JAB.to_string(), attack);
    let enemy = scene.spawn(0, &graph, "jab");
    let pawn = scene.pawn;
    stand(&mut scene, enemy);
    stand(&mut scene, pawn);
    (scene, enemy)
}

/// [`swing_scene`] over a one-second clip whose `hit` is at 0.5 s: its moment
/// is on tick 30.
fn jab_at_half(attack: AttackParams) -> (Scene, EntityId) {
    swing_scene(
        one_shot("attack_jab", 1.0, &[("hit", 0.5)]),
        hit_jab(),
        attack,
        vec![],
    )
}

fn spanning(state: &'static str, spans: &[(&'static str, f32, f32)]) -> ClipSpec {
    ClipSpec {
        spans: spans.to_vec(),
        ..one_shot(state, 1.0, &[])
    }
}

fn cooldown(scene: &Scene, enemy: EntityId, attack: &str) -> f32 {
    scene
        .brain(enemy)
        .attack_cooldown_remaining_ms
        .get(attack)
        .copied()
        .unwrap_or(0.0)
}

/// The ticks of `ticks` on which `result` raised the attack event.
fn swings(
    scene: &mut Scene,
    ticks: usize,
    mut before: impl FnMut(&mut Scene, usize),
) -> Vec<usize> {
    (0..ticks)
        .filter(|&tick| {
            before(scene, tick);
            attacked(&scene.tick())
        })
        .collect()
}

fn attacked(result: &AiTickResult) -> bool {
    result
        .events
        .iter()
        .any(|event| event.address.as_deref() == Some(ENEMY_ATTACK_EVENT))
}

/// One tick under `run` for every brain.
fn tick_as(scene: &mut Scene, run: AiRun) {
    tick_on(scene, &CollisionWorld::new(), run, 0);
}

/// [`tick_as`] in `world`, on the descriptors of `generation`.
fn tick_on(scene: &mut Scene, world: &CollisionWorld, run: AiRun, generation: u64) {
    let schedule = |_| run;
    run_ai_tick_with_navigation_and_impact(
        &mut scene.reg,
        &mut scene.runtime,
        DT,
        AiTickInputs {
            mover_nav: crate::nav::MoverNav::none(),
            nav_graph: None,
            collision_world: Some(world),
            descriptors: &scene.descriptors,
            descriptor_generation: generation,
            factions: &FactionRegistry::default(),
            faction_sentiment: &RefCell::new(FactionSentimentState::default()),
            clips: Some(&scene.clips),
            schedule: AiSchedule::scheduled(&schedule),
            cpu: None,
        },
        |_| {},
    );
}

// ---------------------------------------------------------------------------
// Whom it hits
// ---------------------------------------------------------------------------

#[test]
fn a_swing_hits_everyone_its_arc_holds_once_and_none_of_its_own() {
    let (mut scene, enemy) = jab_at_half(swinging(1000.0, claw(json!({}))));
    let beside = second_player(&mut scene, Vec3::new(1.5, 0.0, -0.9));
    let behind = second_player(&mut scene, Vec3::new(-1.7, 0.0, -0.3));
    let idle = clip_graph("rest", vec![("rest", act("idle", None))], vec![], vec![]);
    let friend = scene.spawn(1, &idle, "rest");
    stand(&mut scene, friend);
    place(&mut scene, friend, Vec3::new(1.2, 0.0, 0.5));

    assert_eq!(scene.hits(45), vec![30], "one blow, on the moment's tick");
    let pawn = scene.pawn;
    assert_eq!(health(&scene, pawn), 100.0 - DAMAGE, "its target");
    assert_eq!(
        health(&scene, beside),
        100.0 - DAMAGE,
        "whoever stands by it"
    );
    assert_eq!(health(&scene, behind), 100.0, "outside the arc");
    assert_eq!(health(&scene, friend), 50.0, "its own side");
    assert!(cooldown(&scene, enemy, JAB) > 0.0);
}

#[test]
fn at_its_moment_a_swing_hits_whoever_stands_there_wherever_its_target_went() {
    // Out of reach, behind the enemy, or both with nobody in its place.
    for (gone, stand_in) in [
        (AWAY, true),
        (Vec3::new(-1.5, 0.0, -0.3), true),
        (AWAY, false),
    ] {
        let (mut scene, enemy) = jab_at_half(swinging(1000.0, claw(json!({}))));
        let pawn = scene.pawn;
        let other = second_player(&mut scene, Vec3::new(9.0, 0.0, 0.0));
        let swings = swings(&mut scene, 31, |scene, tick| {
            if tick == 30 {
                place(scene, pawn, gone);
                if stand_in {
                    place(scene, other, player_spot());
                }
            }
        });
        let label = format!("target at {gone}, a stand-in {stand_in}");
        assert_eq!(swings, vec![30], "{label}: it swings");
        assert_eq!(health(&scene, pawn), 100.0, "{label}");
        let expected = if stand_in { 100.0 - DAMAGE } else { 100.0 };
        assert_eq!(health(&scene, other), expected, "{label}");
        assert!(
            cooldown(&scene, enemy, JAB) > 900.0,
            "{label}: its cooldown"
        );
    }
}

// ---------------------------------------------------------------------------
// Its moment and its window
// ---------------------------------------------------------------------------

#[test]
fn a_swing_starts_on_entry_at_a_point_or_through_a_span() {
    let window = json!({ "window": { "startMs": 100, "endMs": 200 } });
    // The clip, the event the attack reads, the strike, its start and the ticks
    // on which a body stepping into it is hit.
    let half = || one_shot("attack_jab", 1.0, &[("hit", 0.5), ("bite", 0.25)]);
    let span = || spanning("attack_jab", &[("hit", 0.5, 0.6)]);
    for (label, clip, action, strike, start, open) in [
        ("no moment", half(), untimed(JAB), json!({}), 0, 0..=0),
        ("a point", half(), hit_jab(), json!({}), 30, 30..=30),
        (
            "another event",
            half(),
            timed(JAB, "bite"),
            json!({}),
            15,
            15..=15,
        ),
        (
            "a point, a window",
            half(),
            hit_jab(),
            window.clone(),
            30,
            36..=42,
        ),
        ("a span", span(), hit_jab(), json!({}), 30, 30..=36),
        (
            "a span over a window",
            span(),
            hit_jab(),
            window.clone(),
            30,
            30..=36,
        ),
        (
            "`at: false`, a span",
            span(),
            untimed(JAB),
            window.clone(),
            0,
            6..=12,
        ),
    ] {
        for enters in 0..50 {
            let (mut scene, _) = swing_scene(
                playing("clip", ClipSpec { ..clone(&clip) }),
                action.clone(),
                swinging(9000.0, claw(strike.clone())),
                vec![],
            );
            let other = second_player(&mut scene, Vec3::new(9.0, 0.0, 0.0));
            let started = swings(&mut scene, 50, |scene, tick| {
                // In its reach for one tick.
                if tick == enters {
                    place(scene, other, Vec3::new(1.4, 0.0, -0.9));
                } else {
                    place(scene, other, Vec3::new(9.0, 0.0, 0.0));
                }
            });
            assert_eq!(started, vec![start], "{label}");
            let hit = health(&scene, other) < 100.0;
            assert_eq!(hit, open.contains(&enters), "{label}: there on {enters}");
        }
    }
}

fn clone(spec: &ClipSpec) -> ClipSpec {
    ClipSpec {
        state: spec.state,
        clip: spec.clip,
        duration: spec.duration,
        looping: spec.looping,
        events: spec.events.clone(),
        spans: spec.spans.clone(),
        resolved: spec.resolved,
    }
}

#[test]
fn a_window_hits_each_body_once_however_late_it_enters() {
    let strike = claw(json!({ "window": { "startMs": 0, "endMs": 200 } }));
    let (mut scene, _) = jab_at_half(swinging(1000.0, strike));
    let other = second_player(&mut scene, AWAY);
    let hits = scene.hits_with(60, |scene, tick| {
        if tick == 33 {
            place(scene, other, Vec3::new(1.4, 0.0, -0.9));
        }
    });
    assert_eq!(hits, vec![30], "the first body, once");
    assert_eq!(health(&scene, other), 100.0 - DAMAGE, "the second, once");
}

#[test]
fn a_flinch_closes_the_window_and_leaves_the_cooldown_running() {
    let strike = claw(json!({ "window": { "startMs": 0, "endMs": 200 } }));
    let (mut scene, enemy) = jab_at_half(swinging(1000.0, strike));
    let pawn = scene.pawn;
    let hits = scene.hits_with(60, |scene, tick| match tick {
        30 => place(scene, pawn, AWAY),
        // The window is open to tick 42.
        34 => scene.switch(enemy, "hit_reaction"),
        35 => place(scene, pawn, player_spot()),
        _ => {}
    });
    assert!(hits.is_empty(), "nobody walked into it: {hits:?}");
    // 30 ticks since the start on tick 30.
    assert!((cooldown(&scene, enemy, JAB) - 1000.0 + 29.0 * 1000.0 * DT).abs() < 40.0);
}

#[test]
fn an_enemy_killed_with_its_window_open_strikes_no_one_more() {
    for dies in [false, true] {
        let strike = claw(json!({ "window": { "startMs": 0, "endMs": 200 } }));
        let (mut scene, enemy) = jab_at_half(swinging(1000.0, strike));
        let pawn = scene.pawn;
        let hits = scene.hits_with(45, |scene, tick| match tick {
            30 => place(scene, pawn, AWAY),
            33 if dies => {
                let mut health = scene
                    .reg
                    .get_component::<HealthComponent>(enemy)
                    .unwrap()
                    .clone();
                health.current = 0.0;
                scene.reg.set_component(enemy, health).unwrap();
            }
            35 => place(scene, pawn, player_spot()),
            _ => {}
        });
        assert_eq!(hits.is_empty(), dies, "dies {dies}: {hits:?}");
    }
}

/// A release of three passes over `clip` from clip time 0, its player 1.5 m
/// ahead.
fn three_passes(clip: ClipSpec, attack: AttackParams) -> (Scene, EntityId) {
    let mut scene = Scene::new(vec![clip]);
    let leave = GuardedRow {
        after_moment: true,
        ..edge("stalk", after_ms(0.0))
    };
    let mut graph = jab_graph(hit_jab(), vec![leave]);
    graph.attacks.insert(JAB.to_string(), attack);
    graph.envelope.activities.get_mut("jab").unwrap().passes = Some(3);
    let animation = scene.mesh.animation.take().unwrap();
    scene.mesh.animation = Some(animation.with_zero_phase_states(ZeroPhaseStates::of(
        postretro_foundation::repeating_release_states(&graph),
    )));
    let enemy = scene.spawn(0, &graph, "jab");
    let pawn = scene.pawn;
    stand(&mut scene, enemy);
    stand(&mut scene, pawn);
    (scene, enemy)
}

// ---------------------------------------------------------------------------
// Cooldowns and turns
// ---------------------------------------------------------------------------

#[test]
fn each_attack_keeps_its_own_cooldown() {
    // Each holds its turn while its activity runs, not through its cooldown.
    let striking = |attack: &str| {
        let mut activity = act("walk", Some(untimed(attack)));
        activity.attack_turn = Some(attack.to_string());
        activity
    };
    let graph = clip_graph(
        "charge",
        vec![("charge", striking("charge")), ("jab", striking(JAB))],
        vec![
            ("charge", vec![edge("jab", after_ms(500.0))]),
            ("jab", vec![edge("charge", after_ms(500.0))]),
        ],
        vec![
            ("charge", swinging(5000.0, claw(json!({ "damage": 16 })))),
            (JAB, swinging(800.0, claw(json!({})))),
        ],
    );
    let mut scene = Scene::new(vec![]);
    let enemy = scene.spawn(0, &graph, "charge");
    let pawn = scene.pawn;
    stand(&mut scene, enemy);
    stand(&mut scene, pawn);
    let mut taken = Vec::new();
    for tick in 0..340 {
        let before = health(&scene, pawn);
        scene.tick();
        let lost = before - health(&scene, pawn);
        if lost > 0.0 {
            taken.push((tick, lost));
        }
        heal(&mut scene, pawn);
    }
    let ticks_of = |damage: f32| -> Vec<usize> {
        taken
            .iter()
            .filter(|(_, lost)| *lost == damage)
            .map(|(tick, _)| *tick)
            .collect()
    };
    let jabs = ticks_of(DAMAGE);
    assert!(
        jabs[0] < 35,
        "the first jab waits out no charge cooldown: {jabs:?}"
    );
    assert!(jabs.len() >= 4, "jabs run on their own 800 ms: {jabs:?}");
    let charges = ticks_of(16.0);
    assert_eq!(charges.len(), 2, "{charges:?}");
    assert!(charges[1] - charges[0] >= 300, "its 5000 ms: {charges:?}");
}

#[test]
fn a_swings_window_and_cooldown_run_at_the_speed_it_started_with() {
    let hit_at = |enters: usize| {
        let strike = claw(json!({ "window": { "startMs": 100, "endMs": 200 } }));
        let clip = one_shot("attack_jab", 1.0, &[]);
        let attack = swinging(1000.0, strike);
        let (mut scene, enemy) = swing_scene(clip, untimed(JAB), attack, vec![]);
        let other = second_player(&mut scene, Vec3::new(9.0, 0.0, 0.0));
        let set_speed = |scene: &mut Scene, attack: f32| {
            let speeds = WeaponSpeedComponent {
                descriptor: None,
                switch: 1.0,
                reload: 1.0,
                attack,
            };
            scene.reg.set_component(enemy, speeds).unwrap();
        };
        set_speed(&mut scene, 2.0);
        for tick in 0..20 {
            let at = if tick == enters {
                Vec3::new(1.4, 0.0, -0.9)
            } else {
                Vec3::new(9.0, 0.0, 0.0)
            };
            place(&mut scene, other, at);
            scene.tick();
            if tick == 0 {
                assert!((cooldown(&scene, enemy, JAB) - 500.0).abs() < 1.0);
                set_speed(&mut scene, 1.0);
            }
        }
        health(&scene, other) < 100.0
    };
    // 50 ms to 100 ms.
    let open: Vec<usize> = (0..20).filter(|&tick| hit_at(tick)).collect();
    assert_eq!(open, vec![3, 4, 5, 6]);
}

#[test]
fn a_swing_holds_its_turn_until_its_window_closes() {
    let strike = claw(json!({ "window": { "startMs": 0, "endMs": 200 } }));
    let mut release = act("attack_jab", Some(hit_jab()));
    release.attack_turn = Some(JAB.to_string());
    // Left on the tick after the blow.
    let graph = clip_graph(
        "jab",
        vec![("jab", release), ("rest", act("idle", None))],
        vec![("jab", vec![edge("rest", after_ms(510.0))])],
        vec![(JAB, swinging(0.0, strike))],
    );
    let mut scene = Scene::new(vec![one_shot("attack_jab", 1.0, &[("hit", 0.5)])]);
    let first = scene.spawn(0, &graph, "jab");
    let second = scene.spawn(1, &graph, "jab");
    let pawn = scene.pawn;
    for body in [first, second, pawn] {
        stand(&mut scene, body);
    }
    draw_token_zero(&mut scene, first, JAB);
    draw_token_zero(&mut scene, second, JAB);
    one_token(&mut scene, 1);
    let mut held = Vec::new();
    for tick in 0..60 {
        // Its target leaves with the window open.
        if tick == 34 {
            place(&mut scene, pawn, AWAY);
        }
        scene.tick();
        if holds_turn(&scene, first) {
            held.push(tick);
        }
        assert!(
            !(holds_turn(&scene, first) && holds_turn(&scene, second)),
            "tick {tick}: one turn"
        );
    }
    // The start on 30 opens a window whose last tick is 42.
    assert_eq!(held.last(), Some(&42), "{held:?}");
}

// ---------------------------------------------------------------------------
// Repeats, dormant runs and rebinds
// ---------------------------------------------------------------------------

#[test]
fn every_pass_of_a_release_swings_and_the_cooldown_runs_from_the_last() {
    // Passes 150 ms apart, each closing the 200 ms window before it, by a point
    // or by a span.
    let short = json!({ "window": { "startMs": 0, "endMs": 200 } });
    let point = ClipSpec {
        looping: true,
        ..one_shot("attack_jab", 0.15, &[("hit", 0.05)])
    };
    let span = ClipSpec {
        looping: true,
        duration: 0.15,
        ..spanning("attack_jab", &[("hit", 0.05, 0.1)])
    };
    for (label, clip, strike) in [("point", point, short), ("span", span, json!({}))] {
        let (mut scene, enemy) = three_passes(clip, swinging(1000.0, claw(strike)));
        let hits = scene.hits(40);
        assert_eq!(hits.len(), 3, "{label}: one hit a pass: {hits:?}");
        for pair in hits.windows(2) {
            assert_eq!(pair[1] - pair[0], 9, "{label}: {hits:?}");
        }
        let elapsed = (39 - hits[2]) as f32 * 1000.0 * DT;
        let left = cooldown(&scene, enemy, JAB);
        assert!(
            (left - (1000.0 - elapsed)).abs() < 20.0,
            "{label}: {left} ms left {elapsed} ms after the last"
        );
    }
}

#[test]
fn a_window_inside_a_dormant_run_resolves_once() {
    // Five ticks from the start.
    let strike = claw(json!({ "window": { "startMs": 17, "endMs": 83 } }));
    let (mut scene, _) = swing_scene(
        one_shot("attack_jab", 1.0, &[]),
        untimed(JAB),
        swinging(9000.0, strike),
        vec![],
    );
    let pawn = scene.pawn;
    tick_as(&mut scene, AiRun::Run);
    assert_eq!(health(&scene, pawn), 100.0, "its window is not open yet");
    for _ in 0..7 {
        tick_as(&mut scene, AiRun::Skip);
    }
    assert_eq!(health(&scene, pawn), 100.0);
    tick_as(&mut scene, AiRun::RunDormant { decide: false });
    assert_eq!(health(&scene, pawn), 100.0 - DAMAGE, "one hit, on its run");
    for _ in 0..8 {
        tick_as(&mut scene, AiRun::RunDormant { decide: false });
    }
    assert_eq!(health(&scene, pawn), 100.0 - DAMAGE, "and no other");
}

#[test]
fn a_window_outlives_the_target_that_opened_it() {
    #[derive(Debug, Clone, Copy, PartialEq)]
    enum Fate {
        Killed,
        Disconnected,
        Respawned,
    }
    for fate in [Fate::Killed, Fate::Disconnected, Fate::Respawned] {
        // Five ticks, from the start on tick 30.
        let strike = claw(json!({ "damage": 500, "window": { "startMs": 0, "endMs": 67 } }));
        let (mut scene, enemy) = jab_at_half(swinging(1000.0, strike));
        let pawn = scene.pawn;
        let other = second_player(&mut scene, Vec3::new(9.0, 0.0, 0.0));
        for tick in 0..40 {
            match tick {
                30 if fate == Fate::Disconnected => scene.reg.despawn(pawn).unwrap(),
                31 if fate == Fate::Respawned => heal(&mut scene, pawn),
                32 => {
                    assert_eq!(health(&scene, other), 100.0, "{fate:?}");
                    place(&mut scene, other, Vec3::new(1.4, 0.0, -0.9));
                }
                33 => {
                    assert_eq!(health(&scene, other), 0.0, "{fate:?}: hit on its third");
                    heal(&mut scene, other);
                }
                _ => {}
            }
            scene.tick();
        }
        assert_eq!(health(&scene, other), 100.0, "{fate:?}: and only once");
        match fate {
            Fate::Killed => assert_eq!(health(&scene, pawn), 0.0),
            Fate::Respawned => assert_eq!(health(&scene, pawn), 100.0, "not struck again"),
            Fate::Disconnected => {}
        }
        let left = cooldown(&scene, enemy, JAB);
        assert!(
            (left - 850.0).abs() < 20.0,
            "{fate:?}: {left} ms from its start"
        );
    }
}

// ---------------------------------------------------------------------------
// What names it
// ---------------------------------------------------------------------------

#[test]
fn a_kill_credits_the_attack_and_its_sound_plays_once_a_swing() {
    let strike =
        |damage: f32| claw(json!({ "damage": damage, "window": { "startMs": 0, "endMs": 200 } }));
    let (mut scene, enemy) = jab_at_half(swinging(1000.0, strike(500.0)));
    let other = second_player(&mut scene, AWAY);
    let mut cues = 0;
    for tick in 0..60 {
        if tick == 36 {
            place(&mut scene, other, Vec3::new(1.4, 0.0, -0.9));
        }
        let result = scene.tick();
        cues += result
            .events
            .iter()
            .filter(|event| matches!(&event.cue, AiCue::Attack { attack, .. } if attack == JAB))
            .count();
    }
    assert_eq!(cues, 1, "two bodies struck by one swing");
    for body in [scene.pawn, other] {
        let health = scene.reg.get_component::<HealthComponent>(body).unwrap();
        assert_eq!(health.current, 0.0);
        let entries = health.contributor_ledger.entries();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].source_id, "brute:jab");
        assert_eq!(entries[0].last_attacker, Some(enemy));
    }
}

#[test]
fn two_archetypes_sharing_an_attack_name_swing_their_own_strikes() {
    let mut scene = Scene::new(vec![one_shot("attack_jab", 1.0, &[])]);
    let pawn = scene.pawn;
    stand(&mut scene, pawn);
    let spawn = |scene: &mut Scene, index, class: &str, damage: f32| {
        let mut graph = jab_graph(untimed(JAB), vec![]);
        graph.attacks.insert(
            JAB.to_string(),
            swinging(9000.0, claw(json!({ "damage": damage }))),
        );
        let enemy = scene.spawn(index, &graph, "jab");
        stand(scene, enemy);
        let mut provenance = scene
            .reg
            .get_component::<postretro_entities::provenance::DescriptorProvenance>(enemy)
            .unwrap()
            .clone();
        provenance.canonical_name = class.to_string();
        scene.reg.set_component(enemy, provenance).unwrap();
        enemy
    };
    let brute = spawn(&mut scene, 0, "brute", 8.0);
    let hound = spawn(&mut scene, 1, "hound", 3.0);
    scene.tick();
    assert_eq!(health(&scene, pawn), 100.0 - 11.0);
    let weapons = &scene.runtime.weapons;
    assert!(weapons.weapon(brute, "brute:jab").is_some());
    assert!(weapons.weapon(brute, "hound:jab").is_none());
    assert!(weapons.weapon(hound, "hound:jab").is_some());
}
