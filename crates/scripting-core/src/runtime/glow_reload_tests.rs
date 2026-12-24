// Tests: hot reload of a declared glow. A weapon's applies to live weapons at
// once; a mesh's or a state's waits for the next level load, as the rest of
// `mesh` does. A projectile's applies unless its model changes too.
// See: context/lib/boot_sequence.md §6 (Hot reload)

use postretro_foundation::{GLOW_WHITE, GlowDescriptor, GlowLevel, WeaponGlowDescriptor};

use super::defer_visual_asset_descriptor_refreshes;
use super::viewmodel_motion_reload_tests::Reloads;
use crate::data_descriptors::{
    AnimationState, InterruptPolicy, MeshDescriptor, ProjectileBodyVisual,
};

fn steady(strength: f32) -> GlowDescriptor {
    GlowDescriptor::Steady(GlowLevel {
        strength,
        color: GLOW_WHITE,
    })
}

// The engine reads a live weapon's glow from its committed descriptor, by name.
#[test]
fn reload_of_a_weapon_glow_commits_at_once() {
    let mut reloads = Reloads::start("", "");
    assert_eq!(reloads.committed_rifle().glow, None);
    for strength in [2.0, 0.0] {
        reloads.commit(
            &format!("glow: glow.steady({{ strength: {strength} }}),"),
            "",
        );
        assert_eq!(
            reloads.committed_rifle().glow,
            Some(WeaponGlowDescriptor::Plain(steady(strength)))
        );
    }
    reloads.commit("", "");
    assert_eq!(reloads.committed_rifle().glow, None);
}

#[test]
fn reload_of_a_mesh_glow_waits_for_the_next_level_load() {
    let reloads = Reloads::start("", "");
    let base = reloads.committed_entity();
    let prop = |glow| {
        let mut entity = base.clone();
        entity.mesh = Some(MeshDescriptor {
            model: "prop.gltf".to_string(),
            shadow_only: false,
            attachments: Default::default(),
            shadow_bias_scale: 1.0,
            animations: Default::default(),
            default_state: None,
            locomotion: None,
            mounts: None,
            glow,
        });
        entity
    };
    let old = [prop(Some(steady(1.0)))];
    let mut next = vec![prop(Some(steady(2.0)))];
    assert!(defer_visual_asset_descriptor_refreshes(&old, &mut next));
    assert_eq!(next[0], old[0], "the installed glow stays in use");
}

#[test]
fn reload_of_a_states_glow_waits_for_the_next_level_load() {
    let reloads = Reloads::start("", "");
    let base = reloads.committed_entity();
    let prop = |glow| {
        let idle = AnimationState {
            clip: "idle".to_string(),
            looping: true,
            crossfade_ms: 0.0,
            interrupt: InterruptPolicy::Smooth,
            travel_speed: None,
            max_playback_rate: None,
            scale_with_speed: true,
            playback_rate: None,
            clip_index: None,
            glow,
        };
        let mut entity = base.clone();
        entity.mesh = Some(MeshDescriptor {
            model: "prop.gltf".to_string(),
            shadow_only: false,
            attachments: Default::default(),
            shadow_bias_scale: 1.0,
            animations: [("idle".to_string(), idle)].into_iter().collect(),
            default_state: Some("idle".to_string()),
            locomotion: None,
            mounts: None,
            glow: None,
        });
        entity
    };
    let old = [prop(Some(steady(1.0)))];
    let mut next = vec![prop(Some(steady(2.0)))];
    assert!(defer_visual_asset_descriptor_refreshes(&old, &mut next));
    assert_eq!(next[0], old[0], "the installed glow stays in use");
}

/// Weapon fields for a projectile whose `model` body glows. They override the
/// harness's hitscan resolution.
fn launcher(model: &str, strength: f32, follow: bool) -> String {
    format!(
        r#"resolution: "projectile", projectile: {{ speed: 20, radius: 0.1, lifetimeMs: 1000, visual: {{
            body: {{ kind: "model", model: "{model}", glow: glow.steady({{ strength: {strength} }}) }},
            light: {{ color: [1, 1, 1], intensity: 2, falloffRange: 6, followGlow: {follow} }},
        }} }},"#
    )
}

/// A mod whose installed rifle is `launcher(..)`. New projectile assets wait for
/// a level load, the first commit's included.
fn launching(launcher: &str) -> Reloads {
    let mut reloads = Reloads::start(launcher, "");
    reloads.load_level();
    reloads
}

/// The committed body's model and glow, and whether its light follows.
fn committed_body(reloads: &Reloads) -> (String, Option<GlowDescriptor>, bool) {
    let visual = reloads
        .committed_rifle()
        .projectile
        .expect("the rifle fires a projectile")
        .visual;
    let ProjectileBodyVisual::Model { model, .. } = &visual.body else {
        panic!("the body is a model");
    };
    (
        model.clone(),
        visual.body.glow().cloned(),
        visual
            .light
            .expect("the projectile has a light")
            .follow_glow,
    )
}

#[test]
fn reload_of_a_projectile_glow_or_follow_glow_commits_at_once() {
    let mut reloads = launching(&launcher("a.gltf", 1.0, false));
    let committed = |strength, follow| ("a.gltf".to_string(), Some(steady(strength)), follow);
    assert_eq!(committed_body(&reloads), committed(1.0, false));

    reloads.commit(&launcher("a.gltf", 2.0, false), "");
    assert_eq!(committed_body(&reloads), committed(2.0, false));

    reloads.commit(&launcher("a.gltf", 2.0, true), "");
    assert_eq!(committed_body(&reloads), committed(2.0, true));
}

#[test]
fn reload_of_a_projectile_glow_with_its_model_waits_for_the_next_level_load() {
    let mut reloads = launching(&launcher("a.gltf", 1.0, false));

    reloads.commit(&launcher("b.gltf", 2.0, true), "");

    assert_eq!(
        committed_body(&reloads),
        ("a.gltf".to_string(), Some(steady(1.0)), false)
    );

    reloads.load_level();
    assert_eq!(
        committed_body(&reloads),
        ("b.gltf".to_string(), Some(steady(2.0)), true)
    );
}
