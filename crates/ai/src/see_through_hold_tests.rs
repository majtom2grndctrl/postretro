// An NPC's attack at a surface that passes sight and stops shots, end to end
// through the AI tick: what is held, when it counts, and what ends the hold.
// See: context/lib/entity_model.md §7c (What behavior sees)

use super::*;
use crate::alloc_probe::AllocSnapshot;
use crate::collision::MovingBody;
use crate::collision::test_surfaces::{
    SeeThroughRules, SurfaceRule, SurfacedLevel, TextureSurface, fence, glass, shot_through_glass,
};
use crate::npc_launch::ShotLaunch;
use crate::weapon_controller::{WeaponAim, WeaponAttackRequest};
use postretro_entities::DEFAULT_ENEMY_FACTION_NAME;
use postretro_entities::PLAYER_FACTION_NAME;

/// Between the gunner's eye (x = 0) and its muzzle (x about 0.3).
const AT_THE_GUN: f32 = 0.1;
/// Inside the 2 m near distance of the muzzle.
const NEAR: f32 = COVER_X;
/// More than six metres past the near distance.
const FAR: f32 = 8.5;
/// Beyond [`FAR`], inside the rifle's 12 m range.
const FAR_PLAYER: Vec3 = Vec3::new(10.0, 1.0, -0.3);
const PANE_THICKNESS: f32 = 0.02;

/// A pane across the gunner's lines with its near face at `x`, topping out at
/// `top`.
fn pane_to(x: f32, top: f32, surface: TextureSurface) -> CollisionWorld {
    SurfacedLevel::default()
        .with_box(
            Vec3::new(x, -2.0, -2.3),
            Vec3::new(x + PANE_THICKNESS, top, 1.7),
            surface,
        )
        .build()
}

/// A pane over every line between the gunner and its target.
fn pane(x: f32, surface: TextureSurface) -> CollisionWorld {
    pane_to(x, 4.0, surface)
}

/// A cutout authored to block sight.
fn blind_fence() -> TextureSurface {
    TextureSurface::Cutout(SeeThroughRules {
        sight: SurfaceRule::Stop,
        ..SeeThroughRules::CUTOUT_DEFAULT
    })
}

/// A gunner scene with its player at `at`, wearing a body shots can strike.
fn scene_at(weapon: EntityTypeDescriptor, at: Vec3) -> Scene {
    let mut scene = gunner_scene(weapon);
    let pawn = scene.pawn;
    set_enemy_position(&mut scene.reg, pawn, at);
    set_enemy_hitbox(
        &mut scene.reg,
        pawn,
        Hitbox {
            half_extents: Vec3::new(0.4, 0.8, 0.4),
            offset: Vec3::new(0.0, 0.8, 0.0),
        },
    );
    scene
}

fn sees_its_target(scene: &Scene, enemy: EntityId) -> bool {
    scene.brain(enemy).time_since_target_visible == 0.0
}

/// Fly every launched shot through `world`; the player's health after.
fn health_after_flight(scene: Scene, world: &CollisionWorld) -> f32 {
    health_past(
        scene,
        &CombinedCollisionWorld::static_only(world, MovingBody::Nobody),
    )
}

/// [`health_after_flight`] with the world's movers in it.
fn health_past(mut scene: Scene, world: &CombinedCollisionWorld<'_>) -> f32 {
    let registry = Rc::new(RefCell::new(std::mem::replace(
        &mut scene.reg,
        EntityRegistry::new(),
    )));
    for _ in 0..120 {
        crate::sim::advance(
            &registry,
            postretro_entities::LiveFriendlyFire::engine_defaults(),
            world,
            &HitZoneStore::new(),
            0.0,
            DT,
            &mut |_| {},
        );
    }
    let registry = registry.borrow();
    player_hp(&registry, scene.pawn)
}

/// One activity firing the volley with no clip moment, never left.
fn fire_graph() -> BehaviorGraphDescriptor {
    volley_graph("fire", vec![("fire", firing("shoot"))], vec![])
}

/// Two activities firing the volley, swapping every tick: a fresh dwell each
/// tick, so every tick the gates pass can fire.
fn fresh_dwell_graph() -> BehaviorGraphDescriptor {
    volley_graph(
        "a",
        vec![("a", firing("shoot")), ("b", firing("shoot"))],
        vec![
            ("a", vec![edge("b", after_ms(0.0))]),
            ("b", vec![edge("a", after_ms(0.0))]),
        ],
    )
}

/// One turn at a time for every volley, each refreshing `refresh_ms` once it
/// ends.
fn one_refreshing_token(scene: &mut Scene, refresh_ms: f32) {
    let vocabulary = postretro_foundation::attack_budget::AttackBudgetVocabulary::from_manifest(
        None,
        Some(&serde_json::json!({ "default": [{
            "token": { "kind": "attackToken", "name": "default" },
            "limit": 1,
            "refreshMs": refresh_ms,
        }] })),
    )
    .expect("a valid token budget");
    scene.reg.set_attack_budgets(Arc::new(vocabulary));
}

