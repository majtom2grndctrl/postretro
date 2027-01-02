// The blocking-volume dev map through the real files: `prl-build` compiles it,
// the level loader reads it, and the collision world built from it stops the
// dev mod's player, and an enemy, at the volumes that name them.
// See: context/lib/entity_model.md §7 (Blocking Volumes)

use std::sync::OnceLock;

use glam::{Vec2, Vec3};
use postretro_collision::EnvironmentView;
use postretro_entities::components::agent::{AgentComponent, attach_agent};
use postretro_entities::{EntityRegistry, Transform};
use postretro_foundation::PlayerMovementComponent;
use postretro_foundation::data_descriptors::PlayerMovementDescriptor;
use postretro_level_format::blocking_volumes::BlockedBodies;
use postretro_level_loader::LevelWorld;
use postretro_physics::collision::{CollisionWorld, SKIN_DISTANCE, cast_ray};
use postretro_physics::movement::{MovementInput, tick_with_immersion_and_armed};
use postretro_sim::agent_steering;
use postretro_sim::nav::NavGraph;

use super::fluids_swim_surface_tests::dev_manifest;
use super::teleporters_surface_tests::{run_prl_build_reporting, workspace};

const DT: f32 = 1.0 / 60.0;
/// Map units to engine metres.
const UNIT: f32 = 0.0254;
const ENEMY_SPEED: f32 = 4.0;

/// The three doorways in the hall's north wall: whom the volume in each stops,
/// and the map x of its middle.
const BAYS: [(BlockedBodies, f32); 3] = [
    (BlockedBodies::EVERYONE, 416.0),
    (BlockedBodies::NPCS, 736.0),
    (BlockedBodies::PLAYERS, 1584.0),
];
/// The bays' volumes span these map y.
const BAY_SOUTH: f32 = 640.0;
const BAY_NORTH: f32 = 656.0;

/// The enemy room's volume starts at this map x and runs east, spanning these
/// map y; west of it is the gap.
const ROOM_VOLUME_WEST: f32 = 2112.0;
const ROOM_VOLUME_SOUTH: f32 = 540.0;
const ROOM_VOLUME_NORTH: f32 = 556.0;
/// The yellow square, in map x and y.
const STAND_HERE: (f32, f32) = (2152.0, 176.0);

/// The map's PRL bytes and the compiler's summary. Coarse light bakes: no test
/// here reads one.
fn compiled() -> &'static (Vec<u8>, String) {
    static COMPILED: OnceLock<(Vec<u8>, String)> = OnceLock::new();
    COMPILED.get_or_init(|| {
        run_prl_build_reporting(
            &workspace().join("content/dev/maps/blocking-volumes-test.map"),
            &["--sh-probe-spacing", "4", "--lightmap-density", "0.25"],
        )
    })
}

fn load() -> LevelWorld {
    let out = tempfile::tempdir().unwrap();
    let prl = out.path().join("blocking-volumes-test.prl");
    std::fs::write(&prl, &compiled().0).expect("write the compiled PRL");
    postretro_level_loader::load_prl(prl.to_str().unwrap()).expect("compiled PRL loads")
}

/// Map x and y, at `height` metres above the floor, in engine axes.
fn place((x, y): (f32, f32), height: f32) -> Vec3 {
    Vec3::new(-y * UNIT, height, -x * UNIT)
}

/// The map x and y of an engine position.
fn map_xy(position: Vec3) -> (f32, f32) {
    (-position.z / UNIT, -position.x / UNIT)
}

fn environment(level: &LevelWorld) -> EnvironmentView<'static> {
    EnvironmentView::level_only(level.environment_volumes.level_gravity)
}

fn dev_player() -> PlayerMovementDescriptor {
    dev_manifest()
        .entities
        .into_iter()
        .find(|entity| entity.canonical_name.as_deref() == Some("player"))
        .and_then(|player| player.movement)
        .expect("content/dev declares a player that moves")
}

/// Map y the dev player reaches running north from `from` for a second.
fn run_north(
    player: &PlayerMovementDescriptor,
    world: &CollisionWorld,
    environment: EnvironmentView<'_>,
    from: (f32, f32),
) -> f32 {
    let mut component = PlayerMovementComponent::from_descriptor(player);
    let reach = player.capsule.half_height + player.capsule.radius;
    let mut position = place(from, reach + SKIN_DISTANCE);
    let input = MovementInput {
        // At yaw 0 left is engine -X, which is map north.
        wish_dir: Vec2::NEG_X,
        jump_pressed: false,
        dash_pressed: false,
        running: true,
        crouch_intent: false,
        use_pressed: false,
        drop_pressed: false,
        trade_pressed: false,
        facing_yaw: 0.0,
        facing_pitch: 0.0,
    };
    for _ in 0..60 {
        position = tick_with_immersion_and_armed(
            &mut component,
            &input,
            world,
            environment,
            DT,
            position,
            &[],
            |_| true,
        )
        .0;
    }
    map_xy(position).1
}

