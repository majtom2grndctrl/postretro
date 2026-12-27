// The lookup behind the sweep and splash against a walk of every hittable body,
// what it reads, what it costs, and bodies changed earlier in the tick.

use std::cell::Cell;

use postretro_entities::components::agent::AgentComponent;
use postretro_entities::registry::column_walks;
use proptest::prelude::*;

use super::*;
use crate::ai_host::AiTickResult;
use crate::alloc_probe::AllocSnapshot;
use crate::body_line::{BodyLine, npc_eye};
use crate::collision::SKIN_DISTANCE;
use crate::kinematic_mover::MoverTickStateTable;
use crate::nav::NavGraph;
use crate::scripting_systems::health::{shot_damage_eligible, splash_damage_eligible};
use crate::scripting_systems::hit_zones::{damageable_volume, for_each_hittable_candidate};
use crate::scripting_systems::hittable_lookup::tests::tested_by;
use crate::sim::allegiance::ShotAllegiance;
use crate::sim::body_spacing_tests::{MID, open_floor};
use crate::sim::determinism_tests::open_floor_nav_graph;
use crate::sim::splash::{closest_point_on_aabb, entities_in_sphere};
use crate::sim::strike_stage::{StrikeWielder, StrikeWorld, run_strike};
use crate::sim::tests::sim_command_at;
use crate::sim::{PostMovementCommand, simulate_tick};
use crate::weapon::execution::advance_weapon_activation;
use crate::weapon::melee::shape::StrikeShape;
use crate::weapon::melee::sweep::{AimRay, MAX_STRIKE_VICTIMS, sweep};
use postretro_scripting_core::reaction_dispatch::ProgressTracker;

const ZONED: &str = "mob";
const REACH: f32 = 2.5;

/// A seeded crowd and the shapes that query it.
struct Crowd {
    registry: EntityRegistry,
    zones: HitZoneStore,
    wielder: EntityId,
    bodies: Vec<EntityId>,
}

/// One change to a crowd: what it does, to which body, where, and how large.
type Change = (u8, prop::sample::Index, Vec3, f32);

fn change() -> impl Strategy<Value = Change> {
    let place = || -12.0f32..12.0;
    (
        0u8..6,
        any::<prop::sample::Index>(),
        (place(), -3.0f32..3.0, place()).prop_map(|(x, y, z)| Vec3::new(x, y, z)),
        0.05f32..6.0,
    )
}

impl Crowd {
    fn new() -> Self {
        let mut registry = EntityRegistry::new();
        let wielder = registry.spawn(Transform::default());
        registry.set_component(wielder, trigger_movement()).unwrap();
        registry.set_component(wielder, cube_health(0.4)).unwrap();
        Self {
            registry,
            zones: head_zone_store(ZONED, 0.5),
            wielder,
            bodies: Vec::new(),
        }
    }

    fn apply(&mut self, (kind, which, place, size): Change) {
        let registry = &mut self.registry;
        let picked = (!self.bodies.is_empty()).then(|| which.index(self.bodies.len()));
        match (kind, picked) {
            (0, Some(at)) => {
                registry.despawn(self.bodies.swap_remove(at)).unwrap();
            }
            (1, Some(at)) => move_to(registry, self.bodies[at], place),
            (2, Some(at)) => {
                let mut health = cube_health(size * 0.5);
                health.current = 0.0;
                registry.set_component(self.bodies[at], health).unwrap();
            }
            (3, Some(at)) => registry
                .set_component(self.bodies[at], MeshComponent::stateless(ZONED.into()))
                .unwrap(),
            (4, Some(at)) => {
                // It may have lost it already.
                let _ = registry.remove_component::<HealthComponent>(self.bodies[at]);
            }
            _ => self
                .bodies
                .push(spawn_cube(registry, place, size * size / 12.0)),
        }
        // A model that loads later re-shapes the bodies already wearing it.
        if kind == 3 && size > 5.0 {
            self.zones = head_zone_store(ZONED, size);
        }
    }

    fn shape(&self, yaw: f32) -> StrikeShape {
        StrikeShape {
            body: BodyLine::of(&self.registry, self.wielder, 0.0).unwrap(),
            yaw,
            arc_degrees: 200.0,
            reach: REACH,
        }
    }

    fn swept(&self, shape: StrikeShape) -> Vec<EntityId> {
        let world = CollisionWorld::new();
        sweep(
            &self.registry,
            &self.zones,
            &CombinedCollisionWorld::static_only(&world, MovingBody::Nobody),
            ShotAllegiance::unattributed(),
            0.0,
            self.wielder,
            shape,
            AimRay {
                origin: shape.body.eye,
                direction: Vec3::NEG_Z,
            },
            &[],
        )
        .into_iter()
        .map(|contact| contact.target)
        .collect()
    }