/// `engage` over an `offense` layer whose leaves `a` and `b` run as given,
/// swapping every `swap_ms`.
fn swapping_graph(
    a: BehaviorActivityDescriptor,
    b: BehaviorActivityDescriptor,
    swap_ms: f32,
) -> BehaviorGraphDescriptor {
    let offense = BehaviorLayerDescriptor::Graph(BehaviorGraphEnvelope {
        rest_exits: Default::default(),
        initial: "a".to_string(),
        activities: BTreeMap::from([("a".to_string(), a), ("b".to_string(), b)]),
        transitions: BTreeMap::from([
            ("a".to_string(), vec![edge("b", after_ms(swap_ms))]),
            ("b".to_string(), vec![edge("a", after_ms(swap_ms))]),
        ]),
    });
    let mut engage = resting();
    engage.layers = BTreeMap::from([("offense".to_string(), offense)]);
    clip_graph(
        "engage",
        vec![("engage", engage)],
        vec![],
        vec![(VOLLEY, rifle_attack()), (JAB, jab_attack(0.0))],
    )
}

// ---------------------------------------------------------------------------
// Shots at a fence and at glass
// ---------------------------------------------------------------------------

#[test]
fn a_gunner_fires_through_a_surface_that_passes_shots_wherever_it_crosses_the_line() {
    let ticks = burst_ticks();
    let open = CollisionWorld::new();
    let fly = |world: &CollisionWorld| {
        let mut scene = scene_at(burst_rifle(), FAR_PLAYER);
        let enemy = spawn_gunner(&mut scene, 0, &fire_graph(), "fire");
        let shots = run(&mut scene, enemy, 30, |_, _| world);
        let held_count = held(&scene, enemy, 0);
        (shots, held_count, health_after_flight(scene, world))
    };
    let (_, _, struck) = fly(&open);
    assert!(struck < 100.0, "fixture: in the open the burst lands");
    for (label, surface) in [
        ("fence", fence()),
        ("glass passing shots", shot_through_glass()),
    ] {
        for x in [AT_THE_GUN, NEAR, FAR] {
            let (shots, held_count, health) = fly(&pane(x, surface));
            assert_eq!(ticks_of(&shots), ticks, "{label} at {x}: the whole burst");
            assert_from_muzzle(&shots[0], label);
            if x == AT_THE_GUN {
                assert!(
                    shots[0].origin.x > x + PANE_THICKNESS,
                    "fixture: the pane stands between eye and muzzle: {shots:?}"
                );
            }
            assert_eq!(held_count, 0, "{label} at {x}: nothing is held");
            assert_eq!(health, struck, "{label} at {x}: every shot lands beyond it");
        }
    }
}

#[test]
fn glass_on_the_eye_line_holds_the_attack_counting_once_at_any_distance() {
    let open = CollisionWorld::new();
    for x in [AT_THE_GUN, NEAR, FAR] {
        let world = pane(x, glass());
        let mut scene = scene_at(single_rifle(), FAR_PLAYER);
        let enemy = spawn_gunner(&mut scene, 0, &fire_graph(), "fire");
        for tick in 0..40 {
            let result = tick_in(&mut scene, &world);
            assert!(
                result.projectile_spawns.is_empty(),
                "glass at {x}, tick {tick}: no shot"
            );
            assert_eq!(
                held(&scene, enemy, 0),
                1,
                "glass at {x}, tick {tick}: one count for the whole hold"
            );
            assert!(
                sees_its_target(&scene, enemy),
                "glass at {x}, tick {tick}: the target stays visible"
            );
        }
        assert_eq!(magazine(&scene, enemy), 30, "glass at {x}: nothing spent");
        assert!(
            volley_cooldown(&scene, enemy) <= 0.0,
            "glass at {x}: the attack never started"
        );
        // The hold ends the tick the line clears, on the attack's own shot.
        let shots = run(&mut scene, enemy, 1, |_, _| &open);
        assert_eq!(shots.len(), 1, "glass at {x}: the first clear tick fires");
        assert_eq!((fired(&scene, enemy, 0), held(&scene, enemy, 0)), (1, 1));
    }
}

