// Players and NPCs keep a minimum distance through the authoritative fixed tick:
// pressing, shoving, overlapping spawns, ledges, and who takes up space.
// See: context/lib/movement.md §6 (Body spacing)

use glam::Vec2;
use postretro_ai::AiRuntime;
use postretro_entities::components::health::{HealthComponent, Hitbox};
use postretro_entities::{HealthDescriptor, Transform};
use postretro_foundation::{DashParams, LifeStateProfile, enter_life_state};

use super::determinism_tests::{open_floor_nav_graph, spawn_attacker_at_standoff};
use super::tests::{remote_command, sim_command, trigger_movement, zero_movement};
use super::*;
use crate::ai_host::AiTickResult;
use crate::collision::SKIN_DISTANCE;
use crate::movement::body_spacing::{BodySize, min_body_distance};
use crate::scripting_systems::hit_zones::HitZoneStore;

const DT: f32 = 1.0 / 60.0;
const PLAYER_RADIUS: f32 = 0.2;
const NPC_RADIUS: f32 = 0.35;
/// Deepest a sustained press stands inside the distance, metres, with a millimetre
/// for rounding. The engine crate checks these depths against the band where a
/// mesh dissolves near the camera.
const NPC_PRESS_DEPTH: f32 = 0.05 + 0.001;
const TEAMMATE_PRESS_DEPTH: f32 = 0.1 + 0.001;
/// Centre of every scene, well inside the 64 m nav graph.
pub(super) const MID: Vec2 = Vec2::new(32.0, 32.0);

/// Quads over the floor plane, each with the winding that faces the scene.
#[derive(Default)]
struct Scene {
    points: Vec<Vec3>,
    triangles: Vec<[u32; 3]>,
}

impl Scene {
    fn quad(mut self, corners: [Vec3; 4], facing: Vec3) -> Self {
        let base = self.points.len() as u32;
        let flipped = (corners[1] - corners[0])
            .cross(corners[2] - corners[0])
            .dot(facing)
            < 0.0;
        self.points.extend(corners);
        self.triangles.extend(if flipped {
            [[base, base + 2, base + 1], [base, base + 3, base + 2]]
        } else {
            [[base, base + 1, base + 2], [base, base + 2, base + 3]]
        });
        self
    }

    fn floor(self, x: (f32, f32), y: f32) -> Self {
        self.quad(
            [
                Vec3::new(x.0, y, -500.0),
                Vec3::new(x.1, y, -500.0),
                Vec3::new(x.1, y, 500.0),
                Vec3::new(x.0, y, 500.0),
            ],
            Vec3::Y,
        )
    }

    /// A wall across +X at `x`, facing back toward the scene.
    fn wall_x(self, x: f32) -> Self {
        self.quad(
            [
                Vec3::new(x, -5.0, -500.0),
                Vec3::new(x, 5.0, -500.0),
                Vec3::new(x, 5.0, 500.0),
                Vec3::new(x, -5.0, 500.0),
            ],
            Vec3::NEG_X,
        )
    }

    /// A wall across +Z at `z`, facing back toward the scene.
    fn wall_z(self, z: f32) -> Self {
        self.quad(
            [
                Vec3::new(-500.0, -5.0, z),
                Vec3::new(500.0, -5.0, z),
                Vec3::new(500.0, 5.0, z),
                Vec3::new(-500.0, 5.0, z),
            ],
            Vec3::NEG_Z,
        )
    }

    fn build(self) -> CollisionWorld {
        CollisionWorld::from_triangles_for_test(self.points, self.triangles)
    }
}

pub(super) fn open_floor() -> CollisionWorld {
    Scene::default().floor((-500.0, 500.0), 0.0).build()
}

fn walk(x: f32, z: f32) -> MovementInput {
    // Yaw 0 looks along -Z.
    MovementInput {
        wish_dir: Vec2::new(x, -z),
        ..zero_movement()
    }
}

