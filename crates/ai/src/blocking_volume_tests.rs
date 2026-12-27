// NPC sight, contact strikes and shots pass a blocking volume that a drawn box stops.
// See: context/lib/entity_model.md §7 (Blocking Volumes) · §7c

use super::*;
use crate::collision::MovingBody;
use crate::collision::moving::CombinedCollisionWorld;
use crate::collision::test_drawn::{BoxSpan, drawn_boxes};
use crate::collision::test_volumes::volume_worlds;
use crate::npc_launch::{Aim, NpcShooter, ShotLaunch};
use crate::weapon_controller::WeaponAim;

const DT: f32 = 1.0 / 60.0;

/// Across the line from an NPC at the origin to a target farther along +X,
/// tall enough to cover any eye.
fn across(x: f32) -> BoxSpan {
    (Vec3::new(x, -3.0, -2.0), Vec3::new(x + 0.1, 4.0, 2.0))
}

fn idle_command() -> SimCommand {
    let released = crate::weapon::FireButtonState {
        pressed: false,
        active: false,
    };
    SimCommand {
        quick_button: Default::default(),
        attack_mode_selector: Default::default(),
        attack_mode_press: None,
        assist_held: false,
        input_tick: 0,
        secondary_button: released,
        activation: postretro_foundation::ActivationInput::default(),
        movement: MovementInput {
            wish_dir: Vec2::ZERO,
            jump_pressed: false,
            dash_pressed: false,
            running: false,
            crouch_intent: false,
            facing_yaw: 0.0,
            facing_pitch: 0.0,
            use_pressed: false,
            drop_pressed: false,
        },
        fire_button: released,
        reload: false,
        firing_slot: 0,
        select_slot: None,
        use_pressed: false,
        drop_pressed: false,
    }
}

/// The health a player at `player_at` has left after half a second of host
/// ticks against an NPC at the origin fighting by `graph`.
fn player_health_after_fight(
    world: &CollisionWorld,
    graph: &BehaviorGraphDescriptor,
    descriptors: &[EntityTypeDescriptor],
    player_at: Vec3,
) -> f32 {
    let mut registry = EntityRegistry::new();
    let pawn = spawn_player(&mut registry, player_at);
    let mut health = registry
        .get_component::<HealthComponent>(pawn)
        .unwrap()
        .clone();
    health.hitbox = Some(Hitbox {
        half_extents: Vec3::new(0.25, 1.0, 0.25),
        offset: Vec3::ZERO,
    });
    registry.set_component(pawn, health).unwrap();
    spawn_enemy(
        &mut registry,
        Vec3::ZERO,
        authored_brain(graph, "strike"),
        50.0,
    );

    let registry = Rc::new(RefCell::new(registry));
    let mut runtime = AiRuntime::deciding_every_tick();
    let mut mover_states = MoverTickStateTable::default();
    let mut touch_system = TouchSystem::default();
    let no_edges = HashMap::new();
    for _ in 0..30 {
        crate::sim::simulate_tick_with_presentation_aim(
            registry.clone(),
            world,
            &HitZoneStore::new(),
            None,
            postretro_collision::EnvironmentView::level_only(0.0),
            false,
            0.0,
            (0.0, 0.0),
            &mut ProgressTracker::new(),
            crate::tick_runner!(&mut runtime),
            &[],
            &mut mover_states,
            &[],
            &idle_command(),
            |_| PostMovementCommand {
                aim_origin: Vec3::ZERO,
                aim_direction: Vec3::NEG_Z,
            },
            DT,
            &mut touch_system,
            &mut Default::default(),
            descriptors,
            0,
            &FactionRegistry::default(),
            &RefCell::new(FactionSentimentState::default()),
            &Default::default(),
            None,
            &no_edges,
            &no_edges,
            None,
            |_, _, _| {},
            |_| {},
            crate::sim::TimingGate::OFF,
        );
    }
    let registry = registry.borrow();
    player_hp(&registry, pawn)
}