#[test]
fn an_opaque_wall_or_a_fence_blocking_sight_holds_fire_and_counts_nothing() {
    let clear = pane(FAR, fence());
    for (label, surface) in [
        ("opaque wall", TextureSurface::Opaque),
        ("fence blocking sight", blind_fence()),
    ] {
        // Past the near distance, so the gun's near path is clear.
        let world = pane(FAR, surface);
        for sighted_first in [false, true] {
            let mut scene = scene_at(single_rifle(), FAR_PLAYER);
            let enemy = spawn_gunner(&mut scene, 0, &fire_graph(), "fire");
            // Longer than the loss grace, so a first sighting fires nothing.
            seed_cooldown(&mut scene, enemy, 200.0);
            let shots = run(&mut scene, enemy, 40, |_, tick| {
                if sighted_first && tick == 0 {
                    &clear
                } else {
                    &world
                }
            });
            assert!(shots.is_empty(), "{label}: no shot: {shots:?}");
            assert_eq!(held(&scene, enemy, 0), 0, "{label}: no hold counts");
            assert!(!sees_its_target(&scene, enemy), "{label}: sight is blocked");
            // The same pane without the rule that blocks sight.
            let shots = run(&mut scene, enemy, 5, |_, _| &clear);
            assert_eq!(shots.len(), 1, "{label}: past a plain fence it fires");
        }
    }
}

#[test]
fn a_gunner_seeing_over_a_barrier_past_the_near_distance_fires_into_it() {
    // Under the eye's line at x = 3 (about 1.66 m), over the gun's (1.49 m).
    const TOP: f32 = 1.57;
    let ticks = burst_ticks();
    let open = CollisionWorld::new();
    let fly = |world: &CollisionWorld| {
        let mut scene = scene_at(burst_rifle(), PLAYER);
        let enemy = spawn_gunner(&mut scene, 0, &fire_graph(), "fire");
        let shots = run(&mut scene, enemy, 30, |_, _| world);
        assert!(sees_its_target(&scene, enemy), "fixture: the eye sees over");
        let held_count = held(&scene, enemy, 0);
        (shots, held_count, health_after_flight(scene, world))
    };
    for (label, surface) in [("opaque", TextureSurface::Opaque), ("glass", glass())] {
        let (shots, held_count, health) = fly(&pane_to(COLUMN_X, TOP, surface));
        assert_eq!(ticks_of(&shots), ticks, "{label}: the whole burst flies");
        assert_eq!(held_count, 0, "{label}: nothing is held");
        assert_eq!(health, 100.0, "{label}: the barrier takes every shot");
    }
    let (_, _, health) = fly(&open);
    assert!(health < 100.0, "fixture: in the open the burst lands");
}

// ---------------------------------------------------------------------------
// What a graph reads, and when a hold counts
// ---------------------------------------------------------------------------

/// `peek` fires the volley and leaves for `settle` once a hold has counted
/// while the target is visible.
fn peek_graph() -> BehaviorGraphDescriptor {
    let leave = IrNode::And {
        a: Box::new(brain_input(BRAIN_TARGET_VISIBLE_INPUT)),
        b: Box::new(at_least(BRAIN_ATTACKS_HELD_IN_ACTIVITY_INPUT, 1.0)),
    };
    volley_graph(
        "peek",
        vec![("peek", firing("shoot")), ("settle", resting())],
        vec![("peek", vec![edge("settle", leave)])],
    )
}

#[test]
fn a_row_on_the_held_count_leaves_the_activity_while_the_target_is_visible() {
    let graph = peek_graph();
    for (label, surface, expected) in [("glass", glass(), "settle"), ("fence", fence(), "peek")] {
        let world = pane(FAR, surface);
        let mut scene = scene_at(single_rifle(), FAR_PLAYER);
        let enemy = spawn_gunner(&mut scene, 0, &graph, "peek");
        tick_in(&mut scene, &world);
        assert_eq!(scene.state(enemy), "peek", "{label}: held on its entry");
        tick_in(&mut scene, &world);
        assert_eq!(
            scene.state(enemy),
            expected,
            "{label}: the next tick's rows"
        );
    }
}