fn full_health() -> HealthComponent {
    HealthComponent::from_descriptor(&HealthDescriptor {
        max: 100.0,
        hitbox: None,
        zone_multipliers: Default::default(),
        ..Default::default()
    })
}

/// The host seam over one world: a local pawn, remote pawns stepped in the
/// earlier call, and NPCs.
struct Rig {
    registry: Rc<RefCell<EntityRegistry>>,
    world: CollisionWorld,
    nav: NavGraph,
    movers: MoverTickStateTable,
    hit_zones: HitZoneStore,
    progress: ProgressTracker,
    /// NPCs told each tick to walk to this pawn's own position.
    chase: Option<EntityId>,
}

impl Rig {
    fn new(world: CollisionWorld) -> Self {
        Self {
            registry: Rc::new(RefCell::new(EntityRegistry::new())),
            world,
            nav: open_floor_nav_graph(),
            movers: MoverTickStateTable::default(),
            hit_zones: HitZoneStore::new(),
            progress: ProgressTracker::new(),
            chase: None,
        }
    }

    /// A pawn at `at`, metres from the scene's middle. The first one is local.
    fn player(&mut self, x: f32, z: f32) -> EntityId {
        let mut movement = trigger_movement();
        movement.capsule.radius = PLAYER_RADIUS;
        movement.dash = Some(DashParams {
            boost_speed: 24.0.into(),
            momentum_retention: 0.0.into(),
            steer_control: 0.0.into(),
            dash_drag: 0.0.into(),
            cooldown_ms: 500.0.into(),
            air_dashes: 0,
            preserve_vertical: false.into(),
        });
        let mut registry = self.registry.borrow_mut();
        let first = registry.local_player_movement_pawn().is_none();
        let id = registry.spawn(Transform {
            position: Vec3::new(MID.x + x, 1.0 + SKIN_DISTANCE, MID.y + z),
            ..Transform::default()
        });
        registry.set_component(id, movement).unwrap();
        registry.set_component(id, full_health()).unwrap();
        if first {
            registry.mark_local_player_pawn(id).unwrap();
        }
        id
    }

    fn npc(&mut self, x: f32, z: f32) -> EntityId {
        let mut registry = self.registry.borrow_mut();
        let id = registry.spawn(Transform {
            position: Vec3::new(MID.x + x, 0.9 + SKIN_DISTANCE, MID.y + z),
            ..Transform::default()
        });
        registry
            .set_component(id, AgentComponent::new(NPC_RADIUS, 1.8, 0.4, 3.5))
            .unwrap();
        registry.set_component(id, full_health()).unwrap();
        id
    }

    fn set_health(&self, id: EntityId, current: f32) {
        let mut health = full_health();
        health.current = current;
        self.registry
            .borrow_mut()
            .set_component(id, health)
            .unwrap();
    }

    fn tick(&mut self, inputs: &[(EntityId, MovementInput)]) {
        let chase = self.chase;
        self.tick_with(inputs, move |registry, _, _, _| -> AiTickResult {
            if let Some(goal) = chase.and_then(|id| position_in(registry, id)) {
                let npcs: Vec<EntityId> = registry
                    .iter_with_kind(postretro_entities::ComponentKind::Agent)
                    .map(|(id, _)| id)
                    .collect();
                for npc in npcs {
                    crate::agent_steering::set_destination(registry, npc, goal);
                }
            }
            (Vec::new(), Vec::new()).into()
        });
    }