    /// The victims a walk of every hittable body finds, as the sweep orders them.
    fn walked_sweep(&self, shape: StrikeShape) -> Vec<EntityId> {
        let mut found = Vec::new();
        for_each_hittable_candidate(&self.registry, |id| {
            if id != self.wielder
                && shot_damage_eligible(&self.registry, id, false)
                && let Some(volume) = damageable_volume(&self.registry, &self.zones, id)
                && let Some((_, distance)) = shape.nearest_covered_point(volume)
            {
                found.push((distance, id));
            }
        });
        // Stable, so equal distances keep the walk's slot order.
        found.sort_by(|a, b| a.0.total_cmp(&b.0));
        found.truncate(MAX_STRIKE_VICTIMS);
        found.into_iter().map(|(_, id)| id).collect()
    }

    fn splashed(&self, center: Vec3, radius: f32) -> Vec<EntityId> {
        entities_in_sphere(
            &self.registry,
            &self.zones,
            center,
            radius,
            |_| false,
            None,
            center,
        )
        .into_iter()
        .map(|hit| hit.entity)
        .collect()
    }

    fn walked_splash(&self, center: Vec3, radius: f32) -> Vec<EntityId> {
        let mut found = Vec::new();
        for_each_hittable_candidate(&self.registry, |id| {
            if splash_damage_eligible(&self.registry, id)
                && let Some(volume) = damageable_volume(&self.registry, &self.zones, id)
                && center.distance(closest_point_on_aabb(center, volume)) <= radius
            {
                found.push(id);
            }
        });
        found
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 64, ..ProptestConfig::default() })]

    #[test]
    fn sweep_and_splash_find_what_a_walk_of_every_body_finds(
        seeded in prop::collection::vec(change(), 60..160),
        rounds in prop::collection::vec(prop::collection::vec(change(), 0..6), 1..12),
        yaw in -3.2f32..3.2,
        radius in 0.5f32..9.0,
    ) {
        let mut crowd = Crowd::new();
        for change in seeded {
            crowd.apply(change);
        }
        for round in rounds {
            // A blast wherever the round's first change was, else at the origin.
            let center = round.first().map_or(Vec3::ZERO, |change| change.2);
            for change in round {
                crowd.apply(change);
                let shape = crowd.shape(yaw);
                prop_assert_eq!(crowd.swept(shape), crowd.walked_sweep(shape));
            }
            prop_assert_eq!(
                crowd.splashed(center, radius),
                crowd.walked_splash(center, radius)
            );
        }
    }
}

/// Five hundred bodies on a grid four metres apart, and three within reach.
fn crowd_of_five_hundred() -> (Crowd, [EntityId; 3]) {
    let mut crowd = Crowd::new();
    for index in 0..497 {
        let (column, row) = ((index % 25) as f32 - 12.0, (index / 25) as f32 + 1.0);
        let place = Vec3::new(column * 4.0, 0.0, -row * 4.0);
        crowd
            .bodies
            .push(spawn_cube(&mut crowd.registry, place, 0.4));
    }
    let near =
        [-1.0, 0.0, 1.0].map(|x| spawn_cube(&mut crowd.registry, Vec3::new(x, 0.0, -1.5), 0.4));
    (crowd, near)
}

#[test]
fn a_sweep_among_five_hundred_bodies_tests_only_those_its_reach_can_touch() {
    let (crowd, near) = crowd_of_five_hundred();
    let shape = crowd.shape(0.0);
    column_walks::reset();
    let mut swept = Vec::new();
    let tested = tested_by(|| swept = crowd.swept(shape));
    assert_eq!(column_walks::count(), 0, "no walk of every body");
    swept.sort_by_key(|id| id.slot_index());
    assert_eq!(swept, near);
    // The largest body is a cube of 0.4 a side from its centre.
    let farthest = REACH + Vec3::splat(0.4).length();
    for id in &tested {
        let place = crowd.registry.get_component::<Transform>(*id).unwrap();
        let distance = shape.body.distance(place.position);
        assert!(distance <= farthest, "tested a body {distance} m away");
    }
    assert!(near.iter().all(|id| tested.contains(id)));
}

#[test]
fn a_sweep_that_reaches_nobody_allocates_nothing_while_the_crowd_moves() {
    let (mut crowd, near) = crowd_of_five_hundred();
    for body in near {
        crowd.registry.despawn(body).unwrap();
    }
    let shape = crowd.shape(0.0);
    assert!(crowd.swept(shape).is_empty());
    let world = CollisionWorld::new();
    let world = CombinedCollisionWorld::static_only(&world, MovingBody::Nobody);
    let probe = AllocSnapshot::arm();
    for step in 0..30 {
        for &body in &crowd.bodies {
            let place = crowd
                .registry
                .get_component::<Transform>(body)
                .unwrap()
                .position;
            move_to(&mut crowd.registry, body, place - Vec3::Z * 0.3);
        }
        let aim = AimRay {
            origin: shape.body.eye,
            direction: Vec3::NEG_Z,
        };
        let contacts = sweep(
            &crowd.registry,
            &crowd.zones,
            &world,
            ShotAllegiance::unattributed(),
            0.0,
            crowd.wielder,
            shape,
            aim,
            &[],
        );
        assert!(contacts.is_empty(), "step {step}");
    }
    assert_eq!(probe.allocs_since(), 0);
}