#[test]
fn a_hold_counts_on_the_tick_the_attack_would_have_started() {
    #[derive(Debug, Clone, Copy)]
    enum Wait {
        Range,
        Facing,
        Cooldown,
    }
    // The first tick that fired or counted a hold, and the count at the end.
    let trace = |wait: Wait, world: &CollisionWorld| {
        let mut scene = scene_at(single_rifle(), FAR_PLAYER);
        let enemy = spawn_gunner(&mut scene, 0, &fire_graph(), "fire");
        let pawn = scene.pawn;
        match wait {
            // Past the rifle's 12 m.
            Wait::Range => {
                set_enemy_position(&mut scene.reg, pawn, FAR_PLAYER + Vec3::X * 4.0);
            }
            Wait::Facing => set_enemy_yaw(&mut scene.reg, enemy, -1.0),
            Wait::Cooldown => seed_cooldown(&mut scene, enemy, 150.0),
        }
        let mut started = None;
        for tick in 0..60 {
            if matches!(wait, Wait::Range) && tick == 10 {
                set_enemy_position(&mut scene.reg, pawn, FAR_PLAYER);
            }
            let result = tick_in(&mut scene, world);
            assert!(sees_its_target(&scene, enemy), "fixture: {wait:?}");
            let acted = !result.projectile_spawns.is_empty() || held(&scene, enemy, 0) > 0;
            if acted && started.is_none() {
                started = Some(tick);
            }
        }
        (started, held(&scene, enemy, 0))
    };
    let (open, glazed) = (CollisionWorld::new(), pane(FAR, glass()));
    for wait in [Wait::Range, Wait::Facing, Wait::Cooldown] {
        let (fires, none_held) = trace(wait, &open);
        assert!(
            fires.is_some_and(|tick| tick > 0),
            "fixture: {wait:?} delays the shot: {fires:?}"
        );
        assert_eq!(none_held, 0, "{wait:?}: in the open nothing is held");
        assert_eq!(
            trace(wait, &glazed),
            (fires, 1),
            "{wait:?}: the hold counts once, on the tick the shot would have left"
        );
    }
}

#[test]
fn a_clip_timed_attack_counts_one_hold_for_each_moment_it_whiffs() {
    let graph = swapping_graph(firing_at_kick("strike"), resting(), 100.0);
    // Each tick's launches and the enclosing activity's holds so far.
    let trace = |world: &CollisionWorld| {
        let mut scene = scene_at(single_rifle(), FAR_PLAYER);
        let enemy = spawn_gunner(&mut scene, 0, &graph, "engage");
        let (mut launches, mut holds) = (Vec::new(), Vec::new());
        for _ in 0..30 {
            let result = tick_in(&mut scene, world);
            launches.push(result.projectile_spawns.len() as u32);
            holds.push(held(&scene, enemy, 0));
        }
        (launches, holds)
    };
    let (launches, holds) = trace(&CollisionWorld::new());
    let moments: u32 = launches.iter().sum();
    assert!(
        moments >= 2,
        "fixture: the moment comes round: {launches:?}"
    );
    assert!(holds.iter().all(|&count| count == 0));

    let (none, holds) = trace(&pane(FAR, glass()));
    assert!(none.iter().all(|&count| count == 0), "glass holds each one");
    let expected: Vec<u32> = launches
        .iter()
        .scan(0, |total, launched| {
            *total += launched;
            Some(*total)
        })
        .collect();
    assert_eq!(holds, expected, "one hold per moment, on the moment's tick");
}

#[test]
fn a_weapon_that_refuses_to_start_behind_glass_holds_nothing() {
    for loaded in [true, false] {
        let mut scene = scene_at(single_rifle(), FAR_PLAYER);
        let enemy = spawn_gunner(&mut scene, 0, &fire_graph(), "fire");
        seed_cooldown(&mut scene, enemy, 50.0);
        let world = pane(FAR, glass());
        tick_in(&mut scene, &world);
        if !loaded {
            scene
                .runtime
                .weapons
                .weapon_mut(enemy, RIFLE)
                .unwrap()
                .magazine = 0;
        }
        run(&mut scene, enemy, 20, |_, _| &world);
        assert_eq!(
            held(&scene, enemy, 0),
            u32::from(loaded),
            "loaded: {loaded}"
        );
    }
}

#[test]
fn a_charge_behind_glass_never_begins_and_counts_on_its_start_tick() {
    let mut charged = rifle(1, 0.0, 300.0, 30);
    charged.weapon.as_mut().unwrap().primary = serde_json::from_value(serde_json::json!({
        "trigger": "press", "recoveryMs": 300,
        "charge": { "minMs": 0, "fullMs": 50 },
        "steps": [{ "kind": "shot" }],
    }))
    .expect("a valid charged action");
    let mut scene = scene_at(charged, FAR_PLAYER);
    let enemy = spawn_gunner(&mut scene, 0, &fire_graph(), "fire");
    let world = pane(FAR, glass());
    for tick in 0..20 {
        tick_in(&mut scene, &world);
        assert_eq!(held(&scene, enemy, 0), 1, "tick {tick}");
        assert!(
            scene
                .runtime
                .weapons
                .weapon(enemy, RIFLE)
                .unwrap()
                .state
                .activation_cursor()
                .is_none(),
            "tick {tick}: no charge runs"
        );
    }
    let open = CollisionWorld::new();
    let shots = run(&mut scene, enemy, 15, |_, _| &open);
    assert_eq!(shots.len(), 1, "the cleared charge fires: {shots:?}");
}

// ---------------------------------------------------------------------------
// A pane stepping in, against an opaque wall there
// ---------------------------------------------------------------------------

