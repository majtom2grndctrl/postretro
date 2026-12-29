// A strike attack's reach, queue and standoff, all measured in height too.
// See: context/lib/entity_model.md §7c

use super::super::stance_lowering::behavior_from_typescript;
use super::*;
use crate::collision::test_surfaces::{SurfacedLevel, glass};

/// Beside the enemy on the ground plane and 5 m over it.
const OVERHEAD: Vec3 = Vec3::new(1.0, 5.0, -0.3);
const BESIDE: Vec3 = Vec3::new(1.0, 0.0, -0.3);

#[test]
fn a_target_overhead_draws_no_swing_and_is_missed_at_a_moment() {
    let clip = || one_shot("attack_jab", 1.0, &[("hit", 0.5)]);
    for (action, starts) in [(untimed(JAB), vec![]), (hit_jab(), vec![30])] {
        let attack = swinging(9000.0, claw(json!({ "arc": 360 })));
        let (mut scene, _) = swing_scene(clip(), action, attack, vec![]);
        let pawn = scene.pawn;
        place(&mut scene, pawn, OVERHEAD);
        assert_eq!(swings(&mut scene, 45, |_, _| {}), starts);
        assert_eq!(health(&scene, pawn), 100.0);
    }
}

/// A brute whose `overhead` queues `slam`, a 2 m strike with `more` beside it,
/// whose release strikes at 0.5 s.
fn slam_scene(more: &str, at: Vec3) -> (Scene, EntityId) {
    let graph = behavior_from_typescript(
        "strike-height",
        &format!(
            r#"import {{ brain, defineAttack, defineEntity, defineMod, defineStance, defineStrike }} from "postretro";
            const overhead = defineStance({{ animation: "smash_windup", holdMs: 450 }});
            const claw = defineStrike({{ arc: 90, reach: 2, damage: 8 }});
            const slam = defineAttack({{
              strike: claw, cooldownMs: 9000, {more}
              beginningStance: overhead, release: {{ animation: "smash_strike" }},
            }});
            export default defineMod({{ name: "Height", id: "height", version: "1", entities: [
              defineEntity({{ canonicalName: "brute", components: {{ behavior: {{
                initial: "approach", moveSpeed: 3,
                activities: {{ approach: {{ animation: "walk", motion: "chaseTarget" }} }},
                transitions: {{
                  approach: [{{ to: overhead }}],
                  overhead: [{{ to: slam }}, {{ to: "approach", when: brain.timeInActivityMs.ge(90000) }}],
                }},
              }} }} }}),
            ] }});"#
        ),
    );
    let mut scene = Scene::new(vec![
        looping("smash_windup", 2.0, &[]),
        one_shot("smash_strike", 1.0, &[("hit", 0.5)]),
    ]);
    let enemy = scene.spawn(0, &graph, "approach");
    let pawn = scene.pawn;
    stand(&mut scene, enemy);
    stand(&mut scene, pawn);
    place(&mut scene, pawn, at);
    (scene, enemy)
}

/// Tick until `done`, at most `limit` ticks; whether it came.
fn tick_until(scene: &mut Scene, limit: usize, done: impl Fn(&Scene) -> bool) -> bool {
    (0..limit).any(|_| {
        scene.tick();
        done(scene)
    })
}

#[test]
fn a_target_overhead_leaves_the_stance_waiting_with_no_turn() {
    let (mut scene, enemy) = slam_scene("", OVERHEAD);
    let pawn = scene.pawn;
    for tick in 0..120 {
        scene.tick();
        assert!(!holds_turn(&scene, enemy), "tick {tick}: no turn");
        if tick > 1 {
            assert_eq!(scene.state(enemy), "overhead", "tick {tick}: it waits");
        }
    }
    // It drops beside the enemy.
    place(&mut scene, pawn, BESIDE);
    assert_eq!(scene.hits(120).len(), 1, "one swing");
}

#[test]
fn a_target_that_climbs_away_closes_the_row_until_the_release_begins() {
    let releasing = |enemy| move |scene: &Scene| scene.state(enemy).ends_with("slam_release");
    // Turn held, the release not begun.
    let (mut scene, enemy) = slam_scene("", BESIDE);
    let pawn = scene.pawn;
    assert!(tick_until(&mut scene, 30, |scene| holds_turn(scene, enemy)));
    assert!(!releasing(enemy)(&scene), "fixture: its release waits");
    place(&mut scene, pawn, OVERHEAD);
    let swung = swings(&mut scene, 120, |_, _| {});
    assert!(swung.is_empty(), "the row is closed: {swung:?}");

    // The release begun.
    let (mut scene, enemy) = slam_scene("", BESIDE);
    let pawn = scene.pawn;
    assert!(tick_until(&mut scene, 90, releasing(enemy)));
    place(&mut scene, pawn, OVERHEAD);
    assert_eq!(swings(&mut scene, 60, |_, _| {}).len(), 1, "it goes on");
    assert_eq!(health(&scene, pawn), 100.0, "and misses");
}