/// What another system does to the crowd earlier in the swing's own tick, and
/// whether the body it names is then hit.
type Meddle = fn(&mut EntityRegistry, EntityId) -> EntityId;

const MEDDLES: [(&str, Vec3, Meddle, bool); 5] = [
    (
        "steps into reach",
        FAR,
        |registry, body| {
            move_to(registry, body, AHEAD);
            body
        },
        true,
    ),
    (
        "steps out of reach",
        AHEAD,
        |registry, body| {
            move_to(registry, body, FAR);
            body
        },
        false,
    ),
    (
        "spawns in reach",
        FAR,
        |registry, _| spawn_cube(registry, AHEAD, 0.25),
        true,
    ),
    (
        "takes a dead body's slot, out of reach",
        AHEAD,
        |registry, body| {
            registry.despawn(body).unwrap();
            spawn_cube(registry, FAR, 0.25)
        },
        false,
    ),
    ("stands still", AHEAD, |_, body| body, true),
];

const FAR: Vec3 = Vec3::new(0.0, 0.0, -9.0);

/// One whole fixed tick of a host whose player swings. `early` runs with the
/// tick's AI, `late` after its movement.
fn host_tick(
    arena: &Arena,
    nav: Option<&NavGraph>,
    fire: bool,
    mut early: impl FnMut(&mut EntityRegistry),
    mut late: impl FnMut(&mut EntityRegistry),
) {
    let input_tick = arena.tick;
    simulate_tick(
        arena.registry.clone(),
        &arena.world,
        &arena.zones,
        nav,
        EnvironmentView::level_only(0.0),
        None,
        0.0,
        &mut ProgressTracker::new(),
        |registry, _, _, _| {
            early(registry);
            AiTickResult {
                events: Vec::new(),
                projectile_spawns: Vec::new(),
            }
        },
        &[],
        &mut MoverTickStateTable::default(),
        &[],
        &sim_command_at(input_tick, fire, false),
        |registry| {
            late(&mut registry.borrow_mut());
            PostMovementCommand {
                aim_origin: Vec3::Y * EYE_HEIGHT,
                aim_direction: Vec3::NEG_Z,
            }
        },
        1.0 / 60.0,
        None,
        |_| {},
    );
}

#[test]
fn a_host_players_swing_finds_bodies_as_they_stand_after_the_ticks_changes() {
    for (what, from, meddle, hit) in MEDDLES {
        for after_movement in [false, true] {
            let arena = Arena::new(&chop());
            arena
                .registry
                .borrow_mut()
                .mark_local_player_pawn(arena.pawn)
                .unwrap();
            let body = arena.body(from);
            let judged = Cell::new(body);
            let change = |now: bool, registry: &mut EntityRegistry| {
                if now {
                    judged.set(meddle(registry, body));
                }
            };
            host_tick(
                &arena,
                None,
                true,
                |registry| change(!after_movement, registry),
                |registry| change(after_movement, registry),
            );
            assert_eq!(
                arena.hurt(judged.get()),
                hit,
                "a body that {what}, after movement {after_movement}"
            );
        }
    }
}