#[test]
fn a_pane_stepping_in_mid_burst_flies_and_holds_what_an_opaque_wall_does() {
    let ticks = burst_ticks();
    let open = CollisionWorld::new();
    // Each tick's launches, and the counts and magazine it left.
    let trace = |world: &CollisionWorld, from: usize| {
        let mut scene = scene_at(burst_rifle(), FAR_PLAYER);
        let enemy = spawn_gunner(&mut scene, 0, &fire_graph(), "fire");
        (0..40)
            .map(|tick| {
                let world = if tick >= from { world } else { &open };
                let result = tick_in(&mut scene, world);
                let shots: Vec<(Vec3, Vec3)> = record(&scene, enemy, tick, &result)
                    .iter()
                    .map(|shot| (shot.origin, shot.direction))
                    .collect();
                (
                    shots,
                    held(&scene, enemy, 0),
                    fired(&scene, enemy, 0),
                    magazine(&scene, enemy),
                )
            })
            .collect::<Vec<_>>()
    };
    for (x, held_count, fired_count) in [(FAR, 0, 3), (NEAR, 2, 1)] {
        for from in [ticks[0] + 1, ticks[1]] {
            let pane_run = trace(&pane(x, glass()), from);
            let wall_run = trace(&pane(x, TextureSurface::Opaque), from);
            for (tick, (pane_tick, wall_tick)) in pane_run.iter().zip(&wall_run).enumerate() {
                assert_eq!(pane_tick, wall_tick, "at {x} from {from}, tick {tick}");
            }
            let (_, held_last, fired_last, _) = wall_run.last().unwrap();
            assert_eq!(
                (*held_last, *fired_last),
                (held_count, fired_count),
                "fixture: a burst flies on past the near distance and is held within it"
            );
        }
    }
}

#[test]
fn a_pane_takes_the_loss_grace_an_opaque_wall_does_before_it_holds_the_next_attack() {
    const FROM: usize = 10;
    let graph = fresh_dwell_graph();
    let open = CollisionWorld::new();
    let shot_ticks = |surface| {
        let world = pane(FAR, surface);
        let mut scene = scene_at(single_rifle(), FAR_PLAYER);
        let enemy = spawn_gunner(&mut scene, 0, &graph, "a");
        let shots = run(&mut scene, enemy, 25, |_, tick| {
            if tick >= FROM { &world } else { &open }
        });
        ticks_of(&shots)
    };
    let behind_glass = shot_ticks(glass());
    assert_eq!(behind_glass, shot_ticks(TextureSurface::Opaque));
    let last = *behind_glass.last().expect("fixture: it fires in the open");
    let grace_ends = FROM + crate::perception::LOS_GRACE_TICKS as usize;
    assert!(
        (FROM..grace_ends).contains(&last),
        "the grace window still fires, and nothing after it: {behind_glass:?}"
    );
    assert!(
        shot_ticks(fence()).iter().any(|&tick| tick >= grace_ends),
        "fixture: past a fence it fires on"
    );
}

#[test]
fn an_attack_held_at_glass_leaves_another_weapons_burst_in_flight() {
    let ticks = burst_ticks();
    let open = CollisionWorld::new();
    let world = pane(FAR, glass());
    // The snipe comes due on tick 1, once the burst's first shot is counted.
    let fly = |snipe_ready_ms: f32| {
        let mut scene = two_rifle_scene(renamed(rifle(1, 0.0, 1000.0, 30), LONG, 0.05));
        let pawn = scene.pawn;
        set_enemy_position(&mut scene.reg, pawn, FAR_PLAYER);
        let enemy = spawn_gunner(&mut scene, 0, &handover_graph(), "spray");
        let mut brain = scene.brain(enemy);
        brain
            .attack_cooldown_remaining_ms
            .insert(SNIPE.to_string(), snipe_ready_ms);
        scene.reg.set_component(enemy, brain).unwrap();
        let mut shots = Vec::new();
        for tick in 0..30 {
            let world = if tick > 0 { &world } else { &open };
            let result = tick_in(&mut scene, world);
            shots.extend(
                result
                    .projectile_spawns
                    .iter()
                    .map(|spawn| (tick, spawn.descriptor_class.clone())),
            );
        }
        let long = scene.runtime.weapons.weapon(enemy, LONG).unwrap().magazine;
        (shots, long, held(&scene, enemy, 0))
    };
    // Due once the glass has outlasted the loss grace, mid-burst.
    let (shots, long, held_count) = fly(100.0);
    assert_eq!(
        shots,
        ticks
            .iter()
            .map(|&tick| (tick, RIFLE.to_string()))
            .collect::<Vec<_>>(),
        "the held snipe leaves the burst firing"
    );
    assert_eq!((long, held_count), (30, 1), "held once, never started");
    // Due inside the grace, it starts and cancels the burst.
    let (shots, long, _) = fly(0.0);
    assert_eq!(long, 29, "fixture: {shots:?}");
}