/// How an enemy makes for a place.
#[derive(Clone, Copy, PartialEq)]
enum Way {
    /// By the level's navmesh, for ten seconds.
    Routed,
    /// Straight at it whatever the navmesh says, for three.
    Pushed,
}

/// Every place an enemy is, in map x and y, on its way from `from` to `to`.
fn walk_enemy(
    world: &CollisionWorld,
    environment: EnvironmentView<'_>,
    graph: &NavGraph,
    from: (f32, f32),
    to: (f32, f32),
    way: Way,
) -> Vec<(f32, f32)> {
    let params = graph.agent_params();
    let centre = params.height / 2.0 + SKIN_DISTANCE;
    let goal = place(to, centre);
    let mut registry = EntityRegistry::new();
    let enemy = registry.spawn(Transform {
        position: place(from, centre),
        ..Transform::default()
    });
    attach_agent(&mut registry, enemy, &params, ENEMY_SPEED).expect("the enemy takes an agent");
    if way == Way::Pushed {
        let mut agent = registry
            .get_component::<AgentComponent>(enemy)
            .unwrap()
            .clone();
        agent.destination = Some(goal);
        agent.planned_destination = Some(goal);
        agent.path = vec![goal];
        agent.replan_cooldown_ticks = u32::MAX;
        registry.set_component(enemy, agent).unwrap();
    } else {
        agent_steering::set_destination(&mut registry, enemy, goal);
    }
    let (ticks, routes) = match way {
        Way::Routed => (600, Some(graph)),
        Way::Pushed => (180, None),
    };
    (0..ticks)
        .map(|_| {
            agent_steering::tick(&mut registry, world, routes, environment, DT);
            map_xy(registry.get_component::<Transform>(enemy).unwrap().position)
        })
        .collect()
}

#[test]
fn the_dev_map_compiles_without_a_warning_and_holds_all_three_kinds() {
    let summary = &compiled().1;
    assert!(
        summary.lines().any(|line| line == "Warnings: 0"),
        "the compiler warned:\n{summary}"
    );

    let level = load();
    for (blocks, _) in BAYS {
        assert!(
            level
                .blocking_volumes
                .iter()
                .any(|volume| volume.blocks == blocks),
            "no volume in the map is {blocks:?}"
        );
    }
}

#[test]
fn each_bay_of_the_dev_map_stops_the_bodies_it_names_and_no_shot() {
    let level = load();
    let world = CollisionWorld::from_level(&level).expect("collision builds");
    let graph = NavGraph::from_section(level.navmesh.as_ref().expect("a navmesh"));
    let environment = environment(&level);
    let player = dev_player();
    let shot = |x: f32| {
        let from = place((x, BAY_SOUTH - 80.0), 1.2);
        cast_ray(&world, from, Vec3::NEG_X, 200.0 * UNIT)
    };

    for (blocks, x) in BAYS {
        let reached = run_north(&player, &world, environment, (x, BAY_SOUTH - 80.0));
        if blocks.stops_players() {
            assert!(
                reached < BAY_SOUTH,
                "{blocks:?}: the player got to {reached}"
            );
            assert!(
                reached > BAY_SOUTH - 24.0,
                "{blocks:?}: the player never got there, only to {reached}"
            );
        } else {
            assert!(
                reached > BAY_NORTH + 24.0,
                "{blocks:?}: the player was held at {reached}"
            );
        }

        let (from, to) = ((x, BAY_NORTH + 80.0), (x, BAY_SOUTH - 80.0));
        let ways = walk_enemy(&world, environment, &graph, from, to, Way::Pushed);
        let nearest = ways.iter().map(|at| at.1).fold(f32::MAX, f32::min);
        if blocks.stops_npcs() {
            assert!(
                nearest > BAY_NORTH,
                "{blocks:?}: the enemy got to {nearest}"
            );
            assert!(
                nearest < BAY_NORTH + 40.0,
                "{blocks:?}: the enemy never got there, only to {nearest}"
            );
        } else {
            assert!(
                nearest < BAY_SOUTH - 24.0,
                "{blocks:?}: the enemy was held at {nearest}"
            );
        }

        assert!(shot(x).is_none(), "{blocks:?}: the volume stopped a shot");
    }
    assert!(
        shot(576.0).is_some(),
        "the drawn wall between two bays stops the same shot"
    );
}

