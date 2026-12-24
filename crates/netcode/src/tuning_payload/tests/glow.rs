// Tests: glow and `followGlow` never ride the tuning payload.

use super::*;
use postretro_foundation::{
    AttackModeDescriptor, FalloffKind, GlowDescriptor, GlowLevel, ProjectileBodyVisual,
    ProjectileDescriptor, ProjectileLight, ProjectileVisual,
};

fn projectile(strength: Option<f32>) -> ProjectileDescriptor {
    ProjectileDescriptor {
        speed: 30.0,
        radius: 0.1,
        lifetime_ms: 2_000.0,
        visual: ProjectileVisual {
            body: ProjectileBodyVisual::Model {
                model: "models/rocket.glb".to_string(),
                glow: strength.map(|strength| {
                    GlowDescriptor::Steady(GlowLevel {
                        strength,
                        color: [1.0, 0.4, 0.1],
                    })
                }),
            },
            trail: None,
            light: Some(ProjectileLight {
                color: [1.0, 0.5, 0.2],
                intensity: 2.0,
                falloff_range: 6.0,
                falloff_model: FalloffKind::Linear,
                follow_glow: strength.is_some(),
            }),
            impact_light: None,
        },
        ghost: false,
    }
}

/// `full_payload`'s pawn with slot 2, and a mode it lists, firing a projectile
/// that glows at `strength` with a light following it.
fn payload(strength: Option<f32>) -> TuningPayload {
    let mut wieldables = weapon_slots();
    let row = wieldables[2].as_mut().unwrap();
    row.resolution = ResolutionMode::Projectile;
    row.pellet_count = 1;
    row.projectile = Some(projectile(strength));
    let mut mode: AttackModeDescriptor =
        serde_json::from_value(serde_json::json!({ "name": "shell" })).unwrap();
    mode.projectile = Some(projectile(strength));
    row.modes = vec![mode];
    row.mode_numbers = vec![1];
    TuningPayload::new(Some(movement_descriptor()), wieldables, host_environment())
        .with_spawn_active_slot(2)
}

// The host strips it, so a glow edit resends no tuning and rebuilds no pawn.
#[test]
fn projectile_glow_and_follow_glow_encode_the_same_tuning() {
    let dark = payload(None);
    let encoded = encode_tuning_payload(&dark);
    for strength in [0.0, 2.0] {
        let glowing = payload(Some(strength));
        assert_eq!(glowing, dark, "the canonical payload drops the glow");
        assert!(glowing.same_pawn_tuning(&dark));
        assert_eq!(encode_tuning_payload(&glowing), encoded);
    }
    assert_eq!(decode_tuning_payload(&encoded).unwrap(), dark);
    let text = String::from_utf8(encoded).unwrap();
    assert!(!text.to_lowercase().contains("glow"), "{text}");
}

// A peer that sent the fields anyway plants nothing in the client's tuning.
#[test]
fn a_forged_glow_is_dropped_on_decode() {
    let dark = payload(None);
    let mut forged: serde_json::Value =
        serde_json::from_slice(&encode_tuning_payload(&dark)).unwrap();
    let visual = &mut forged["wieldables"][2]["projectile"]["visual"];
    visual["body"]["glow"] = serde_json::json!({ "kind": "steady", "strength": 9.0 });
    visual["light"]["followGlow"] = serde_json::Value::Bool(true);
    let decoded = decode_tuning_payload(&serde_json::to_vec(&forged).unwrap()).unwrap();
    assert_eq!(decoded, dark);
}