// ---------------------------------------------------------------------------
// The group's attack budget
// ---------------------------------------------------------------------------

// Regression: a gunner held at glass took the group's one turn each time it
// freed and started its refresh, though it fired nothing. Refunding that refresh
// alone still leaves the open gunner a tick late: the held one is first in line.
#[test]
fn a_gunner_held_at_glass_costs_its_group_no_turn() {
    // Beside the pane, its own line to the player clear of it.
    const OPEN_AT: Vec3 = Vec3::new(0.0, 0.0, 4.0);
    let trace = |surface| {
        let world = pane(COLUMN_X, surface);
        let mut scene = scene_at(single_rifle(), FAR_PLAYER);
        one_refreshing_token(&mut scene, 200.0);
        let behind = spawn_gunner(&mut scene, 0, &fire_graph(), "fire");
        let open = spawn_gunner(&mut scene, 1, &fresh_dwell_graph(), "a");
        set_enemy_position(&mut scene.reg, open, OPEN_AT);
        let mut shots = Vec::new();
        for tick in 0..90 {
            let result = tick_in(&mut scene, &world);
            shots.extend(record(&scene, open, tick, &result));
            assert!(
                !scene.brain(behind).attack_turns.holds_any(),
                "{surface:?}, tick {tick}: the blocked gunner holds no turn"
            );
        }
        assert_eq!(fired(&scene, behind, 0), 0, "{surface:?}");
        (ticks_of(&shots), held(&scene, behind, 0))
    };
    let (behind_wall, none_held) = trace(TextureSurface::Opaque);
    assert!(
        behind_wall.len() >= 3,
        "fixture: the open gunner fires each time the token frees: {behind_wall:?}"
    );
    assert_eq!(none_held, 0, "an opaque wall counts no hold");
    assert_eq!(trace(glass()), (behind_wall, 1), "the pane costs nothing");
}

// Regression: each hold cleared the gunner's wait, so once the pane was gone it
// joined the back of the line it had headed.
#[test]
fn a_gunner_held_at_glass_keeps_its_place_in_line() {
    let glazed = pane(COLUMN_X, glass());
    let clear = CollisionWorld::new();
    let mut scene = scene_at(single_rifle(), FAR_PLAYER);
    one_refreshing_token(&mut scene, 200.0);
    // Spawned first, the open gunner wins a tie in waiting time.
    let open = spawn_gunner(&mut scene, 0, &fresh_dwell_graph(), "a");
    let behind = spawn_gunner(&mut scene, 1, &fire_graph(), "fire");
    set_enemy_position(&mut scene.reg, open, Vec3::new(0.0, 0.0, 4.0));
    let (mut shots, mut tick) = (0, 0);
    let mut step = |scene: &mut Scene, world: &CollisionWorld| {
        let result = tick_in(scene, world);
        shots += result.projectile_spawns.len();
        tick += 1;
        assert!(tick < 200, "fixture: the token keeps coming free");
        shots
    };
    while step(&mut scene, &glazed) < 2 {}
    // The open gunner asks again before the pane goes, with the token still out.
    for _ in 0..3 {
        assert_eq!(step(&mut scene, &glazed), 2, "fixture: the token is out");
    }
    while step(&mut scene, &clear) < 3 {}
    assert_eq!(fired(&scene, behind, 0), 1, "the held gunner is next");
}
#[test]
fn a_held_attack_that_draws_nothing_earns_no_place_in_line() {
    let world = pane(COLUMN_X, glass());
    for (draws, waits) in [(None, true), (Some(Vec::new()), false)] {
        let mut graph = fire_graph();
        graph.attacks.get_mut(VOLLEY).expect("the volley").draws = draws;
        let mut scene = scene_at(single_rifle(), FAR_PLAYER);
        let enemy = spawn_gunner(&mut scene, 0, &graph, "fire");
        for _ in 0..5 {
            tick_in(&mut scene, &world);
        }
        assert_eq!(held(&scene, enemy, 0), 1, "waits {waits}: the hold counts");
        assert_eq!(scene.brain(enemy).attack_turns.wait.is_some(), waits);
    }
}