// The straight way from the enemy to the yellow square runs through the volume.
// The player may take it; the enemy has to use the gap.
#[test]
fn the_enemy_rooms_enemy_goes_round_the_volume_that_a_player_walks_through() {
    let level = load();
    let world = CollisionWorld::from_level(&level).expect("collision builds");
    let graph = NavGraph::from_section(level.navmesh.as_ref().expect("a navmesh"));
    let environment = environment(&level);
    let enemy = level
        .map_entities
        .iter()
        .filter(|entity| entity.classname == "shadow_hunter")
        .map(|entity| map_xy(Vec3::from(entity.origin)))
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .expect("the map places its enemies");

    // Well east of the gap, so sliding along the volume cannot reach it.
    let (from, to) = (
        (2400.0, ROOM_VOLUME_NORTH + 80.0),
        (2400.0, ROOM_VOLUME_SOUTH - 80.0),
    );
    let pushed = walk_enemy(&world, environment, &graph, from, to, Way::Pushed);
    let furthest = pushed.iter().map(|at| at.1).fold(f32::MAX, f32::min);
    assert!(
        furthest > ROOM_VOLUME_NORTH,
        "straight on, the volume holds it; it got to {furthest}"
    );

    let walked = walk_enemy(&world, environment, &graph, enemy, STAND_HERE, Way::Routed);
    let &(x, y) = walked.last().unwrap();
    assert!(
        (x - STAND_HERE.0).hypot(y - STAND_HERE.1) * UNIT < 1.0,
        "it ends at {x} {y}"
    );
    for (x, y) in walked {
        assert!(
            x < ROOM_VOLUME_WEST || !(ROOM_VOLUME_SOUTH..ROOM_VOLUME_NORTH).contains(&y),
            "it went through the volume at {x} {y}"
        );
    }

    let from = (STAND_HERE.0, ROOM_VOLUME_SOUTH - 80.0);
    let reached = run_north(&dev_player(), &world, environment, from);
    assert!(
        reached > ROOM_VOLUME_NORTH + 24.0,
        "the player was held at {reached}"
    );
}

/// One entity of a map's text: its keys, then a brush for each box.
fn entity(keys: &[(&str, &str)], boxes: &[([i32; 3], [i32; 3])]) -> String {
    const TEXTURE: &str = "50-free-textures/concrete_stone_021 0 0 0 1 1";
    let keys: String = keys
        .iter()
        .map(|(key, value)| format!("\"{key}\" \"{value}\"\n"))
        .collect();
    let brushes: String = boxes
        .iter()
        .map(|([x0, y0, z0], [x1, y1, z1])| {
            format!(
                "{{\n\
                 ( {x0} 0 0 ) ( {x0} 1 0 ) ( {x0} 0 1 ) {TEXTURE}\n\
                 ( {x1} 0 0 ) ( {x1} 0 1 ) ( {x1} 1 0 ) {TEXTURE}\n\
                 ( 0 {y0} 0 ) ( 0 {y0} 1 ) ( 1 {y0} 0 ) {TEXTURE}\n\
                 ( 0 {y1} 0 ) ( 1 {y1} 0 ) ( 0 {y1} 1 ) {TEXTURE}\n\
                 ( 0 0 {z0} ) ( 1 0 {z0} ) ( 0 1 {z0} ) {TEXTURE}\n\
                 ( 0 0 {z1} ) ( 0 1 {z1} ) ( 1 0 {z1} ) {TEXTURE}\n\
                 }}\n"
            )
        })
        .collect();
    format!("{{\n{keys}{brushes}}}\n")
}

#[test]
fn compiled_maps_match_for_co_op_unless_a_volume_that_stops_players_differs() {
    let room = [
        ([-144, -144, -16], [144, 144, 0]),
        ([-144, -144, 128], [144, 144, 144]),
        ([-144, -144, 0], [-128, 144, 128]),
        ([128, -144, 0], [144, 144, 128]),
        ([-128, -144, 0], [128, -128, 128]),
        ([-128, 128, 0], [128, 144, 128]),
    ];
    let digest = |volume: Option<(&str, i32)>| {
        let mut map = entity(&[("classname", "worldspawn")], &room);
        map += &entity(
            &[("classname", "player_spawn"), ("origin", "-64 0 32")],
            &[],
        );
        if let Some((blocks, x)) = volume {
            map += &entity(
                &[("classname", "blocking_volume"), ("blocks", blocks)],
                &[([x, -64, 0], [x + 8, 64, 128])],
            );
        }
        let out = tempfile::tempdir().unwrap();
        let source = out.path().join("parity.map");
        std::fs::write(&source, map).unwrap();
        let (prl, _) = run_prl_build_reporting(&source, &[]);
        let path = out.path().join("parity.prl");
        std::fs::write(&path, prl).unwrap();
        let level = postretro_level_loader::load_prl(path.to_str().unwrap()).expect("PRL loads");
        assert_eq!(level.blocking_volumes.len(), volume.iter().len());
        crate::runtime_movers::level_content_digest(&level.kinematic_geometry, &level)
    };
    let bare = digest(None);
    assert_eq!(bare, digest(Some(("npcs", 32))), "only the host moves NPCs");
    let players = digest(Some(("players", 32)));
    assert_ne!(bare, players, "a volume the other machine lacks");
    assert_ne!(players, digest(Some(("players", 40))), "the same one moved");
}
