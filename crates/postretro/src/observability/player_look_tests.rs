// The way a headless player faces, tick by tick: the facing they spawned with,
// the runspec's aims, and a teleporter's turn between them.
// See: context/lib/testing_guide.md · context/lib/movement.md §6

use std::f32::consts::{FRAC_PI_2, FRAC_PI_3};

use postretro_entities::components::player_movement::PlayerMovementComponent;
use postretro_entities::{Component, ComponentValue, EntityId};
use postretro_foundation::{LifeStateProfile, enter_life_state};
use postretro_level_format::environment_volumes::{EnvironmentBrush, EnvironmentPlane};
use postretro_level_format::teleporters::{TeleportMode, TeleporterRecord, TeleportersSection};
use postretro_physics::teleporters::Teleporters;
use serde_json::json;

use super::*;
use crate::App;
use crate::observability::player_test_fixtures::{
    commands, give, launcher, player_facing, rocket, run_ticks, script_ctx,
};

/// What a tick leaves: the look the dump and a capture's pitch read, the pawn's
/// own yaw a capture turns with, and the heading of any rocket in flight.
#[derive(Debug, Clone, Copy)]
struct Faced {
    look: (f32, f32),
    pawn_yaw: f32,
    rocket: Option<Vec3>,
}

fn faced(app: &mut App, pawn: EntityId, entries: serde_json::Value, ticks: u32) -> Vec<Faced> {
    let mut faced = Vec::new();
    run_ticks(app, &commands(entries), ticks, |_, tick_loop, ctx| {
        let registry = ctx.registry.borrow();
        let transform = registry.get_component::<Transform>(pawn).unwrap();
        faced.push(Faced {
            look: tick_loop.player_look().pitch_yaw(),
            pawn_yaw: transform.rotation.to_euler(glam::EulerRot::YXZ).0,
            rocket: rocket(&registry).map(|(_, heading)| heading),
        });
    });
    faced
}

fn assert_faces(faced: &Faced, pitch: f32, yaw: f32, when: &str) {
    let close = |got: f32, want: f32| (got - want).abs() < 1.0e-5;
    assert!(
        close(faced.look.0, pitch) && close(faced.look.1, yaw) && close(faced.pawn_yaw, yaw),
        "{when}: {faced:?}, want pitch {pitch}, yaw {yaw}"
    );
}

/// Puts a teleporter over the player, who is already in it, that turns them by
/// `turn` and sets them down clear of it.
fn teleport_from_spawn(app: &mut App, turn: f32) {
    let (min, max) = (Vec3::new(-2.0, 0.0, -2.0), Vec3::new(2.0, 4.0, 2.0));
    let planes = [Vec3::X, Vec3::Y, Vec3::Z]
        .into_iter()
        .flat_map(|normal| {
            [(normal, normal.dot(max)), (-normal, -normal.dot(min))].map(|(normal, distance)| {
                EnvironmentPlane {
                    normal: normal.to_array(),
                    distance,
                }
            })
        })
        .collect();
    let section = TeleportersSection {
        teleporters: vec![TeleporterRecord {
            source_entity: 1,
            mode: TeleportMode::Seamless,
            enabled_on_spawn: true,
            brushes: vec![EnvironmentBrush {
                aabb_min: min.to_array(),
                aabb_max: max.to_array(),
                planes,
            }],
            destination_origin: [20.0, 0.0, 10.0],
            destination_yaw: turn,
            landmark_origin: [0.0; 3],
            landmark_yaw: 0.0,
            arrival_sound: String::new(),
            on_teleport: String::new(),
        }],
    };
    app.collision_world.teleporters = Teleporters::from_section(&section);
}

#[test]
fn facing_stays_as_spawned_in_a_run_that_never_aims() {
    let (mut app, pawn) = player_facing(FRAC_PI_3);
    let entries = json!([{ "tick": 2, "movement": { "wish_dir": [0, 1] } }]);
    let faced = faced(&mut app, pawn, entries, 30);
    for (tick, faced) in faced.iter().enumerate() {
        assert_faces(faced, 0.0, FRAC_PI_3, &format!("tick {tick}"));
    }
    // The heading is what they walk along.
    let ctx = script_ctx(&app);
    let registry = ctx.registry.borrow();
    let at = registry.get_component::<Transform>(pawn).unwrap().position;
    let walked = Vec3::new(at.x, 0.0, at.z).normalize();
    let ahead = Vec3::new(-FRAC_PI_3.sin(), 0.0, -FRAC_PI_3.cos());
    assert!((walked - ahead).length() < 1.0e-3, "{walked}");
}