#[test]
fn a_strike_queues_from_its_queue_range_or_from_its_reach() {
    // The body's near side is 0.2 m nearer than its centre.
    for (more, distance, queues) in [
        ("", 2.19, true),
        ("", 2.21, false),
        ("queueRange: 4,", 4.19, true),
        ("queueRange: 4,", 4.21, false),
    ] {
        let (mut scene, enemy) = slam_scene(more, Vec3::new(distance, 0.0, -0.3));
        let took = tick_until(&mut scene, 60, |scene| holds_turn(scene, enemy));
        assert_eq!(took, queues, "`{more}` at {distance} m");
    }
}

#[test]
fn a_strike_stands_off_at_its_reach_and_never_inside_body_spacing() {
    let standoff = |attack: AttackParams| {
        let (mut scene, enemy) = jab_at_half(attack);
        scene.tick();
        let bound = scene.runtime.programs.get(enemy).unwrap();
        bound.standoff_distance(Some(&hit_jab()))
    };
    let reaching = |reach: f32| swinging(1000.0, claw(json!({ "reach": reach })));
    let held_at = |reach: f32, standoff: f32| AttackParams {
        standoff_distance: Some(standoff),
        ..reaching(reach)
    };
    assert_eq!(standoff(reaching(2.0)), 2.0, "its reach");
    assert_eq!(standoff(held_at(2.0, 1.5)), 1.5, "as authored");
    let nearest = standoff(reaching(0.1));
    assert!(nearest > 0.35, "the bodies do not overlap: {nearest}");
    assert_eq!(standoff(held_at(2.0, 0.1)), nearest);
}

#[test]
fn from_its_standoff_a_strike_lands_down_a_ramp_and_on_a_crouched_player() {
    // The enemy faces +x from x = 0; its reach and standoff are both 2 m.
    let tall = Hitbox {
        half_extents: Vec3::new(0.2, 0.9, 0.2),
        offset: Vec3::ZERO,
    };
    let crouched = Hitbox {
        half_extents: Vec3::new(0.2, 0.45, 0.2),
        offset: Vec3::Y * -0.45,
    };
    for (label, height, hitbox, lands) in [
        ("1.5 m down a ramp", -1.5, tall, true),
        ("half its height", 0.0, crouched, true),
        ("5 m up", 5.0, tall, false),
    ] {
        let clip = one_shot("attack_jab", 1.0, &[]);
        let attack = swinging(9000.0, claw(json!({})));
        let (mut scene, enemy) = swing_scene(clip, untimed(JAB), attack, vec![]);
        let pawn = scene.pawn;
        set_enemy_hitbox(&mut scene.reg, pawn, hitbox);
        place(&mut scene, pawn, Vec3::new(2.0, height, -0.3));
        let hits = scene.hits(30);
        assert_eq!(hits, if lands { vec![0] } else { vec![] }, "{label}");
        assert_eq!(
            scene.agent(enemy).destination,
            None,
            "{label}: it stood where it was"
        );
    }
}

#[test]
fn a_release_held_at_a_pane_at_its_moment_starts_the_cooldown_of_a_whiff() {
    let pane = SurfacedLevel::default()
        .with_box(
            Vec3::new(0.5, -3.0, -3.0),
            Vec3::new(0.52, 3.0, 3.0),
            glass(),
        )
        .build();
    let (mut scene, enemy) = slam_scene("", BESIDE);
    let pawn = scene.pawn;
    let mut released = false;
    for tick in 0..180 {
        tick_on(&mut scene, &pane, AiRun::Run, 0);
        let releasing = scene.state(enemy).ends_with("slam_release");
        if released && !releasing {
            let left = cooldown(&scene, enemy, "slam");
            assert!((left - 9000.0).abs() < 20.0, "tick {tick}: {left}");
            assert_eq!(health(&scene, pawn), 100.0);
            return;
        }
        released |= releasing;
    }
    panic!("fixture: the release plays out, released {released}");
}

// ---------------------------------------------------------------------------
// Walking to it
// ---------------------------------------------------------------------------

/// A floor to x = 10 and a 30 degree ramp up from there, or floor throughout.
struct Rise {
    slope_deg: f32,
}

impl Rise {
    const FOOT: f32 = 10.0;
    const LENGTH: u32 = 32;
    const WIDTH: u32 = 16;
    /// Down the middle of a row of nav tiles: the planner stops a route short
    /// of a slot beside a portal's end, off its ring.
    const LANE: f32 = 7.0;

    fn height(&self, x: f32) -> f32 {
        (x - Self::FOOT).max(0.0) * self.slope_deg.to_radians().tan()
    }

