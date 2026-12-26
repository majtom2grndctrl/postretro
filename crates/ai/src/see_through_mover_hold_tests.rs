// An NPC's attack at a gate or a glass door, on a level whose static surfaces
// are all opaque, so only the mover tells sight from shots.
// See: context/lib/entity_model.md §7c (Sight sees movers, What behavior sees)

use super::*;
use crate::collision::test_movers::surfaced_door_slab;

/// The mover twin of [`pane`]: shut, it fills what a pane at the same `x` does.
struct Doorway {
    level: CollisionWorld,
    door: [MoverCollider; 1],
    shut: DoorPoses,
    open: DoorPoses,
}

impl Doorway {
    fn new(x: f32, surface: TextureSurface) -> Self {
        let half = PANE_THICKNESS * 0.5;
        let at = |y| {
            DoorPoses::default().place(DOOR, Vec3::new(x + half, y, GUNNER_AT.z), Quat::IDENTITY)
        };
        Self {
            level: CollisionWorld::new(),
            door: [surfaced_door_slab(DOOR, half, 6.0, 2.0, surface)],
            shut: at(-2.0),
            open: at(20.0),
        }
    }

    fn poses(&self, open: bool) -> &DoorPoses {
        if open { &self.open } else { &self.shut }
    }

    fn tick(&self, scene: &mut Scene, open: bool) -> AiTickResult {
        tick_full(scene, &self.level, &self.door, self.poses(open), DT, |_| {})
    }

    /// Run `ticks` ticks of `enemy`, the door open ahead of tick `shuts_at`.
    fn run(&self, scene: &mut Scene, enemy: EntityId, ticks: usize, shuts_at: usize) -> Vec<Shot> {
        (0..ticks)
            .flat_map(|tick| {
                let result = self.tick(scene, tick < shuts_at);
                record(scene, enemy, tick, &result)
            })
            .collect()
    }
}

#[test]
fn a_gunner_fires_through_a_shut_gate_that_passes_shots() {
    let ticks = burst_ticks();
    for (label, surface) in [
        ("fence", fence()),
        ("glass passing shots", shot_through_glass()),
    ] {
        for x in [AT_THE_GUN, NEAR, FAR] {
            let gate = Doorway::new(x, surface);
            let mut scene = scene_at(burst_rifle(), FAR_PLAYER);
            let enemy = spawn_gunner(&mut scene, 0, &fire_graph(), "fire");
            let shots = gate.run(&mut scene, enemy, 30, 0);
            assert_eq!(ticks_of(&shots), ticks, "{label} at {x}: the whole burst");
            assert!(sees_its_target(&scene, enemy), "{label} at {x}");
            assert_eq!(held(&scene, enemy, 0), 0, "{label} at {x}: nothing is held");
            let world = CombinedCollisionWorld::new(
                &gate.level,
                &gate.door,
                gate.poses(false),
                MovingBody::Nobody,
            );
            assert!(
                health_past(scene, &world) < 100.0,
                "{label} at {x}: the burst lands beyond the gate"
            );
        }
    }
}