// A granted attack that cannot start gives its turn back that tick and commits
// nothing.
#[test]
fn a_near_path_hold_still_starts_its_tokens_refresh_and_a_hold_at_glass_does_not() {
    use postretro_entities::components::brain::{AttackPoolId, AttackTokenId};
    for (label, world, player, refreshing) in [
        ("low cover at the gun", cover(LOW_LIP), PLAYER, 1),
        ("glass", pane(FAR, glass()), FAR_PLAYER, 0),
    ] {
        let mut scene = scene_at(single_rifle(), player);
        one_refreshing_token(&mut scene, 4000.0);
        let enemy = spawn_gunner(&mut scene, 0, &fire_graph(), "fire");
        for tick in 0..5 {
            tick_in(&mut scene, &world);
            assert_eq!(held(&scene, enemy, 0), 1, "{label}, tick {tick}");
            assert_eq!(
                scene
                    .runtime
                    .turns
                    .refreshing_now((AttackPoolId::Default, scene.pawn), AttackTokenId(0)),
                refreshing,
                "{label}, tick {tick}"
            );
            let brain = scene.brain(enemy);
            assert!(!brain.attack_turns.holds_any(), "{label}, tick {tick}");
            assert!(brain.attack_cooldown_remaining_ms.is_empty(), "{label}");
            assert_eq!(fired(&scene, enemy, 0), 0, "{label}, tick {tick}");
        }
    }
}

// Regression: each held tick built the whole frozen shot (a sound set, a
// projectile, a credit name) to read its radius.
#[test]
fn deciding_a_held_start_allocates_nothing_and_asks_at_the_shots_radius() {
    let mut scene = scene_at(single_rifle(), FAR_PLAYER);
    let enemy = spawn_gunner(&mut scene, 0, &fire_graph(), "fire");
    tick_in(&mut scene, &pane(FAR, glass()));
    let weapons = &mut scene.runtime.weapons;
    weapons.begin_tick(&mut scene.reg, 0.0, |_, _| false);

    let request = WeaponAttackRequest {
        canonical_weapon: RIFLE.to_string(),
        attack_name: VOLLEY.to_string(),
        mode: None,
        clip_moment: false,
        entry: 0,
        shot_line_clear: false,
    };
    let aim = WeaponAim {
        origin: EYE,
        direction: Vec3::X,
    };
    let asked = std::cell::Cell::new(None);
    let launch = |_: &str, radius: f32| {
        asked.set(Some(radius));
        ShotLaunch::Launch(aim)
    };
    let mut on_impact = |_: &mut EntityRegistry| {};
    let mut host = crate::ai_host::SimAiHost::new(&mut on_impact);
    let snapshot = AllocSnapshot::arm();
    let advance = weapons.advance_actor(
        &mut scene.reg,
        enemy,
        Some(request),
        Some(aim),
        &launch,
        0.0,
        &mut host,
    );
    let allocations = snapshot.allocs_since();
    assert!(
        advance.withheld_request.is_some_and(|held| held.held),
        "fixture: the start is held"
    );
    assert_eq!(asked.get(), Some(0.15), "the rifle's own radius");
    assert_eq!(allocations, 0);
}

// ---------------------------------------------------------------------------
// Strikes
// ---------------------------------------------------------------------------

/// Within the jab's 2 m reach, beyond a pane at [`NEAR`].
const IN_REACH: Vec3 = Vec3::new(1.5, 1.0, -0.3);

#[test]
fn a_strike_is_held_at_glass_and_lands_past_a_fence() {
    for (label, action) in [
        ("no clip moment", act("aim", Some(untimed(JAB)))),
        ("clip-timed", act("strike", Some(timed(JAB, "kick")))),
    ] {
        let graph = clip_graph(
            "jab",
            vec![("jab", action)],
            vec![],
            vec![(JAB, jab_attack(0.0))],
        );
        for (surface, lands, holds) in [
            (Some(glass()), false, 1),
            (Some(TextureSurface::Opaque), false, 0),
            (Some(fence()), true, 0),
            (None, true, 0),
        ] {
            let world = surface.map_or_else(CollisionWorld::new, |surface| pane(NEAR, surface));
            let mut scene = scene_at(single_rifle(), IN_REACH);
            let pawn = scene.pawn;
            let enemy = spawn_gunner(&mut scene, 0, &graph, "jab");
            let mut strikes = 0;
            for _ in 0..20 {
                let result = tick_in(&mut scene, &world);
                strikes += result
                    .events
                    .iter()
                    .filter(|event| event.address.as_deref() == Some(ENEMY_ATTACK_EVENT))
                    .count();
            }
            let expected = if lands { 100.0 - JAB_DAMAGE } else { 100.0 };
            assert_eq!(
                (
                    player_hp(&scene.reg, pawn),
                    strikes,
                    held(&scene, enemy, 0),
                    fired(&scene, enemy, 0),
                ),
                (expected, usize::from(lands), holds, u32::from(lands)),
                "{label}, {surface:?}"
            );
        }
    }
}

