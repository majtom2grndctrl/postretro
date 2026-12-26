//! Players and NPCs keeping their distance, predicted by a joined client over the
//! production relay: against bodies that hold, against bodies that move, and as
//! who takes up space changes.
// See: context/lib/networking.md §Current contract · context/lib/movement.md §6 (Body spacing)

use postretro_collision::EnvironmentView;
use postretro_entities::components::agent::AgentComponent;
use postretro_entities::components::health::HealthComponent;
use postretro_entities::{EntityId, EntityRegistry, HealthDescriptor, Transform};
use postretro_foundation::PlayerMovementComponent;
use postretro_level_format::navmesh::{NAVMESH_VERSION, NavMeshSection, NavRegion};
use postretro_sim::agent_steering;
use postretro_sim::nav::NavGraph;

use super::super::client_mover_clock_harness_test_fixtures::{
    PING_PONG_ID, deck_collider, spawn_ping_pong,
};
use super::super::predict_reconcile_harness_test_fixtures::{
    DT, GRAVITY, NO_CORRECTION_M, START, floor_world,
};
use super::super::prediction::ClientPrediction;
use super::super::replication::host_register_loaded_movers;
use super::super::{ClientReplication, NetworkId};
use super::*;
use crate::collision::SKIN_DISTANCE;
use crate::movement::body_spacing::{BodyKind, BodySize, min_body_distance};

const PLAYER_RADIUS: f32 = 0.4;
const NPC_RADIUS: f32 = 0.35;
const LARGE_REACH: f32 = 0.9;
const NPC_HEIGHT: f32 = 1.8;
const NPC_SPEED: f32 = 3.5;
/// Deepest a sustained press stands inside the distance, metres: where the push
/// out balances the speed a player may press an NPC (1.5 m/s) or a teammate
/// (3 m/s) at, and a centimetre for a body pressed at a slant.
fn press_depth(body: BodyKind) -> f32 {
    match body {
        BodyKind::Npc => 0.05 + 0.01,
        BodyKind::Player => 0.1 + 0.01,
    }
}

/// Where the dead end's wall stands, down the client's forward axis.
const WALL_Z: f32 = -8.0;
/// Half the corridor's width: a player fits, and nobody passes another.
const CORRIDOR_HALF: f32 = 0.5;

/// The harness floor between two walls along the forward axis, room for one
/// body, open at both ends.
fn corridor() -> CollisionWorld {
    corridor_ending_at(None)
}

/// [`corridor`] closed by a wall down the client's forward axis: a body pressed
/// into its corner has nowhere to go.
fn dead_end() -> CollisionWorld {
    corridor_ending_at(Some(WALL_Z))
}

fn corridor_ending_at(end: Option<f32>) -> CollisionWorld {
    let wall = |a: Vec3, b: Vec3| {
        let up = Vec3::Y * 5.0;
        [a - up, b - up, b + up, a + up]
    };
    let mut points = Vec::new();
    let mut triangles = Vec::new();
    let mut quad =
        |corners, horizontal| push_quad(&mut points, &mut triangles, corners, horizontal);
    quad(
        [
            Vec3::new(-500.0, 0.0, -500.0),
            Vec3::new(500.0, 0.0, -500.0),
            Vec3::new(500.0, 0.0, 500.0),
            Vec3::new(-500.0, 0.0, 500.0),
        ],
        true,
    );
    let (left, right) = (Vec3::X * -CORRIDOR_HALF, Vec3::X * CORRIDOR_HALF);
    let along = Vec3::Z * 500.0;
    quad(wall(left + along, left - along), false);
    quad(wall(right - along, right + along), false);
    if let Some(z) = end {
        let across = Vec3::X * 500.0;
        quad(wall(Vec3::Z * z - across, Vec3::Z * z + across), false);
    }
    CollisionWorld::from_triangles_for_test(points, triangles)
}

fn open_nav() -> NavGraph {
    NavGraph::from_section(&NavMeshSection {
        version: NAVMESH_VERSION,
        origin: [-64.0, 0.0, -64.0],
        cell_size: 1.0,
        dim_x: 128,
        dim_z: 128,
        agent_radius: NPC_RADIUS,
        agent_height: NPC_HEIGHT,
        step_height: 0.4,
        max_slope_deg: 45.0,
        regions: vec![NavRegion {
            x0: 0,
            z0: 0,
            x1: 128,
            z1: 128,
            floor_y_min: 0.0,
            floor_y_max: 0.25,
            slope_deg: 0.0,
        }],
        portals: vec![],
        gates: Vec::new(),
        links: Vec::new(),
    })
}