    fn tick_with<R: Into<AiTickResult>>(
        &mut self,
        inputs: &[(EntityId, MovementInput)],
        run_ai: impl FnMut(&mut EntityRegistry, f32, AiStep<'_>, &mut SimAiHost<'_>) -> R,
    ) {
        let local = self.registry.borrow().local_player_movement_pawn();
        let mut command = sim_command(false, false);
        let mut remote = Vec::new();
        let pawns: Vec<EntityId> = self
            .registry
            .borrow()
            .iter_with_kind(postretro_entities::ComponentKind::PlayerMovement)
            .map(|(id, _)| id)
            .collect();
        for id in pawns {
            let input = inputs
                .iter()
                .find(|(pawn, _)| *pawn == id)
                .map_or_else(zero_movement, |(_, input)| input.clone());
            if Some(id) == local {
                command.movement = input;
            } else {
                let mut step = remote_command(id, None, id.to_raw(), 0, false, false);
                step.command.movement = input;
                remote.push(step);
            }
        }
        simulate_tick(
            self.registry.clone(),
            &self.world,
            &self.hit_zones,
            Some(&self.nav),
            EnvironmentView::level_only(-20.0),
            None,
            0.0,
            &mut self.progress,
            run_ai,
            &[],
            &mut self.movers,
            &remote,
            &command,
            |_| PostMovementCommand {
                aim_origin: Vec3::ZERO,
                aim_direction: Vec3::NEG_Z,
            },
            DT,
            None,
            |_| {},
        );
        self.assert_clear_of_walls();
    }

    fn run(&mut self, ticks: u32, inputs: &[(EntityId, MovementInput)]) {
        for _ in 0..ticks {
            self.tick(inputs);
        }
    }

    /// Walk `mover` straight at `other`, re-aiming each tick: anyone walking into
    /// a held body off its centre line slips round it, as round a pillar.
    fn run_toward(&mut self, ticks: u32, mover: EntityId, other: EntityId) {
        for _ in 0..ticks {
            let toward = flat(self.at(other) - self.at(mover)).normalize();
            self.tick(&[(mover, walk(toward.x, toward.y))]);
        }
    }

    /// The overlap invariant of `movement.md` §1, for every body, every tick.
    fn assert_clear_of_walls(&self) {
        let registry = self.registry.borrow();
        for (id, _) in registry.iter_with_kind(postretro_entities::ComponentKind::Transform) {
            let Some(body) = crate::body_spacing::spaced_body(&registry, id) else {
                continue;
            };
            let radius = body.size.radius;
            let capsule =
                crate::collision::CollisionCapsule::new(radius, body.half_extent - radius);
            assert!(
                !self
                    .world
                    .walls(crate::collision::MovingBody::Player)
                    .overlaps(body.centre, capsule),
                "{id:?} is embedded at {:?}",
                body.centre
            );
        }
    }

    fn at(&self, id: EntityId) -> Vec3 {
        position_in(&self.registry.borrow(), id).unwrap()
    }

    fn distance(&self, a: EntityId, b: EntityId) -> f32 {
        flat(self.at(a) - self.at(b)).length()
    }
}

fn position_in(registry: &EntityRegistry, id: EntityId) -> Option<Vec3> {
    registry
        .get_component::<Transform>(id)
        .ok()
        .map(|transform| transform.position)
}

fn flat(v: Vec3) -> Vec2 {
    Vec2::new(v.x, v.z)
}

fn npc_distance() -> f32 {
    min_body_distance(BodySize::player(PLAYER_RADIUS), BodySize::npc(NPC_RADIUS))
}

fn teammate_distance() -> f32 {
    min_body_distance(
        BodySize::player(PLAYER_RADIUS),
        BodySize::player(PLAYER_RADIUS),
    )
}