#[test]
fn facing_before_any_tick_is_the_spawns_and_level() {
    let (app, _) = player_facing(FRAC_PI_3);
    let ctx = script_ctx(&app);
    let look = PlayerLook::at_spawn(&ctx.registry.borrow());
    let (pitch, yaw) = look.pitch_yaw();
    assert_eq!(pitch, 0.0);
    assert!((yaw - FRAC_PI_3).abs() < 1.0e-6, "{yaw}");
}

#[test]
fn facing_turns_in_the_step_of_the_first_aim() {
    let (mut app, pawn) = player_facing(FRAC_PI_3);
    let entries = json!([
        { "tick": 0 },
        { "tick": 30, "aim": { "yaw_deg": -90, "pitch_deg": 20 } },
        { "tick": 32, "movement": { "wish_dir": [1, 0] } },
    ]);
    let faced = faced(&mut app, pawn, entries, 40);
    for (tick, faced) in faced.iter().enumerate() {
        let (pitch, yaw) = match tick {
            0..30 => (0.0, FRAC_PI_3),
            _ => (20.0_f32.to_radians(), -FRAC_PI_2),
        };
        assert_faces(faced, pitch, yaw, &format!("tick {tick}"));
    }
}

// The turn lasts through later entries, in the view and in a shot, until one
// aims.
#[test]
fn facing_keeps_a_teleporters_turn_until_the_next_aim() {
    let (mut app, pawn) = player_facing(0.0);
    teleport_from_spawn(&mut app, FRAC_PI_2);
    let ctx = script_ctx(&app);
    give(&mut ctx.registry.borrow_mut(), pawn, 0, &launcher(|_| {}));
    let entries = json!([
        { "tick": 0, "aim": { "yaw_deg": 30, "pitch_deg": 10 } },
        { "tick": 5, "fire": true },
        { "tick": 6 },
        { "tick": 30, "aim": { "yaw_deg": -45, "pitch_deg": 0 } },
    ]);
    let faced = faced(&mut app, pawn, entries, 40);
    let at = ctx
        .registry
        .borrow()
        .get_component::<Transform>(pawn)
        .unwrap()
        .position;
    assert!(at.x > 15.0, "the teleporter took them: {at}");

    let (pitch, turned) = (10.0_f32.to_radians(), 30.0_f32.to_radians() + FRAC_PI_2);
    for (tick, faced) in faced.iter().enumerate() {
        let (pitch, yaw) = match tick {
            0..30 => (pitch, turned),
            _ => (0.0, -45.0_f32.to_radians()),
        };
        assert_faces(faced, pitch, yaw, &format!("tick {tick}"));
    }
    let shot = faced[5].rocket.expect("a rocket flies");
    let along = Vec3::new(
        -turned.sin() * pitch.cos(),
        pitch.sin(),
        -turned.cos() * pitch.cos(),
    );
    assert!((shot - along).length() < 1.0e-5, "{shot} along {along}");
}

// As play's own look does, and not made up for once they may look again.
#[test]
fn facing_ignores_an_aim_while_the_life_state_forbids_looking() {
    let (mut app, pawn) = player_facing(FRAC_PI_3);
    let ctx = script_ctx(&app);
    let look = |look| LifeStateProfile {
        look,
        ..Default::default()
    };
    let enter = |state, profile: LifeStateProfile| {
        let mut registry = ctx.registry.borrow_mut();
        let Ok(ComponentValue::PlayerMovement(movement)) =
            registry.get_component_value_mut(pawn, PlayerMovementComponent::KIND)
        else {
            panic!("the pawn moves");
        };
        enter_life_state(movement, state, &profile, 1);
    };
    let aim = json!([{ "tick": 0, "aim": { "yaw_deg": -90, "pitch_deg": 20 } }]);
    enter(1, look(false));
    for (tick, faced) in faced(&mut app, pawn, aim.clone(), 5).iter().enumerate() {
        assert_faces(faced, 0.0, FRAC_PI_3, &format!("tick {tick}"));
    }
    enter(2, look(true));
    let turned = faced(&mut app, pawn, aim, 1);
    assert_faces(&turned[0], 20.0_f32.to_radians(), -FRAC_PI_2, "may look");
}
