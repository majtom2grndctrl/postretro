// The warning for a strike that body spacing keeps off every player the mod
// declares.
// See: context/lib/entity_model.md §7c

use super::*;
use postretro_foundation::HealthDescriptor;
use postretro_physics::movement::body_spacing::{BodySize, min_body_distance};

const HALF_WIDTH: f32 = 0.2;

/// A player class kept `spacing` metres off, its capsule 0.4 m in radius.
fn player_class(name: &str, spacing: Option<f32>) -> EntityTypeDescriptor {
    let mut movement = player_movement_descriptor();
    movement.shared.spacing_radius = spacing;
    let health: HealthDescriptor = serde_json::from_value(json!({
        "max": 100,
        "hitbox": { "halfExtents": [HALF_WIDTH, 1.0, HALF_WIDTH], "offset": [0, 0, 0] },
    }))
    .unwrap();
    EntityTypeDescriptor {
        canonical_name: Some(name.to_string()),
        movement: Some(movement),
        health: Some(health),
        weapon: None,
        ..projectile_weapon_descriptor(name, 1.0, 1.0, 1.0)
    }
}

/// The least reach that touches a player kept `spacing` off a fixture enemy.
fn least_reach(spacing: Option<f32>) -> f32 {
    let player = BodySize::player(0.4).reaching(spacing);
    min_body_distance(player, BodySize::npc(0.35)) - HALF_WIDTH
}

/// The unreachable-strike warnings of a mod declaring `players`, over one bind,
/// more ticks, and a reload.
fn warnings(reach: f32, players: &[EntityTypeDescriptor]) -> [Vec<String>; 3] {
    let capture = LogCapture::start();
    let (mut scene, _) = jab_at_half(swinging(1000.0, claw(json!({ "reach": reach }))));
    scene.descriptors = players.to_vec();
    [(1, 0), (5, 0), (1, 1)].map(|(ticks, generation)| {
        capture.clear();
        for _ in 0..ticks {
            tick_on(&mut scene, &CollisionWorld::new(), AiRun::Run, generation);
        }
        capture
            .records()
            .into_iter()
            .map(|record| record.message)
            .filter(|message| message.contains("touches no player"))
            .collect()
    })
}

#[test]
fn a_strike_no_player_can_stand_in_warns_once_a_bind_naming_the_reach_it_needs() {
    for spacing in [None, Some(0.9)] {
        let least = least_reach(spacing);
        let players = [player_class("player", spacing)];
        let [bind, later, reload] = warnings(least - 0.01, &players);
        for logged in [&bind, &reload] {
            assert_eq!(logged.len(), 1, "spacing {spacing:?}: {logged:?}");
            let needed = (least * 100.0).ceil() / 100.0;
            for part in ["`brute`", "`jab`", &format!("at least {needed:.2} m")] {
                assert!(logged[0].contains(part), "lacks {part}: {}", logged[0]);
            }
        }
        assert!(later.is_empty(), "{later:?}");
        for logged in warnings(least + 0.01, &players) {
            assert!(logged.is_empty(), "a centimetre past: {logged:?}");
        }
    }
}

#[test]
fn a_strike_that_reaches_one_declared_player_is_silent() {
    let players = [
        player_class("giant", Some(1.6)),
        player_class("scout", None),
    ];
    for logged in warnings(least_reach(None) + 0.01, &players) {
        assert!(logged.is_empty(), "{logged:?}");
    }
    let [bind, ..] = warnings(least_reach(None) - 0.01, &players);
    assert_eq!(bind.len(), 1, "past neither");
}