/// Where the host sends its NPCs each tick.
type Steer = Box<dyn FnMut(&mut EntityRegistry, EntityId, u32)>;

/// A relay session whose host also steps NPCs, after the pawns as the fixed tick
/// does, and whose client draws remotes in the engine's frame order.
fn session(links: (LinkConfig, LinkConfig), world: fn() -> CollisionWorld) -> RelayHarness {
    let mut h = RelayHarness::new(links.0, links.1);
    h.world = world();
    h.sample_remotes = true;
    h.sample_after_tick = true;
    steer(&mut h, world, Box::new(|_, _, _| {}));
    h
}

fn steer(h: &mut RelayHarness, world: fn() -> CollisionWorld, mut goals: Steer) {
    let (world, nav) = (world(), open_nav());
    h.post_movement = Some(Box::new(move |registry, pawn, tick| {
        goals(registry, pawn, tick);
        agent_steering::tick(
            registry,
            &world,
            Some(&nav),
            EnvironmentView::level_only(GRAVITY),
            DT,
        );
    }));
}

fn health(current: f32) -> HealthComponent {
    let mut health = HealthComponent::from_descriptor(&HealthDescriptor {
        max: 100.0,
        hitbox: None,
        zone_multipliers: Default::default(),
        ..Default::default()
    });
    health.current = current;
    health
}

fn npc(h: &mut RelayHarness, x: f32, z: f32) -> (EntityId, NetworkId) {
    let (id, network_id) = h.spawn_replicated_host_entity(Transform {
        position: Vec3::new(x, NPC_HEIGHT / 2.0 + 0.01, z),
        ..Transform::default()
    });
    let agent = AgentComponent::new(NPC_RADIUS, NPC_HEIGHT, 0.4, NPC_SPEED);
    h.host_registry.set_component(id, agent).unwrap();
    h.host_registry.set_component(id, health(100.0)).unwrap();
    (id, network_id)
}

/// Give a body a reach past its capsule.
fn author_reach(registry: &mut EntityRegistry, body: EntityId, reach: f32) {
    if let Ok(agent) = registry.get_component::<AgentComponent>(body) {
        let mut agent = agent.clone();
        agent.authored_spacing_radius = Some(reach);
        registry.set_component(body, agent).unwrap();
    } else {
        let mut movement = registry
            .get_component::<PlayerMovementComponent>(body)
            .unwrap()
            .clone();
        movement.spacing_radius = Some(reach);
        registry.set_component(body, movement).unwrap();
    }
}

/// Another player's pawn: the host's own or another client's, which spacing and
/// replication treat alike. Stepped on the host with idle input until told
/// otherwise.
fn teammate(h: &mut RelayHarness, x: f32, z: f32) -> (EntityId, NetworkId) {
    let spawned = h.spawn_replicated_host_shooter(
        Transform {
            position: Vec3::new(x, START.y, z),
            ..Transform::default()
        },
        postretro_entities::provenance::DescriptorSpawnPath::NetworkSlot,
    );
    h.host_registry
        .set_component(spawned.0, health(100.0))
        .unwrap();
    h.companion_inputs
        .push((spawned.0, idle_command().movement));
    spawned
}

/// Forward at the walking pace, down -Z.
fn press() -> SimCommand {
    let mut command = forward_command(false);
    command.movement.running = false;
    command
}

fn host_position(h: &RelayHarness, id: EntityId) -> Vec3 {
    h.host_registry
        .get_component::<Transform>(id)
        .unwrap()
        .position
}

fn client_position(h: &RelayHarness) -> Vec3 {
    let pawn = h.client_pawn.expect("the client has armed");
    h.client_registry
        .get_component::<Transform>(pawn)
        .unwrap()
        .position
}

fn client_side(h: &RelayHarness) -> (&ClientReplication, &ClientPrediction) {
    let NetEndpoint::Client {
        replication,
        prediction,
        ..
    } = &h.endpoint
    else {
        unreachable!("the relay endpoint is a client");
    };
    (replication, prediction)
}