/// An enemy that leans past its capsule keeps players off by its authored reach,
/// both when a player walks into it and when it walks up to one. Its collision
/// capsule stays the navigation agent's.
#[test]
fn an_authored_spacing_radius_sets_the_distance_and_no_collision_size() {
    const REACH: f32 = 0.75;
    let author = |rig: &Rig, npc: EntityId, reach: f32| {
        let mut registry = rig.registry.borrow_mut();
        let mut agent = registry
            .get_component::<AgentComponent>(npc)
            .unwrap()
            .clone();
        agent.authored_spacing_radius = Some(reach);
        assert_eq!(agent.radius, NPC_RADIUS);
        registry.set_component(npc, agent).unwrap();
    };
    let distance = min_body_distance(
        BodySize::player(PLAYER_RADIUS),
        BodySize::npc(NPC_RADIUS).reaching(Some(REACH)),
    );
    assert!((distance - 1.05).abs() < 1.0e-6);

    let mut rig = Rig::new(open_floor());
    let player = rig.player(-3.0, 0.0);
    let npc = rig.npc(0.0, 0.0);
    author(&rig, npc, REACH);
    rig.run(120, &[(player, walk(1.0, 0.0))]);
    let pressed = rig.distance(player, npc);
    assert!(
        (distance - NPC_PRESS_DEPTH..=distance).contains(&pressed),
        "pressed to {pressed} m"
    );
    // It gives way to the press at its own distance.
    let before = rig.at(npc).x;
    rig.run(60, &[(player, walk(1.0, 0.0))]);
    let speed = (rig.at(npc).x - before) / (60.0 * DT);
    assert!((0.8..=1.2).contains(&speed), "NPC at {speed} m/s");

    let mut rig = Rig::new(open_floor());
    let player = rig.player(0.0, 0.0);
    let npc = rig.npc(-3.0, 0.0);
    author(&rig, npc, REACH);
    rig.chase = Some(player);
    let stood = rig.at(player);
    rig.run(240, &[]);
    let chased = rig.distance(player, npc);
    assert!(
        (distance - 1.0e-3..distance + 0.1).contains(&chased),
        "chased to {chased} m"
    );
    assert!(flat(rig.at(player) - stood).length() < 1.0e-3);

    // Never less than the capsule.
    author(&rig, npc, 0.1);
    let registry = rig.registry.borrow();
    let body = crate::body_spacing::spaced_body(&registry, npc).unwrap();
    assert_eq!(body.size, BodySize::npc(NPC_RADIUS));
}

/// Teammates may come in different sizes: whoever walks, the longer reach of the
/// two sets the distance, and neither reach changes how near an NPC comes.
#[test]
fn teammates_of_different_sizes_keep_the_longer_reach_apart() {
    let author = |rig: &Rig, player: EntityId, reach: f32| {
        let mut registry = rig.registry.borrow_mut();
        let mut movement = registry
            .get_component::<PlayerMovementComponent>(player)
            .unwrap()
            .clone();
        movement.spacing_radius = Some(reach);
        registry.set_component(player, movement).unwrap();
    };
    // Equal, then a large walker, then a large teammate.
    for (walker_reach, still_reach, expected) in
        [(0.45, 0.45, 0.75), (0.9, 0.45, 1.2), (0.45, 0.9, 1.2)]
    {
        let mut rig = Rig::new(open_floor());
        let walker = rig.player(-3.0, 0.0);
        let still = rig.player(0.0, 0.0);
        author(&rig, walker, walker_reach);
        author(&rig, still, still_reach);
        rig.run(120, &[(walker, walk(1.0, 0.0))]);
        let pressed = rig.distance(walker, still);
        assert!(
            (expected - TEAMMATE_PRESS_DEPTH..=expected).contains(&pressed),
            "{walker_reach} m against {still_reach} m: {pressed} m"
        );
    }

    let mut rig = Rig::new(open_floor());
    let player = rig.player(0.0, 0.0);
    let npc = rig.npc(-3.0, 0.0);
    author(&rig, player, 0.9);
    rig.chase = Some(player);
    rig.run(240, &[]);
    let chased = rig.distance(player, npc);
    assert!(
        (npc_distance() - 1.0e-3..npc_distance() + 0.1).contains(&chased),
        "chased to {chased} m"
    );
}