#[test]
fn a_shut_glass_door_holds_the_attack_counting_once_until_it_opens() {
    for x in [AT_THE_GUN, NEAR, FAR] {
        let door = Doorway::new(x, glass());
        let mut scene = scene_at(single_rifle(), FAR_PLAYER);
        let enemy = spawn_gunner(&mut scene, 0, &fire_graph(), "fire");
        for tick in 0..40 {
            let result = door.tick(&mut scene, false);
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
        let shots = door.tick(&mut scene, true).projectile_spawns.len();
        assert_eq!(shots, 1, "glass at {x}: the first open tick fires");
        assert_eq!((fired(&scene, enemy, 0), held(&scene, enemy, 0)), (1, 1));
    }
}

#[test]
fn a_contact_strike_across_a_shut_glass_door_follows_the_shot_rule() {
    for (label, action) in [
        ("no clip moment", act("aim", Some(untimed(JAB)))),
        ("clip-timed", act("strike", Some(timed(JAB, "kick")))),
    ] {
        let graph = clip_graph(
            "jab",
            vec![("jab", action)],
            vec![],
            vec![(JAB, contact_attack(0.0))],
        );
        for (surface, lands, holds) in [
            (glass(), false, 1),
            (shot_through_glass(), true, 0),
            (fence(), true, 0),
            (TextureSurface::Opaque, false, 0),
        ] {
            let door = Doorway::new(NEAR, surface);
            let mut scene = scene_at(single_rifle(), IN_REACH);
            let pawn = scene.pawn;
            let enemy = spawn_gunner(&mut scene, 0, &graph, "jab");
            let mut strikes = 0;
            for _ in 0..20 {
                let result = door.tick(&mut scene, false);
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
fn a_row_reads_the_target_visible_and_the_hold_past_a_shut_glass_door() {
    for (label, surface, expected) in [("glass", glass(), "settle"), ("fence", fence(), "peek")] {
        let door = Doorway::new(FAR, surface);
        let mut scene = scene_at(single_rifle(), FAR_PLAYER);
        let enemy = spawn_gunner(&mut scene, 0, &peek_graph(), "peek");
        door.tick(&mut scene, false);
        assert_eq!(scene.state(enemy), "peek", "{label}: held on its entry");
        door.tick(&mut scene, false);
        assert_eq!(
            scene.state(enemy),
            expected,
            "{label}: the next tick's rows"
        );
    }
}

#[test]
fn a_glass_door_shutting_mid_burst_flies_and_holds_what_an_opaque_door_does() {
    let ticks = burst_ticks();
    // Each tick's launches, and the counts and magazine it left.
    let trace = |door: Doorway, shuts_at: usize| {
        let mut scene = scene_at(burst_rifle(), FAR_PLAYER);
        let enemy = spawn_gunner(&mut scene, 0, &fire_graph(), "fire");
        (0..40)
            .map(|tick| {
                let result = door.tick(&mut scene, tick < shuts_at);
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
        for shuts_at in [ticks[0] + 1, ticks[1]] {
            let glazed = trace(Doorway::new(x, glass()), shuts_at);
            let opaque = trace(Doorway::new(x, TextureSurface::Opaque), shuts_at);
            for (tick, (glazed, opaque)) in glazed.iter().zip(&opaque).enumerate() {
                assert_eq!(glazed, opaque, "at {x} from {shuts_at}, tick {tick}");
            }
            let (_, held_last, fired_last, _) = opaque.last().unwrap();
            assert_eq!(
                (*held_last, *fired_last),
                (held_count, fired_count),
                "fixture: a burst flies on past the near distance and is held within it"
            );
        }
    }
}

#[test]
fn a_glass_door_shutting_takes_the_loss_grace_an_opaque_door_does() {
    const SHUTS_AT: usize = 10;
    let graph = fresh_dwell_graph();
    for x in [FAR, NEAR] {
        let shot_ticks = |surface| {
            let mut scene = scene_at(single_rifle(), FAR_PLAYER);
            let enemy = spawn_gunner(&mut scene, 0, &graph, "a");
            ticks_of(&Doorway::new(x, surface).run(&mut scene, enemy, 25, SHUTS_AT))
        };
        let behind_glass = shot_ticks(glass());
        assert_eq!(behind_glass, shot_ticks(TextureSurface::Opaque), "at {x}");
        let last = *behind_glass.last().expect("fixture: it fires while open");
        let grace_ends = SHUTS_AT + crate::perception::LOS_GRACE_TICKS as usize;
        assert!(
            last < grace_ends,
            "at {x}: nothing flies once the grace is spent: {behind_glass:?}"
        );
        assert!(
            shot_ticks(fence()).iter().any(|&tick| tick >= grace_ends),
            "at {x}: past a gate it fires on"
        );
    }
}