/// The bodies the client would predict its next tick against.
fn client_bodies(h: &RelayHarness) -> Vec<crate::movement::body_spacing::NearBody> {
    let pawn = h.client_pawn.expect("the client has armed");
    let movement = h
        .client_registry
        .get_component::<PlayerMovementComponent>(pawn)
        .unwrap();
    client_side(h)
        .0
        .near_bodies(&h.client_mover_states, movement, client_position(h))
        .as_slice()
        .to_vec()
}

fn ground_distance(a: Vec3, b: Vec3) -> f32 {
    Vec2::new(a.x - b.x, a.z - b.z).length()
}

/// What a run felt like to its player.
struct Felt {
    corrections: Vec<ClientCorrection>,
    /// The pawn as presented each frame: its predicted pose plus what remains of
    /// the smoothed corrections.
    eye: Vec<Vec3>,
}

impl Felt {
    fn run(h: &mut RelayHarness, frames: u64, command: impl Fn(u64) -> SimCommand) -> Self {
        let before = h.corrections.len();
        let mut eye = Vec::new();
        for frame in 0..frames {
            h.frame(&command(frame));
            eye.push(client_position(h) + client_side(h).1.presentation_offset());
        }
        let corrections = h.corrections[before..].to_vec();
        assert!(!corrections.is_empty(), "the client reconciled");
        Self { corrections, eye }
    }

    fn sizes(&self) -> Vec<f32> {
        let mut sizes: Vec<f32> = self
            .corrections
            .iter()
            .map(|correction| correction.sample.magnitude)
            .collect();
        sizes.sort_by(f32::total_cmp);
        sizes
    }

    fn largest(&self) -> f32 {
        *self.sizes().last().unwrap()
    }

    fn typical(&self) -> f32 {
        let sizes = self.sizes();
        sizes[sizes.len() / 2]
    }

    /// The most the presented pawn slid back along `way`, in metres: a rubber
    /// band pulls it back over and over.
    fn pullback(&self, way: Vec3) -> f32 {
        let mut furthest = f32::NEG_INFINITY;
        let mut worst = 0.0_f32;
        for eye in &self.eye {
            furthest = furthest.max(eye.dot(way));
            worst = worst.max(furthest - eye.dot(way));
        }
        worst
    }

    /// Every correction is in the ordinary smoothed band.
    fn assert_ordinary(&self, what: &str) {
        for correction in &self.corrections {
            assert_eq!(
                correction.sample.class,
                CorrectionClass::Ordinary,
                "{what}: {correction:?}"
            );
        }
    }

    fn assert_none(&self, what: &str) {
        assert!(
            self.largest() <= NO_CORRECTION_M,
            "{what}: corrected by {} m",
            self.largest()
        );
    }

    fn report(&self, what: &str) {
        println!(
            "{what}: {} reconciles, median {:.4} m, largest {:.4} m",
            self.corrections.len(),
            self.typical(),
            self.largest()
        );
    }
}

/// Both links at the dev profile's base delay, nothing lost.
fn steady_links() -> (LinkConfig, LinkConfig) {
    (fixed_delay_link(0x5C1), fixed_delay_link(0x5C2))
}

/// Join, then idle until the link and the host's command buffer settle, so a
/// run's corrections are about bodies alone.
fn join_and_settle(h: &mut RelayHarness) {
    h.join();
    for _ in 0..SETTLE_FRAMES {
        h.frame(&idle_command());
    }
}

fn assert_held(h: &RelayHarness, body: EntityId, size: BodySize, what: &str) {
    let distance = ground_distance(client_position(h), host_position(h, body));
    let least = min_body_distance(BodySize::player(PLAYER_RADIUS), size);
    let depth = press_depth(size.kind);
    assert!(
        (least - depth..least + 0.01).contains(&distance),
        "{what}: stands {distance} m away, the distance is {least} m"
    );
}