// B1. The press itself reaches a little way in, which is what moves the NPC.
#[test]
fn a_player_moving_at_an_npc_stops_at_its_distance_at_any_speed() {
    let toward = walk(1.0, 0.0);
    let gaits = [
        ("walk", toward.clone()),
        (
            "sprint",
            MovementInput {
                running: true,
                ..toward.clone()
            },
        ),
        (
            "dash",
            MovementInput {
                running: true,
                dash_pressed: true,
                ..toward
            },
        ),
    ];
    for (gait, input) in gaits {
        let mut rig = Rig::new(open_floor());
        let player = rig.player(-3.0, 0.0);
        let npc = rig.npc(0.0, 0.0);
        rig.run(10, &[]);
        let mut nearest = f32::INFINITY;
        for _ in 0..120 {
            rig.tick(&[(player, input.clone())]);
            nearest = nearest.min(rig.distance(player, npc));
            assert!(rig.at(player).x < rig.at(npc).x, "{gait}: passed through");
        }
        assert!(
            nearest >= npc_distance() - NPC_PRESS_DEPTH,
            "{gait}: came within {nearest} m"
        );
        assert!(nearest <= npc_distance(), "{gait}: never reached the NPC");
    }
}

#[test]
fn a_player_walks_past_just_outside_the_distance_unimpeded() {
    let run = |npc_present: bool| {
        let mut rig = Rig::new(open_floor());
        let player = rig.player(-3.0, 0.0);
        if npc_present {
            rig.npc(0.0, npc_distance() + 0.01);
        }
        rig.run(10, &[]);
        rig.run(90, &[(player, walk(1.0, 0.0))]);
        rig.at(player)
    };
    assert_eq!(run(true), run(false));
}

// B2.
#[test]
fn an_npc_chasing_a_still_player_stops_at_the_distance_and_moves_nobody() {
    let mut rig = Rig::new(open_floor());
    let player = rig.player(0.0, 0.0);
    let npc = rig.npc(-4.0, 0.3);
    rig.run(10, &[]);
    let stood = rig.at(player);
    rig.chase = Some(player);
    for _ in 0..180 {
        rig.tick(&[]);
        assert_eq!(rig.at(player), stood, "the NPC moved the player");
        assert!(rig.distance(player, npc) >= npc_distance() - 1.0e-3);
    }
    assert!(rig.distance(player, npc) < npc_distance() + 0.05);

    // Standing there is waiting, not a wedge: stuck recovery would walk it round.
    let waited = rig.at(npc);
    for _ in 0..180 {
        rig.tick(&[]);
        let drift = flat(rig.at(npc) - waited).length();
        assert!(drift < 0.02, "the waiting NPC wandered {drift} m");
    }
}

// B2. A player in the way of somewhere else is an obstacle, not the goal.
#[test]
fn an_npc_goes_round_a_player_standing_in_its_way() {
    let mut rig = Rig::new(open_floor());
    let player = rig.player(0.0, 0.0);
    let npc = rig.npc(-3.0, 0.0);
    let goal = rig.at(player) + Vec3::X * 4.0;
    rig.run(10, &[]);
    crate::agent_steering::set_destination(&mut rig.registry.borrow_mut(), npc, goal);
    rig.run(360, &[]);
    let left = flat(rig.at(npc) - goal).length();
    assert!(left < 1.0, "stopped {left} m short");
}

// B3, in both step orders: either pawn may be the local one, stepped last.
#[test]
fn a_teammate_gives_way_alike_whichever_pawn_is_local() {
    let run = |shover_is_local: bool| {
        let mut rig = Rig::new(open_floor());
        let (shover, still) = if shover_is_local {
            let shover = rig.player(-1.5, 0.0);
            (shover, rig.player(0.0, 0.0))
        } else {
            let still = rig.player(0.0, 0.0);
            (rig.player(-1.5, 0.0), still)
        };
        rig.run(10, &[]);
        let mut track = Vec::new();
        for _ in 0..150 {
            rig.tick(&[(shover, walk(1.0, 0.0))]);
            track.push((rig.at(shover), rig.at(still)));
        }
        track
    };
    let local = run(true);
    let remote = run(false);
    for ((a, b), (c, d)) in local.iter().zip(&remote) {
        assert!(a.distance(*c) < 1.0e-4 && b.distance(*d) < 1.0e-4);
    }
    let settled = &local[90..];
    let speed = (settled[59].1.x - settled[0].1.x) / (59.0 * DT);
    assert!((1.2..=1.8).contains(&speed), "shoved at {speed} m/s");
}

