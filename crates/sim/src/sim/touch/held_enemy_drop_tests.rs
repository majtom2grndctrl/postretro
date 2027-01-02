// A held enemy dropped by the touch tick, then stepped by its own steering; and
// the walls and movers that tick hands the drop.
// See: context/lib/entity_model.md §7

use postretro_collision::EnvironmentView;
use postretro_entities::Transform;
use postretro_entities::components::agent::AgentComponent;
use postretro_foundation::GroundRef;
use postretro_level_format::blocking_volumes::BlockedBodies;

use super::tests::{drop_descriptor, held_item, players, spawn_item, spawn_player};
use super::*;
use crate::agent_steering;
use crate::collision::moving::MoverCollider;
use crate::collision::test_drawn::drawn_boxes;
use crate::collision::test_movers::{DoorPoses, door_slab};
use crate::collision::test_volumes::volume_box;
use crate::collision::{CollisionCapsule, CollisionWorld, MovingBody, SKIN_DISTANCE};
use glam::{Quat, Vec3};

const DT: f32 = 1.0 / 60.0;
const ENV: EnvironmentView<'static> = EnvironmentView::level_only(-20.0);
const RADIUS: f32 = 0.35;
const HEIGHT: f32 = 1.8;
const REST_Y: f32 = HEIGHT / 2.0 + SKIN_DISTANCE;

/// A pawn on level ground facing -Z, holding one thing.
struct Scene {
    registry: EntityRegistry,
    pawn: EntityId,
    held: EntityId,
    world: CollisionWorld,
    movers: Vec<MoverCollider>,
    poses: DoorPoses,
}

impl Scene {
    fn new() -> Self {
        let mut registry = EntityRegistry::new();
        let pawn = spawn_player(&mut registry, Vec3::Y * (1.2 + SKIN_DISTANCE));
        let held = spawn_item(
            &mut registry,
            "ion",
            Vec3::new(40.0, 5.0, 0.0),
            TouchMode::Auto,
            7,
        );
        held_item(&mut registry, pawn, held);
        Self {
            registry,
            pawn,
            held,
            world: drawn_boxes(&[(Vec3::new(-20.0, -1.0, -20.0), Vec3::new(20.0, 0.0, 20.0))]),
            movers: Vec::new(),
            poses: DoorPoses::default(),
        }
    }

    fn holding_an_enemy() -> Self {
        let mut scene = Self::new();
        scene
            .registry
            .set_component(scene.held, AgentComponent::new(RADIUS, HEIGHT, 0.4, 4.0))
            .unwrap();
        scene
    }

    /// A volume across the way, its near face `gap` ahead of the pawn's axis.
    fn with_volume(mut self, blocks: BlockedBodies, gap: f32) -> Self {
        self.world = self.world.with_blocking_volumes_for_test(&[volume_box(
            blocks,
            Vec3::new(-20.0, 0.0, -gap - 0.1),
            Vec3::new(20.0, 4.0, -gap),
        )]);
        self
    }

    /// A door 0.1 m thick across the way, `height` over the ground.
    fn with_door(mut self, height: f32) -> Self {
        self.movers = vec![door_slab(3, 5.0, 3.0, 0.05)];
        self.poses = DoorPoses::default().place(3, Vec3::new(0.0, height, -0.6), Quat::IDENTITY);
        self
    }

    /// Press drop for one touch tick. Whether the pawn let go.
    fn drop(&mut self, touch_radius: f32) -> bool {
        let local = PlayerId::Local(self.pawn);
        TouchSystem::default().run_authoritative_tick(
            &mut self.registry,
            &CombinedCollisionWorld::new(
                &self.world,
                &self.movers,
                &self.poses,
                MovingBody::Player,
            ),
            &[drop_descriptor("ion", TouchMode::Auto, touch_radius)],
            &players(&[(local, self.pawn)]),
            &HashMap::new(),
            &HashMap::from([(local, true)]),
            None,
        );
        !self.registry.is_inventory_owned(self.held)
    }

    fn position(&self) -> Vec3 {
        self.registry
            .get_component::<Transform>(self.held)
            .unwrap()
            .position
    }

    fn edit_agent(&mut self, edit: impl FnOnce(&mut AgentComponent)) {
        let mut agent = self
            .registry
            .get_component::<AgentComponent>(self.held)
            .unwrap()
            .clone();
        edit(&mut agent);
        self.registry.set_component(self.held, agent).unwrap();
    }

