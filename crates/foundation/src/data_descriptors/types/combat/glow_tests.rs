// Tests: a projectile's glow is each peer's own, and never serialized.

use super::*;
use crate::{FalloffKind, GlowDescriptor, GlowLevel};

fn steady(strength: f32) -> Option<GlowDescriptor> {
    Some(GlowDescriptor::Steady(GlowLevel {
        strength,
        color: crate::GLOW_WHITE,
    }))
}

fn projectile(glow: Option<GlowDescriptor>, follow_glow: bool) -> ProjectileDescriptor {
    ProjectileDescriptor {
        speed: 20.0,
        radius: 0.1,
        lifetime_ms: 1000.0,
        visual: ProjectileVisual {
            body: ProjectileBodyVisual::Model {
                model: "rocket.gltf".to_string(),
                glow,
            },
            trail: None,
            light: Some(ProjectileLight {
                color: [1.0, 0.5, 0.2],
                intensity: 2.0,
                falloff_range: 6.0,
                falloff_model: FalloffKind::Linear,
                follow_glow,
            }),
            impact_light: None,
        },
        ghost: false,
    }
}

fn sprite() -> ProjectileDescriptor {
    let mut sprite = projectile(None, false);
    sprite.visual.body = serde_json::from_value(serde_json::json!({
        "kind": "sprite",
        "sprite": "bolt.png",
    }))
    .unwrap();
    sprite
}

#[test]
fn a_projectile_serializes_without_its_glow() {
    let glowing = projectile(steady(2.0), true);
    let json = serde_json::to_string(&glowing).unwrap();
    assert_eq!(
        json,
        serde_json::to_string(&projectile(None, false)).unwrap()
    );
    let decoded: ProjectileDescriptor = serde_json::from_str(&json).unwrap();
    assert_eq!(decoded, projectile(None, false));
}

#[test]
fn stripping_leaves_the_same_projectile_without_a_glow() {
    let mut stripped = projectile(steady(2.0), true);
    stripped.strip_glow();
    assert_eq!(stripped, projectile(None, false));
}

#[test]
fn a_host_projectile_keeps_this_peers_glow_where_it_can_hold_one() {
    let host = projectile(None, false);
    let local = projectile(steady(2.0), true);
    let kept = |mut host: ProjectileDescriptor, local: Option<&ProjectileDescriptor>| {
        host.keep_local_glow(local);
        host
    };
    assert_eq!(kept(host.clone(), Some(&local)), local);
    // A host's own glow is never this peer's.
    assert_eq!(kept(local.clone(), Some(&host)), host);
    assert_eq!(kept(local.clone(), None), host);
    // A sprite body holds no glow, so nothing follows one.
    assert_eq!(kept(sprite(), Some(&local)), sprite());
    // A light the local projectile lacks stays steady.
    let mut unlit = local.clone();
    unlit.visual.light = None;
    assert_eq!(kept(host, Some(&unlit)), projectile(steady(2.0), false));
}

#[test]
fn comparing_but_for_glow_still_sees_every_other_field() {
    let base = projectile(None, false);
    assert!(base.same_but_glow(&projectile(steady(2.0), true)));
    assert!(sprite().same_but_glow(&sprite()));
    let edits: [fn(&mut ProjectileDescriptor); 10] = [
        |p| p.speed = 21.0,
        |p| p.radius = 0.2,
        |p| p.lifetime_ms = 900.0,
        |p| p.ghost = true,
        |p| p.visual.body = sprite().visual.body,
        |p| {
            p.visual.body = ProjectileBodyVisual::Model {
                model: "shell.gltf".to_string(),
                glow: None,
            }
        },
        |p| p.visual.light = None,
        |p| p.visual.light.as_mut().unwrap().intensity = 3.0,
        |p| p.visual.light.as_mut().unwrap().falloff_model = FalloffKind::InverseSquared,
        |p| {
            p.visual.trail =
                Some(serde_json::from_value(serde_json::json!({ "sprite": "puff.png" })).unwrap())
        },
    ];
    for (index, edit) in edits.into_iter().enumerate() {
        let mut edited = projectile(steady(2.0), true);
        edit(&mut edited);
        assert!(!base.same_but_glow(&edited), "edit {index}");
        assert!(!edited.same_but_glow(&base), "edit {index} reversed");
        let only_ghost = edited.ghost != base.ghost;
        assert_eq!(
            base.same_but_glow_and_ghost(&edited),
            only_ghost,
            "edit {index}"
        );
    }
}