#[test]
fn a_pushed_npc_gives_way_slowly_and_smoothly() {
    let mut rig = Rig::new(open_floor());
    let player = rig.player(-1.5, 0.0);
    let npc = rig.npc(0.0, 0.0);
    rig.run(10, &[]);
    rig.run(90, &[(player, walk(1.0, 0.0))]);
    let mut last = (rig.at(player).x, rig.at(npc).x);
    let mut speeds = Vec::new();
    for _ in 0..60 {
        rig.tick(&[(player, walk(1.0, 0.0))]);
        let now = (rig.at(player).x, rig.at(npc).x);
        speeds.push(((now.0 - last.0) / DT, (now.1 - last.1) / DT));
        last = now;
    }
    for (player, npc) in &speeds {
        assert!((0.8..=1.2).contains(npc), "NPC at {npc} m/s");
        assert!((player - npc).abs() < 0.05, "{player} against {npc} m/s");
        assert!((npc - speeds[0].1).abs() < 0.05, "the push pulses");
    }
}

// B3. Back to a wall, nobody gives way.
#[test]
fn a_body_against_a_wall_holds_at_the_press_depth() {
    let wall = || {
        Scene::default()
            .floor((-500.0, 500.0), 0.0)
            .wall_x(MID.x + 0.5)
            .build()
    };
    let mut rig = Rig::new(wall());
    let player = rig.player(-2.0, 0.0);
    let npc = rig.npc(0.0, 0.0);
    let mut mates = Rig::new(wall());
    let shover = mates.player(-2.0, 0.0);
    let still = mates.player(0.0, 0.0);
    for (rig, mover, other, deepest) in [
        (&mut rig, player, npc, npc_distance() - NPC_PRESS_DEPTH),
        (
            &mut mates,
            shover,
            still,
            teammate_distance() - TEAMMATE_PRESS_DEPTH,
        ),
    ] {
        let mut nearest = f32::INFINITY;
        for _ in 0..240 {
            rig.tick(&[(mover, walk(1.0, 0.0))]);
            nearest = nearest.min(rig.distance(mover, other));
        }
        assert!(nearest >= deepest, "sank to {nearest} m");
        let settled = rig.at(mover);
        rig.run(30, &[(mover, walk(1.0, 0.0))]);
        assert!(rig.at(mover).distance(settled) < 0.01, "still advancing");
    }
}

// The deepest two players get: both pressing.
#[test]
fn players_pressing_into_each_other_sink_no_deeper_than_one_pressing() {
    for running in [false, true] {
        let mut rig = Rig::new(open_floor());
        let left = rig.player(-2.0, 0.0);
        let right = rig.player(2.0, 0.0);
        let gait = |x| MovementInput {
            running,
            dash_pressed: running,
            ..walk(x, 0.0)
        };
        let mut nearest = f32::INFINITY;
        for _ in 0..180 {
            rig.tick(&[(left, gait(1.0)), (right, gait(-1.0))]);
            nearest = nearest.min(rig.distance(left, right));
        }
        assert!(
            nearest >= teammate_distance() - TEAMMATE_PRESS_DEPTH,
            "met {nearest} m apart"
        );
    }
}

// B3. A drop of more than a step, one metre past where the still body stands.
#[test]
fn nobody_is_shoved_off_a_ledge() {
    let ledge = || {
        Scene::default()
            .floor((-500.0, MID.x + 1.0), 0.0)
            .floor((MID.x + 1.0, 500.0), -4.0)
            .build()
    };
    for still_is_npc in [true, false] {
        let mut rig = Rig::new(ledge());
        let shover = rig.player(-1.5, 0.0);
        let still = if still_is_npc {
            rig.npc(0.0, 0.0)
        } else {
            rig.player(0.0, 0.0)
        };
        rig.run_toward(360, shover, still);
        assert!(rig.at(still).y > 0.8, "fell to {:?}", rig.at(still));
        assert!(rig.at(still).x > MID.x + 0.7, "held short of the edge");
        let held = (rig.at(shover), rig.at(still));
        rig.run_toward(60, shover, still);
        let moved = rig.at(shover).distance(held.0) + rig.at(still).distance(held.1);
        assert!(moved < 0.02, "still moving, by {moved} m");
    }
}