#[test]
fn a_landed_strike_ends_its_hold_so_the_next_hold_counts() {
    let graph = swapping_graph(
        act("aim", Some(untimed(JAB))),
        act("aim", Some(untimed(JAB))),
        200.0,
    );
    // The default enemy's blows on a player deal nothing under this table.
    let harmless = || {
        FactionRegistry::default()
            .with_friendly_fire(
                [FriendlyFireDescriptor {
                    from_faction: DEFAULT_ENEMY_FACTION_NAME.to_string(),
                    to_faction: PLAYER_FACTION_NAME.to_string(),
                    row: FriendlyFireRowDescriptor::damage(0.0),
                }],
                &FriendlyFireDefaultsDescriptor::default(),
            )
            .expect("the reserved names resolve")
    };
    for (label, factions, opens, damage, expected) in [
        ("landed", FactionRegistry::default(), true, JAB_DAMAGE, 2),
        ("landed for nothing", harmless(), true, 0.0, 2),
        ("never clear", FactionRegistry::default(), false, 0.0, 1),
    ] {
        let (open, glazed) = (CollisionWorld::new(), pane(NEAR, glass()));
        let mut scene = scene_at(single_rifle(), IN_REACH);
        let pawn = scene.pawn;
        // An unaligned player takes every blow whole, whatever the table says.
        set_crossfire_faction(
            &mut scene.reg,
            pawn,
            postretro_entities::PLAYER_FACTION_INDEX,
        );
        let enemy = spawn_gunner(&mut scene, 0, &graph, "engage");
        let (mut leaves, mut counts, mut strikes) = (Vec::new(), Vec::new(), 0);
        for tick in 0..30 {
            // Clear for one tick in the second leaf.
            let world = if opens && tick == 18 { &open } else { &glazed };
            let result = run_ai_tick_with_navigation_and_impact(
                &mut scene.reg,
                &mut scene.runtime,
                DT,
                AiTickInputs {
                    mover_nav: crate::nav::MoverNav::none(),
                    nav_graph: None,
                    collision_world: Some(world),
                    descriptors: &scene.descriptors,
                    descriptor_generation: 0,
                    factions: &factions,
                    faction_sentiment: &RefCell::new(FactionSentimentState::default()),
                    clips: Some(&scene.clips),
                    schedule: Default::default(),
                    cpu: None,
                },
                |_| {},
            );
            strikes += result
                .events
                .iter()
                .filter(|event| event.address.as_deref() == Some(ENEMY_ATTACK_EVENT))
                .count();
            leaves.push(scene.state(enemy));
            counts.push(held(&scene, enemy, 0));
        }
        let b = first(&leaves, "/b");
        let a_again = b + first(&leaves[b..], "/a");
        assert!(
            b < 18 && a_again > 18,
            "fixture: the line clears in `b`: {leaves:?}"
        );
        assert_eq!(strikes, usize::from(opens), "{label}: one strike");
        assert_eq!(player_hp(&scene.reg, pawn), 100.0 - damage, "{label}");
        assert_eq!(
            counts[a_again - 1],
            1,
            "{label}: one hold before: {counts:?}"
        );
        assert_eq!(
            *counts.last().unwrap(),
            expected,
            "{label}: the enclosing activity's holds: {counts:?}"
        );
    }
}

// ---------------------------------------------------------------------------
// Under a flinch or a stagger
// ---------------------------------------------------------------------------

#[test]
fn a_flinching_or_staggered_enemy_at_glass_counts_no_hold_until_it_can_attack() {
    let staggered = |staggered| {
        let sit = BehaviorActivityDescriptor {
            staggered,
            ..resting()
        };
        let mut fire = firing("shoot");
        fire.layers = swapping_graph(sit, resting(), 300.0).envelope.activities["engage"]
            .layers
            .clone();
        volley_graph("fire", vec![("fire", fire)], vec![])
    };
    let world = pane(FAR, glass());
    for (label, graph, reacts, waits) in [
        ("neither", fire_graph(), false, false),
        ("a flinch", fire_graph(), true, true),
        ("an unstaggered rest", staggered(false), false, false),
        ("a staggered one", staggered(true), false, true),
    ] {
        let mut scene = scene_at(single_rifle(), FAR_PLAYER);
        let enemy = spawn_gunner(&mut scene, 0, &graph, "fire");
        // Due about tick 6, inside the 0.4 s reaction and the 0.3 s stagger.
        seed_cooldown(&mut scene, enemy, 100.0);
        let counts: Vec<u32> = (0..40)
            .map(|tick| {
                if reacts && tick == 2 {
                    scene.switch(enemy, "hit_reaction");
                }
                let shots = tick_in(&mut scene, &world).projectile_spawns;
                assert!(shots.is_empty(), "{label}: glass stops every shot");
                held(&scene, enemy, 0)
            })
            .collect();
        assert_eq!(counts[10], u32::from(!waits), "{label}: {counts:?}");
        assert!(counts[39] >= 1, "{label}: held once it can attack");
    }
}

#[path = "see_through_mover_hold_tests.rs"]
mod see_through_mover_hold;

#[path = "strike_beside_gun_tests.rs"]
mod strike_beside_gun;