    /// Where a standing body's centre rests at `x`.
    fn rest(&self, x: f32) -> Vec3 {
        Vec3::new(x, self.height(x) + chaser_rest_y(), Self::LANE)
    }

    fn nav(&self) -> NavGraph {
        let mut section = crate::nav::arena_fixture::tile_grid_section(
            Self::LENGTH / 2,
            Self::WIDTH / 2,
            |_, _| true,
        );
        for region in &mut section.regions {
            region.floor_y_min = self.height(region.x0 as f32 + 0.5);
            region.floor_y_max = self.height(region.x1 as f32 - 0.5);
            if region.x0 as f32 >= Self::FOOT {
                region.slope_deg = self.slope_deg;
            }
        }
        for portal in &mut section.portals {
            portal.left[1] = self.height(portal.left[0]);
            portal.right[1] = self.height(portal.right[0]);
        }
        NavGraph::from_section(&section)
    }

    fn collision(&self) -> CollisionWorld {
        let points = [-1.0, Self::FOOT, Self::LENGTH as f32 + 1.0]
            .into_iter()
            .flat_map(|x| [-1.0, Self::WIDTH as f32 + 1.0].map(|z| Vec3::new(x, self.height(x), z)))
            .collect();
        CollisionWorld::from_triangles_for_test(
            points,
            vec![[0, 2, 3], [0, 3, 1], [2, 4, 5], [2, 5, 3]],
        )
    }
}

#[test]
fn a_chaser_settles_at_its_standoff_and_strikes_from_there_up_a_ramp_and_over_a_crouch() {
    let tall = Hitbox {
        half_extents: Vec3::new(0.2, 0.9, 0.2),
        offset: Vec3::ZERO,
    };
    let crouched = Hitbox {
        half_extents: Vec3::new(0.2, 0.45, 0.2),
        offset: Vec3::Y * -0.45,
    };
    for (label, slope_deg, hitbox) in [
        ("up a ramp", 30.0, tall),
        ("crouched", 0.0, crouched),
        ("crouched up a ramp", 30.0, crouched),
    ] {
        let rise = Rise { slope_deg };
        let (nav, world) = (rise.nav(), rise.collision());
        // An untimed attack fires once an entry, so it swings from two.
        let chase = || authored_state("walk", MotionVerb::ChaseTarget, Some(untimed(JAB)));
        let swap = |to| vec![edge(to, after_ms(450.0))];
        let graph = clip_graph(
            "chase",
            vec![("chase", chase()), ("again", chase())],
            vec![("chase", swap("again")), ("again", swap("chase"))],
            vec![(JAB, swinging(400.0, claw(json!({}))))],
        );
        let mut scene = Scene::new(vec![]);
        let enemy = scene.spawn(0, &graph, "chase");
        let pawn = scene.pawn;
        stand(&mut scene, enemy);
        set_enemy_hitbox(&mut scene.reg, pawn, hitbox);
        place(&mut scene, enemy, rise.rest(6.0));
        place(&mut scene, pawn, rise.rest(16.0));
        let at = |scene: &Scene| {
            scene
                .reg
                .get_component::<Transform>(enemy)
                .unwrap()
                .position
        };
        let (mut settled, mut landed) = (at(&scene), Vec::new());
        for tick in 0..600 {
            if tick == 480 {
                settled = at(&scene);
                heal(&mut scene, pawn);
            }
            let before = health(&scene, pawn);
            run_ai_tick_with_navigation_and_impact(
                &mut scene.reg,
                &mut scene.runtime,
                DT,
                AiTickInputs {
                    mover_nav: crate::nav::MoverNav::none(),
                    nav_graph: Some(&nav),
                    collision_world: Some(&world),
                    descriptors: &[],
                    descriptor_generation: 0,
                    factions: &FactionRegistry::default(),
                    faction_sentiment: &RefCell::new(FactionSentimentState::default()),
                    clips: Some(&scene.clips),
                    schedule: Default::default(),
                    cpu: None,
                },
                |_| {},
            );
            if tick >= 480 {
                let moved = at(&scene).distance(settled);
                assert!(moved < 0.05, "{label}: tick {tick} moved {moved} m");
                if health(&scene, pawn) < before {
                    landed.push(tick);
                }
            }
            agent_steering::tick(
                &mut scene.reg,
                &world,
                Some(&nav),
                postretro_collision::EnvironmentView::level_only(STEER_GRAVITY),
                DT,
            );
        }
        let apart = distance_xz(at(&scene), rise.rest(16.0));
        assert!(
            (1.7..=2.2).contains(&apart),
            "{label}: at its 2 m standoff, {apart} m"
        );
        assert!(landed.len() >= 4, "{label}: from there: {landed:?}");
    }
}