#[test]
fn a_teammate_shoved_at_an_angle_slides_along_the_ledge() {
    let mut rig = Rig::new(
        Scene::default()
            .floor((-500.0, MID.x + 0.5), 0.0)
            .floor((MID.x + 0.5, 500.0), -4.0)
            .build(),
    );
    let shover = rig.player(-0.8, -1.0);
    let still = rig.player(0.2, 0.0);
    rig.run(10, &[]);
    let start = rig.at(still);
    rig.run_toward(120, shover, still);
    let end = rig.at(still);
    assert!(end.y > 0.9, "fell to {end:?}");
    assert!(end.z - start.z > 0.5, "slid only {:?}", end - start);
}

// B4. Every tick of this also checks the static overlap invariant.
#[test]
fn bodies_on_one_spot_part_on_open_floor_and_in_a_corner() {
    let corner = || {
        Scene::default()
            .floor((-500.0, 500.0), 0.0)
            .wall_x(MID.x + NPC_RADIUS + 0.03)
            .wall_z(MID.y + NPC_RADIUS + 0.03)
            .build()
    };
    for (place, world) in [
        ("open", open_floor as fn() -> CollisionWorld),
        ("corner", corner),
    ] {
        let mut mates = Rig::new(world());
        let (a, b) = (mates.player(0.0, 0.0), mates.player(0.0, 0.0));
        let mut mixed = Rig::new(world());
        let (player, npc) = (mixed.player(0.0, 0.0), mixed.npc(0.0, 0.0));
        for (rig, a, b, rest) in [
            (&mut mates, a, b, teammate_distance()),
            (&mut mixed, player, npc, npc_distance()),
        ] {
            let mut last = (rig.at(a), rig.at(b));
            for _ in 0..60 {
                rig.tick(&[]);
                let now = (rig.at(a), rig.at(b));
                let jump = now.0.distance(last.0).max(now.1.distance(last.1));
                assert!(jump < 0.1, "{place}: jumped {jump} m in a tick");
                last = now;
            }
            let apart = rig.distance(a, b);
            assert!(apart > rest - 0.01, "{place}: still {apart} m apart");
        }
    }
}

// B5. Each body stands square in the walker's way.
#[test]
fn bodies_that_take_up_no_space_leave_a_walk_untouched() {
    type Place = fn(&mut Rig);
    const UPPER_FLOOR: f32 = 3.0;
    let run = |place: Place| {
        let mut rig = Rig::new(
            Scene::default()
                .floor((-500.0, 500.0), 0.0)
                .floor((-500.0, 500.0), UPPER_FLOOR)
                .build(),
        );
        let player = rig.player(-1.5, 0.0);
        place(&mut rig);
        rig.run(60, &[(player, walk(1.0, 0.0))]);
        rig.at(player)
    };
    let alone = run(|_| {});
    let cases: [(&str, Place); 4] = [
        ("a corpse", |rig| {
            let npc = rig.npc(0.0, 0.0);
            rig.set_health(npc, 0.0);
        }),
        ("a downed teammate", |rig| {
            let mate = rig.player(0.0, 0.0);
            let mut registry = rig.registry.borrow_mut();
            let mut movement = registry
                .get_component::<PlayerMovementComponent>(mate)
                .unwrap()
                .clone();
            let down = LifeStateProfile {
                occupancy: false,
                ..Default::default()
            };
            enter_life_state(&mut movement, 1, &down, 0);
            registry.set_component(mate, movement).unwrap();
        }),
        ("a dead teammate with no life states", |rig| {
            let mate = rig.player(0.0, 0.0);
            rig.set_health(mate, 0.0);
        }),
        ("an NPC one floor up", |rig| {
            let npc = rig.npc(0.0, 0.0);
            let mut registry = rig.registry.borrow_mut();
            let mut transform = *registry.get_component::<Transform>(npc).unwrap();
            transform.position.y += UPPER_FLOOR;
            registry.set_component(npc, transform).unwrap();
        }),
    ];
    for (what, place) in cases {
        assert_eq!(run(place), alone, "{what}");
    }
    let living = run(|rig| {
        rig.npc(0.0, 0.0);
    });
    assert!(
        living.x < alone.x - 0.5,
        "fixture: a living NPC is in the way"
    );
}