/// C1: a client that walks into someone who holds, and keeps pressing, predicts
/// exactly what the host does, on the approach, in contact and leaving.
#[test]
fn walking_into_a_body_that_holds_needs_no_correction() {
    // The large ones reach well past their capsules. Only the host authors it.
    for (what, size) in [
        ("npc", BodySize::npc(NPC_RADIUS)),
        ("teammate", BodySize::player(PLAYER_RADIUS)),
        (
            "large npc",
            BodySize::npc(NPC_RADIUS).reaching(Some(LARGE_REACH)),
        ),
        (
            "large teammate",
            BodySize::player(PLAYER_RADIUS).reaching(Some(LARGE_REACH)),
        ),
    ] {
        let radius = size.radius;
        let mut h = session(steady_links(), dead_end);
        // In the corner: pressed straight at, a body against a flat wall
        // slides out along it.
        let x = CORRIDOR_HALF - radius - SKIN_DISTANCE;
        let z = WALL_Z + radius + SKIN_DISTANCE;
        let (body, _) = match size.kind {
            BodyKind::Npc => npc(&mut h, x, z),
            BodyKind::Player => teammate(&mut h, x, z),
        };
        if size.reach > radius {
            author_reach(&mut h.host_registry, body, size.reach);
        }
        join_and_settle(&mut h);

        Felt::run(&mut h, 240, |_| press()).assert_none(what);
        assert_held(&h, body, size, what);
        assert_eq!(client_bodies(&h).len(), 1, "{what}: pressing on the body");

        let mut away = press();
        away.movement.wish_dir = Vec2::new(0.0, -1.0);
        Felt::run(&mut h, 60, |_| away.clone()).assert_none(what);
    }
}

/// A script reload can change a live NPC's reach under a client that already
/// sees it. The client keeps the new distance, wider or narrower.
#[test]
fn a_client_keeps_a_live_npcs_reloaded_distance() {
    for (from, to) in [(NPC_RADIUS, LARGE_REACH), (LARGE_REACH, NPC_RADIUS)] {
        let what = format!("reach {from} reloaded to {to}");
        let mut h = session(steady_links(), dead_end);
        let x = CORRIDOR_HALF - NPC_RADIUS - SKIN_DISTANCE;
        let z = WALL_Z + NPC_RADIUS + SKIN_DISTANCE;
        let (body, _) = npc(&mut h, x, z);
        author_reach(&mut h.host_registry, body, from);
        join_and_settle(&mut h);
        author_reach(&mut h.host_registry, body, to);
        Felt::run(&mut h, 240, |_| press()).assert_none(&what);
        let size = BodySize::npc(NPC_RADIUS).reaching(Some(to));
        assert_held(&h, body, size, &what);
    }
}

/// The client's own size counts as much: a large player predicts the distance
/// the host holds it to from a smaller teammate.
#[test]
fn a_large_client_walking_into_a_smaller_teammate_needs_no_correction() {
    let mut h = session(steady_links(), dead_end);
    let x = CORRIDOR_HALF - PLAYER_RADIUS - SKIN_DISTANCE;
    let z = WALL_Z + PLAYER_RADIUS + SKIN_DISTANCE;
    let (mate, _) = teammate(&mut h, x, z);
    join_and_settle(&mut h);
    // Its tuning reaches the client in the payload, as the rest of the capsule.
    author_reach(&mut h.host_registry, h.host_pawn, LARGE_REACH);
    let own = h.client_pawn.expect("the client has armed");
    author_reach(&mut h.client_registry, own, LARGE_REACH);

    Felt::run(&mut h, 240, |_| press()).assert_none("large client");
    let distance = ground_distance(client_position(&h), host_position(&h, mate));
    let least = min_body_distance(
        BodySize::player(PLAYER_RADIUS).reaching(Some(LARGE_REACH)),
        BodySize::player(PLAYER_RADIUS),
    );
    assert!(
        (least - press_depth(BodyKind::Player)..least + 0.01).contains(&distance),
        "stands {distance} m away, the distance is {least} m"
    );
}

/// C1 on a moving deck: a teammate carried by the lift under the client is as
/// still to it as one on the floor.
#[test]
fn walking_into_a_teammate_on_a_moving_deck_needs_no_correction() {
    // Far enough that the deck never turns around.
    let end = Vec3::new(60.0, 0.0, 0.0);
    let mut h = session(steady_links(), CollisionWorld::new);
    spawn_ping_pong(&mut h.host_registry, end);
    spawn_ping_pong(&mut h.client_registry, end);
    h.mover_colliders.push(deck_collider(PING_PONG_ID));
    host_register_loaded_movers(
        &h.host_registry,
        &mut h.allocator,
        &mut h.replicable,
        &mut Default::default(),
    );
    let (mate, _) = teammate(&mut h, 0.0, -1.7);
    join_and_settle(&mut h);
    // Straight ahead of the client, so the press has no sideways part, and as far
    // out as a shove could take them, so they hold from the first touch.
    let mut ahead = host_position(&h, mate);
    ahead.x = host_position(&h, h.host_pawn).x;
    ahead.z = -1.76;
    let ahead = Transform {
        position: ahead,
        ..Transform::default()
    };
    h.host_registry
        .set_presentation_transform(mate, ahead)
        .unwrap();
    Felt::run(&mut h, 60, |_| idle_command()).assert_none("riding");

    let before = host_position(&h, mate).x;
    let felt = Felt::run(&mut h, 60, |_| press());
    assert!(
        host_position(&h, mate).x - before > 0.5,
        "the deck carried them along"
    );
    felt.assert_none("pressing a teammate on a moving deck");
    assert_held(&h, mate, BodySize::player(PLAYER_RADIUS), "moving deck");
}

