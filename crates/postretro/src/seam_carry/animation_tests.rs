// What a player's shadow and reflection do past a swap.

use std::collections::HashMap;

use postretro_entities::Transform;
use postretro_entities::components::mesh::{
    AnimationState, LocomotionDirection, switch_animation_state,
};
use postretro_model::ClipMetadata;

use super::*;
use crate::scripting_systems::mesh_anim::animate_entity;

const BODY: &str = "models/body.gltf";
const STRIDE: f32 = 0.75;

fn state(clip: &str, clip_index: usize) -> AnimationState {
    AnimationState {
        clip: clip.into(),
        looping: true,
        crossfade_ms: 100.0,
        interrupt: Default::default(),
        travel_speed: None,
        max_playback_rate: None,
        scale_with_speed: true,
        playback_rate: None,
        clip_index: Some(clip_index),
        glow: None,
    }
}

/// A body whose level has its clips at `idle` and `run` in the model.
fn body(registry: &mut EntityRegistry, model: &str, idle: usize, run: usize) -> EntityId {
    let states = HashMap::from([
        ("idle".to_owned(), state("idle", idle)),
        ("run".to_owned(), state("run", run)),
    ]);
    let pawn = registry.spawn(Transform::default());
    let animation = MeshAnimation::new(states, "idle".into());
    let mesh = MeshComponent::animated(model.into(), animation);
    registry.set_component(pawn, mesh).unwrap();
    pawn
}

fn tables() -> MeshClipTables {
    let clip = |name: &str, duration| ClipMetadata {
        name: name.into(),
        duration,
    };
    let clips = [clip("idle", 2.0), clip("run", STRIDE), clip("run", STRIDE)];
    let mut tables = MeshClipTables::new();
    tables.insert_with_bounds(ModelHandle::from(BODY), &clips, Default::default());
    tables
}

fn animation(registry: &EntityRegistry, pawn: EntityId) -> &MeshAnimation {
    let mesh = registry.get_component::<MeshComponent>(pawn).unwrap();
    mesh.animation.as_ref().unwrap()
}

/// How far into its stride `pawn` is drawn at `now`.
fn drawn_at(registry: &EntityRegistry, pawn: EntityId, now: f64) -> f32 {
    let animation = animation(registry, pawn);
    let phase = animation.loop_phase("run", instance_phase(pawn.to_raw(), STRIDE));
    let drawn = animate_entity(animation, now, phase).expect("a usable state");
    drawn.sample.primary.time.rem_euclid(STRIDE)
}

/// A body part-way through a run it began at 5 s.
fn running(registry: &mut EntityRegistry) -> EntityId {
    let pawn = body(registry, BODY, 0, 1);
    switch_animation_state(registry, pawn, "run");
    let mesh = registry.get_component_value_mut(pawn, ComponentKind::Mesh);
    let Ok(ComponentValue::Mesh(mesh)) = mesh else {
        panic!("a body");
    };
    let animation = mesh.animation.as_mut().unwrap();
    animation.entered_at = Some(5.0);
    animation.rebase_time = Some(5.0);
    animation.locomotion_direction = LocomotionDirection::Backward;
    pawn
}

#[test]
fn a_body_runs_on_in_the_stride_it_was_in() {
    let mut registry = EntityRegistry::new();
    let left = running(&mut registry);
    let carried = CarriedAnimation::of(&registry, left).unwrap();
    let before = drawn_at(&registry, left, 7.1);
    let heir = body(&mut registry, BODY, 0, 2);
    carried.hand_to(heir, &mut registry, &tables());

    let own = animation(&registry, heir);
    assert_eq!(own.current_state, "run");
    assert_eq!(own.states["run"].clip_index, Some(2), "its own level's");
    assert_eq!(own.locomotion_direction, LocomotionDirection::Backward);
    let off = (drawn_at(&registry, heir, 7.1) - before).rem_euclid(STRIDE);
    assert!(off.min(STRIDE - off) < 1e-3, "{off} s off its stride");
}

#[test]
fn a_body_in_another_model_starts_over() {
    let mut registry = EntityRegistry::new();
    let left = running(&mut registry);
    let carried = CarriedAnimation::of(&registry, left).unwrap();
    let heir = body(&mut registry, "models/other.gltf", 0, 1);
    carried.hand_to(heir, &mut registry, &tables());
    assert_eq!(animation(&registry, heir).current_state, "idle");
    assert_eq!(animation(&registry, heir).entered_at, None);
}