// B6. A 2 m strike, at the standoff the reference enemy takes and at one closer
// than the enemy may come.
#[test]
fn a_melee_enemy_reaches_a_still_player_and_lands_its_hit() {
    for standoff in [1.5, 0.5] {
        let mut rig = Rig::new(open_floor());
        let player = rig.player(0.0, 0.0);
        let enemy = spawn_attacker_at_standoff(
            &mut rig.registry.borrow_mut(),
            Vec3::new(MID.x - 5.0, 0.9 + SKIN_DISTANCE, MID.y),
            standoff,
        );
        let mut body = full_health();
        body.hitbox = Some(Hitbox {
            half_extents: Vec3::new(PLAYER_RADIUS, 0.9, PLAYER_RADIUS),
            offset: Vec3::ZERO,
        });
        rig.registry
            .borrow_mut()
            .set_component(player, body)
            .unwrap();
        let stood = rig.at(player);
        let mut ai = AiRuntime::noticing_on_sight();
        for _ in 0..240 {
            rig.tick_with(&[], postretro_ai::test_tick_runner!(&mut ai));
            assert!(rig.distance(player, enemy) >= npc_distance() - 1.0e-3);
        }
        assert!(flat(rig.at(player) - stood).length() < 1.0e-3);
        let registry = rig.registry.borrow();
        let health = registry.get_component::<HealthComponent>(player).unwrap();
        assert!(
            health.current < health.max,
            "standoff {standoff}: no hit from {} m",
            rig.distance(player, enemy)
        );
    }
}

// B7.
#[test]
fn a_player_ringed_by_chasing_npcs_walks_out() {
    let mut rig = Rig::new(open_floor());
    let player = rig.player(0.0, 0.0);
    rig.chase = Some(player);
    for n in 0..7 {
        let angle = n as f32 * std::f32::consts::TAU / 7.0;
        rig.npc(2.0 * angle.cos(), 2.0 * angle.sin());
    }
    rig.run(180, &[]);
    let start = rig.at(player);
    // Straight at one NPC of the ring.
    let out = (0..360).any(|_| {
        rig.tick(&[(player, walk(1.0, 0.0))]);
        flat(rig.at(player) - start).length() > 3.0
    });
    assert!(out, "still held at {:?}", rig.at(player) - start);
}

/// A distant NPC steps once over many ticks: it must stop at a player as a
/// walking one does, not cross them inside one step.
#[test]
fn a_dormant_step_stops_at_a_player() {
    let mut rig = Rig::new(open_floor());
    let player = rig.player(0.0, 0.0);
    let npc = rig.npc(-1.5, 0.0);
    rig.run(10, &[]);
    let mut registry = rig.registry.borrow_mut();
    let goal = position_in(&registry, player).unwrap();
    crate::agent_steering::set_destination(&mut registry, npc, goal);
    let every_30 = |_| crate::agent_steering::AgentStep::Ticks(30);
    for _ in 0..6 {
        crate::agent_steering::tick_with_steps(
            &mut registry,
            &rig.world,
            Some(&rig.nav),
            crate::agent_steering::AgentSteps::scheduled(&every_30),
            EnvironmentView::level_only(-20.0),
            DT,
        );
        let gap = goal - position_in(&registry, npc).unwrap();
        assert!(gap.x >= npc_distance() - 1.0e-3, "ended {gap:?} away");
    }
}