/// C2: pressing an NPC that gives way, and one that walks back into the client,
/// for ten seconds under the dev lag profile. The client presses a body drawn
/// late, so it is corrected, but by millimetres and never backwards.
#[test]
fn pressing_a_moving_npc_under_lag_smooths_every_correction_without_rubber_banding() {
    for chasing in [false, true] {
        for seed in [0x5C00, 0x5C10, 0x5C20] {
            let what = format!("npc chasing {chasing}, seed {seed:#x}");
            let mut h = session(dev_links(seed), corridor);
            let (id, _) = npc(&mut h, 0.0, -6.0);
            join_and_settle(&mut h);
            if chasing {
                steer(
                    &mut h,
                    corridor,
                    Box::new(move |registry, pawn, _| {
                        let goal = registry.get_component::<Transform>(pawn).unwrap().position;
                        agent_steering::set_destination(registry, id, goal);
                    }),
                );
            }
            // The first contact with a walking NPC lands where the client drew
            // it, a round trip behind.
            let contact = Felt::run(&mut h, 120, |_| press());
            contact.report(&format!("{what}, contact"));
            contact.assert_ordinary(&what);

            let start = host_position(&h, id).z;
            let pressing = Felt::run(&mut h, 600, |_| press());
            pressing.report(&format!("{what}, pressing"));
            pressing.assert_ordinary(&what);
            assert!(
                start - host_position(&h, id).z > 5.0,
                "{what}: the NPC gives way all along"
            );
            assert!(
                pressing.typical() < 0.005 && pressing.largest() < 0.05,
                "{what}: corrected by {} m, typically {} m",
                pressing.largest(),
                pressing.typical()
            );
            assert!(
                pressing.pullback(Vec3::NEG_Z) < 0.01,
                "{what}: pulled back {} m",
                pressing.pullback(Vec3::NEG_Z)
            );
        }
    }
}

/// C2 at its worst: weaving through NPCs that cross the client's way. A client
/// may pass one on the other side than the host does; it still never snaps.
#[test]
fn weaving_through_crossing_npcs_under_lag_never_snaps() {
    let mut h = session(dev_links(0x5C30), floor_world);
    let npcs: Vec<EntityId> = (0..6)
        .map(|index| npc(&mut h, -5.0 + 2.0 * index as f32, -8.0).0)
        .collect();
    join_and_settle(&mut h);
    steer(
        &mut h,
        floor_world,
        Box::new(move |registry, pawn, tick| {
            let pawn = registry.get_component::<Transform>(pawn).unwrap().position;
            for (index, id) in npcs.iter().enumerate() {
                // Half chase; the rest cut across to a new side every 1.5 s.
                let reach = if index % 2 == 0 { 0.0 } else { 4.0 };
                let turn = (tick / 90 + index as u32 * 7) as f32 * 2.4;
                let goal = pawn + Vec3::new(turn.cos(), 0.0, turn.sin()) * reach;
                agent_steering::set_destination(registry, *id, goal);
            }
        }),
    );
    let felt = Felt::run(&mut h, 1200, |frame| {
        let mut command = press();
        command.movement.facing_yaw = ((frame / 75) % 8) as f32 * 2.3;
        command
    });
    felt.report("weaving through six npcs");
    assert!(felt.largest() > NO_CORRECTION_M, "the client met them");
    for correction in &felt.corrections {
        assert_ne!(
            correction.sample.class,
            CorrectionClass::Teleport,
            "{correction:?}"
        );
    }
}