#[test]
fn a_contact_strike_lands_through_every_kind_of_volume_and_not_through_a_drawn_box() {
    let graph = standing_attack_graph();
    let fight = |world: &CollisionWorld| {
        player_health_after_fight(world, &graph, &[], Vec3::new(1.0, 0.0, 0.0))
    };
    for (blocks, world) in volume_worlds(across(0.45), &[]) {
        assert_eq!(fight(&world), 92.0, "{blocks:?}: one 8-damage strike");
    }
    assert_eq!(fight(&drawn_boxes(&[across(0.45)])), 100.0);
}

#[test]
fn an_npcs_projectile_reaches_the_player_through_every_kind_of_volume() {
    let graph = standing_projectile_attack_graph("enemy.rifle");
    let descriptors = [projectile_weapon_descriptor(
        "enemy.rifle",
        20.0,
        13.0,
        10_000.0,
    )];
    let fight = |world: &CollisionWorld| {
        player_health_after_fight(world, &graph, &descriptors, Vec3::new(3.0, 0.0, 0.0))
    };
    for (blocks, world) in volume_worlds(across(1.5), &[]) {
        assert_eq!(fight(&world), 87.0, "{blocks:?}: one 13-damage shot");
    }
    assert_eq!(fight(&drawn_boxes(&[across(1.5)])), 100.0);
}

/// How full an NPC's meter for a player 10 m off is after three seconds, and
/// whether it took that player as its target. The meter fills in one second.
fn noticed(world: &CollisionWorld) -> (f32, bool) {
    let mut registry = EntityRegistry::new();
    let player = spawn_player(&mut registry, Vec3::new(10.0, 0.0, 0.0));
    let mut brain = BrainComponent::from_graph(&super::awareness::noticing_graph(1_000.0, 2_000.0));
    brain.schedule_identity = Some(identity_deciding_on(1));
    let npc = spawn_enemy(&mut registry, Vec3::ZERO, brain, 50.0);
    let mut runtime = AiRuntime::new();
    for _ in 0..180 {
        run_ai_tick_with_navigation_and_impact(
            &mut registry,
            &mut runtime,
            DT,
            AiTickInputs {
                mover_nav: crate::nav::MoverNav::none(),
                nav_graph: None,
                collision_world: Some(world),
                descriptors: &[],
                descriptor_generation: 0,
                factions: &FactionRegistry::default(),
                faction_sentiment: &RefCell::new(FactionSentimentState::default()),
                clips: None,
                schedule: Default::default(),
                cpu: None,
            },
            |_| {},
        );
    }
    let brain = registry.get_component::<BrainComponent>(npc).unwrap();
    (
        brain.awareness.value(player),
        brain.acquired_target == Some(player),
    )
}

#[test]
fn an_npc_notices_a_player_through_every_kind_of_volume_and_never_through_a_drawn_box() {
    for (blocks, world) in volume_worlds(across(5.0), &[]) {
        assert!(noticed(&world).1, "{blocks:?}");
    }
    assert_eq!(noticed(&drawn_boxes(&[across(5.0)])), (0.0, false));
}

#[test]
fn a_volume_close_to_the_gun_never_holds_an_npcs_shot_as_a_drawn_box_does() {
    let eye = Vec3::new(0.0, 1.8, 0.0);
    let muzzle = Vec3::new(0.5, 1.2, 0.0);
    let decide = |world: &CollisionWorld| {
        let world = CombinedCollisionWorld::static_only(world, MovingBody::Nobody);
        let shooter = NpcShooter {
            aim: Aim::Aiming { time: 0.0 },
            eye_aim: WeaponAim {
                origin: eye,
                direction: Vec3::X,
            },
            eye,
            // Eight metres from the muzzle, so the direction is exactly +X.
            target_aim: Vec3::new(8.5, 1.2, 0.0),
            world: Some(&world),
            muzzles: vec![("rifle".into(), Some(muzzle))],
        };
        shooter.decide("rifle", 0.15)
    };
    for (leg, span) in [
        ("eye to muzzle", across(0.2)),
        ("ahead of the muzzle", across(1.0)),
    ] {
        for (blocks, world) in volume_worlds(span, &[]) {
            assert_eq!(
                decide(&world),
                ShotLaunch::Launch(WeaponAim {
                    origin: muzzle,
                    direction: Vec3::X,
                }),
                "{leg}, {blocks:?}"
            );
        }
        assert_eq!(decide(&drawn_boxes(&[span])), ShotLaunch::Held, "{leg}");
    }
}