    fn walk_to(&mut self, goal: Vec3) {
        self.edit_agent(|agent| {
            agent.destination = Some(goal);
            agent.planned_destination = Some(goal);
            agent.path = vec![goal];
            // No navigation graph here: keep the path it was given.
            agent.replan_cooldown_ticks = u32::MAX;
        });
    }

    /// Step the enemy, which must stand on the ground and overlap nothing that
    /// stops it on every tick.
    fn step_standing(&mut self, ticks: u32) {
        let body = CollisionCapsule::new(RADIUS, HEIGHT / 2.0 - RADIUS);
        for tick in 0..ticks {
            let world = CombinedCollisionWorld::new(
                &self.world,
                &self.movers,
                &self.poses,
                MovingBody::Npc,
            );
            agent_steering::tick(&mut self.registry, &world, None, ENV, DT);
            let at = self.position();
            assert!(
                (at.y - REST_Y).abs() < 5.0e-3,
                "tick {tick}: the enemy stands on the ground, at {at}"
            );
            assert!(
                !world.walls().overlaps(at, body),
                "tick {tick}: the enemy is clear, at {at}"
            );
        }
        let agent = self
            .registry
            .get_component::<AgentComponent>(self.held)
            .unwrap();
        assert!(agent.is_grounded());
    }
}

#[test]
fn a_dropped_enemy_stands_and_walks_whatever_its_touch_radius() {
    for touch_radius in [0.1, 0.3, 1.0] {
        let mut scene = Scene::holding_an_enemy();
        assert!(scene.drop(touch_radius));
        assert!(scene.position().distance(Vec3::new(0.0, REST_Y, -1.0)) < 1.0e-4);
        scene.step_standing(60);
        assert!(
            scene.position().distance(Vec3::new(0.0, REST_Y, -1.0)) < 1.0e-2,
            "idle, it stays where it was put"
        );
        scene.walk_to(Vec3::new(5.0, REST_Y, -1.0));
        scene.step_standing(60);
        assert!(scene.position().x > 1.0, "it walks off");
    }
}

#[test]
fn an_enemy_dropped_before_a_volume_that_stops_it_lands_clear_and_stays_out() {
    let goal = Vec3::new(0.0, REST_Y, -8.0);
    let mut scene = Scene::holding_an_enemy().with_volume(BlockedBodies::NPCS, 1.3);
    assert!(scene.drop(0.1));
    scene.step_standing(30);
    scene.walk_to(goal);
    scene.step_standing(90);
    assert!(scene.position().z > -1.3 + RADIUS);

    // One that stops only players is nothing to it.
    let mut scene = Scene::holding_an_enemy().with_volume(BlockedBodies::PLAYERS, 1.5);
    assert!(scene.drop(0.1));
    scene.walk_to(goal);
    scene.step_standing(90);
    assert!(scene.position().z < -1.6 - RADIUS);
}

#[test]
fn an_enemy_is_not_pushed_through_a_volume_that_stops_the_pawn() {
    let mut scene = Scene::holding_an_enemy().with_volume(BlockedBodies::PLAYERS, 0.5);
    let held_at = scene.position();
    assert!(!scene.drop(0.1));
    assert_eq!(scene.position(), held_at);

    let mut scene = Scene::holding_an_enemy().with_volume(BlockedBodies::NPCS, 0.5);
    assert!(scene.drop(0.1));
    assert!(scene.position().z < -0.6 - RADIUS);
    scene.step_standing(30);
}

#[test]
fn a_dropped_enemy_leaves_its_old_motion_behind() {
    let mut scene = Scene::holding_an_enemy();
    scene.edit_agent(|agent| {
        agent.velocity = Vec3::new(9.0, 4.0, 0.0);
        agent.knockback_velocity = Vec3::new(9.0, 4.0, 0.0);
        agent.ground = GroundRef::Mover(3);
    });
    assert!(scene.drop(0.1));
    scene.step_standing(30);
    assert!(scene.position().distance(Vec3::new(0.0, REST_Y, -1.0)) < 1.0e-2);
}

#[test]
fn a_door_at_its_pose_this_tick_keeps_a_drop_in_hand_only_while_closed() {
    for scene in [Scene::new, Scene::holding_an_enemy] {
        assert!(!scene().with_door(0.0).drop(0.1), "closed");
        assert!(scene().with_door(3.0).drop(0.1), "open");
    }
}