#[test]
fn an_npcs_swing_finds_bodies_as_they_stand_after_the_ticks_changes() {
    const STATURE: f32 = 1.8;
    for (what, from, meddle, hit) in MEDDLES {
        let mut registry = EntityRegistry::new();
        // An NPC stands on its position and carries its weapon privately.
        let npc = registry.spawn(Transform {
            position: Vec3::Y * FEET,
            ..Transform::default()
        });
        registry.set_component(npc, idle_brain()).unwrap();
        let mut weapon = WeaponComponent::from_descriptor(&chop());
        let body = spawn_cube(&mut registry, from, 0.25);
        let zones = HitZoneStore::new();
        let world = CollisionWorld::new();
        let world = CombinedCollisionWorld::static_only(&world, MovingBody::Nobody);
        // Whatever ran earlier in the tick swept the body where it stood.
        crate::scripting_systems::hittable_lookup::for_each_hittable_near(
            &registry,
            &zones,
            from - 1.0,
            from + 1.0,
            |_, _| {},
        );
        let advance = advance_weapon_activation(
            &mut weapon,
            ActivationCommand {
                quick: Default::default(),
                tick: START,
                pawn: npc.to_raw(),
                real_command: true,
                input: ActivationInput {
                    initiation: Some(ActivationToken {
                        start_tick: START,
                        lane: ActivationLane::Primary,
                    }),
                    strike: DeclaredStrike {
                        speed_thousandths: 1_000,
                        index: 0,
                    },
                    ..Default::default()
                },
                controller_starts: false,
                primary: RELEASED,
                secondary: RELEASED,
            },
            0.0,
            false,
            true,
        );
        let open = advance.open_strike.expect("the window opens at once");
        let judged = meddle(&mut registry, body);

        let line = BodyLine::of(&registry, npc, STATURE).unwrap();
        assert_eq!(line.eye, npc_eye(&registry, npc, line.feet, STATURE));
        let wielder = StrikeWielder {
            entity: npc,
            body: line,
            yaw: 0.0,
            aim: AimRay {
                origin: line.eye,
                direction: Vec3::NEG_Z,
            },
        };
        let mut settled = 0;
        let cue = run_strike(
            &mut registry,
            StrikeWorld {
                collision: &world,
                hit_zones: &zones,
                friendly_fire: LiveFriendlyFire::engine_defaults(),
                anim_time: 0.0,
            },
            &wielder,
            npc,
            &mut weapon,
            open.clone(),
            &mut |_| settled += 1,
        );
        assert_eq!(
            health(&registry, judged) < HEALTH,
            hit,
            "a body that {what}"
        );
        assert_eq!((settled, cue.is_some()), (usize::from(hit), hit), "{what}");
        assert_eq!(weapon.struck.bodies().contains(&judged), hit, "{what}");
        // A second tick of the same strike has nobody new to hit.
        let world = StrikeWorld {
            collision: &world,
            hit_zones: &zones,
            friendly_fire: LiveFriendlyFire::engine_defaults(),
            anim_time: 0.0,
        };
        let again = run_strike(
            &mut registry,
            world,
            &wielder,
            npc,
            &mut weapon,
            open,
            &mut |_| {},
        );
        assert!(again.is_none(), "{what}");
    }
}

/// Walk an NPC from `from` toward `to`, metres ahead of a player that swings
/// on the `swing_on`th tick; how far ahead it stood after each tick, and
/// whether the swing hurt it.
fn walk_past_a_swing(from: f32, to: f32, swing_on: usize) -> (Vec<f32>, bool) {
    const TICKS: usize = 40;
    let mut arena = Arena::new(&chop());
    arena.world = open_floor();
    let stand = Vec3::new(MID.x, SKIN_DISTANCE - FEET, MID.y);
    let ahead = |metres: f32| Vec3::new(MID.x, 0.9 + SKIN_DISTANCE, MID.y - metres);
    arena.move_to(arena.pawn, stand);
    let npc = arena.body(ahead(from));
    {
        let mut registry = arena.registry.borrow_mut();
        registry.mark_local_player_pawn(arena.pawn).unwrap();
        registry
            .remove_component::<PlayerMovementComponent>(npc)
            .unwrap();
        registry
            .set_component(npc, AgentComponent::new(0.35, 1.8, 0.4, 3.5))
            .unwrap();
    }
    let nav = open_floor_nav_graph();
    let mut stood = Vec::new();
    for tick in 0..TICKS {
        host_tick(
            &arena,
            Some(&nav),
            tick == swing_on,
            |registry| {
                crate::agent_steering::set_destination(registry, npc, ahead(to));
            },
            |_| {},
        );
        arena.tick += 1;
        let registry = arena.registry.borrow();
        let place = registry.get_component::<Transform>(npc).unwrap().position;
        stood.push(stand.z - place.z);
    }
    (stood, arena.hurt(npc))
}

#[test]
fn a_swing_reaches_an_npc_where_steering_left_it_this_tick() {
    // The near face of a quarter metre body enters two metres' reach here.
    const EDGE: f32 = 2.25;
    let never = usize::MAX;
    let (approach, _) = walk_past_a_swing(3.0, 1.2, never);
    let enters = approach.iter().position(|&at| at <= EDGE).unwrap();
    assert!(enters > 0 && approach[enters - 1] > EDGE, "{approach:?}");
    assert!(walk_past_a_swing(3.0, 1.2, enters).1, "in on this tick");
    assert!(!walk_past_a_swing(3.0, 1.2, enters - 1).1, "a tick short");

    let (retreat, _) = walk_past_a_swing(1.8, 5.0, never);
    let leaves = retreat.iter().position(|&at| at > EDGE).unwrap();
    assert!(!walk_past_a_swing(1.8, 5.0, leaves).1, "out on this tick");
    assert!(walk_past_a_swing(1.8, 5.0, leaves - 1).1, "a tick before");
}