/// A teammate gives way to the client's press, and the client to a teammate's,
/// each drawn late to the other; neither is ever pulled back.
#[test]
fn shoving_and_being_shoved_by_a_teammate_under_lag_smooths_every_correction() {
    let mut h = session(dev_links(0x5C40), floor_world);
    let (mate, _) = teammate(&mut h, 0.0, -3.0);
    join_and_settle(&mut h);
    let start = host_position(&h, mate).z;
    let shoving = Felt::run(&mut h, 480, |_| press());
    shoving.report("shoving a teammate");
    shoving.assert_ordinary("shoving");
    assert!(
        start - host_position(&h, mate).z > 5.0,
        "the teammate moved"
    );
    assert!(shoving.pullback(Vec3::NEG_Z) < 0.01);

    let mut h = session(dev_links(0x5C50), floor_world);
    let (mate, _) = teammate(&mut h, 0.0, -3.0);
    join_and_settle(&mut h);
    let mut toward_client = press();
    toward_client.movement.wish_dir = Vec2::new(0.0, -1.0);
    h.companion_inputs = vec![(mate, toward_client.movement)];
    let shoved = Felt::run(&mut h, 480, |_| idle_command());
    shoved.report("shoved by a teammate");
    shoved.assert_ordinary("being shoved");
    assert!(client_position(&h).z > 5.0, "the client was moved");
    assert!(shoved.pullback(Vec3::Z) < 0.01);
}

/// An NPC that dies and a teammate who goes down stay where they are, so only
/// the space they take up changes. The client then walks through, as the host
/// lets it, and is stopped again once the teammate is back up.
#[test]
fn a_body_that_stops_taking_up_space_is_walked_through() {
    for (what, size) in [
        ("npc", BodySize::npc(NPC_RADIUS)),
        ("teammate", BodySize::player(PLAYER_RADIUS)),
    ] {
        let mut h = session(steady_links(), floor_world);
        let (body, _) = match size.kind {
            BodyKind::Npc => npc(&mut h, 0.0, -3.0),
            BodyKind::Player => teammate(&mut h, 0.0, -3.0),
        };
        join_and_settle(&mut h);
        assert_eq!(client_bodies(&h).len(), 1, "{what}: in play");

        h.host_registry.set_component(body, health(0.0)).unwrap();
        for _ in 0..30 {
            h.frame(&idle_command());
        }
        assert!(client_bodies(&h).is_empty(), "{what}: down");
        Felt::run(&mut h, 60, |_| press()).assert_none(what);
        let passed = host_position(&h, body).z - client_position(&h).z;
        assert!(passed > 1.0, "{what}: walked {passed} m past");

        h.host_registry.set_component(body, health(100.0)).unwrap();
        for _ in 0..30 {
            h.frame(&idle_command());
        }
        let mut back = press();
        back.movement.wish_dir = Vec2::new(0.0, -1.0);
        for _ in 0..30 {
            h.frame(&back);
        }
        let least = min_body_distance(BodySize::player(PLAYER_RADIUS), size);
        assert!(
            host_position(&h, body).z - client_position(&h).z > least - press_depth(size.kind),
            "{what}: solid again"
        );
    }
}

/// A client whose own pawn takes up no space on the host keeps no distance.
#[test]
fn a_downed_client_keeps_no_distance() {
    let mut h = session(steady_links(), floor_world);
    npc(&mut h, 0.0, -3.0);
    join_and_settle(&mut h);
    assert_eq!(client_bodies(&h).len(), 1);
    let pawn = h.host_pawn;
    h.host_registry.set_component(pawn, health(0.0)).unwrap();
    for _ in 0..30 {
        h.frame(&idle_command());
    }
    assert!(client_bodies(&h).is_empty());
}

/// A teammate who appears on the client's own spot: both peers send the client
/// out the same way, so it never starts out one way and is pulled back.
#[test]
fn a_teammate_spawned_on_the_client_parts_from_it_the_same_way_on_both_peers() {
    let mut h = session(steady_links(), floor_world);
    join_and_settle(&mut h);
    let start = client_position(&h);
    let (mate, _) = teammate(&mut h, start.x, start.z);
    let felt = Felt::run(&mut h, 120, |_| idle_command());
    felt.assert_ordinary("parting");
    let way = host_position(&h, h.host_pawn) - start;
    assert!(way.length() > 0.2, "the host parted them");
    for eye in &felt.eye {
        assert!(
            (*eye - start).dot(way.normalize()) > -0.01,
            "the client set out the other way, to {eye:?}"
        );
    }
    assert_held(&h, mate, BodySize::player(PLAYER_RADIUS), "parted");
    assert!(h.position_error().unwrap() < SETTLED_PAWN_TOLERANCE_M);
}
