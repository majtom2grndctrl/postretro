// What a player's shadow and reflection do past a swap.

use std::collections::HashMap;

use postretro_entities::Transform;
use postretro_entities::components::mesh::{
    ActionClip, ActionLayer, AnimationState, LocomotionDirection, ZeroPhaseStates,
    switch_animation_state,
};
use postretro_model::ClipMetadata;
use postretro_model::sample_params::{FadeSource, MeshSampleParams};

use super::*;
use crate::scripting_systems::mesh_anim::{AnimResult, animate_entity};

pub(in crate::seam_carry) const BODY: &str = "models/body.gltf";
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
pub(in crate::seam_carry) fn body(
    registry: &mut EntityRegistry,
    model: &str,
    idle: usize,
    run: usize,
) -> EntityId {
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

pub(in crate::seam_carry) fn animation(
    registry: &EntityRegistry,
    pawn: EntityId,
) -> &MeshAnimation {
    let mesh = registry.get_component::<MeshComponent>(pawn).unwrap();
    mesh.animation.as_ref().unwrap()
}

fn edit(registry: &mut EntityRegistry, pawn: EntityId, edit: impl FnOnce(&mut MeshAnimation)) {
    let mesh = registry.get_component_value_mut(pawn, ComponentKind::Mesh);
    let Ok(ComponentValue::Mesh(mesh)) = mesh else {
        panic!("a body");
    };
    edit(mesh.animation.as_mut().unwrap());
}

/// `pawn` as it is drawn at `now`.
fn drawn(registry: &EntityRegistry, pawn: EntityId, now: f64) -> AnimResult {
    let animation = animation(registry, pawn);
    let state = &animation.current_state;
    let clip = animation.states[state].clip_index.unwrap();
    let tables = tables();
    let table = tables.get(&ModelHandle::from(BODY)).unwrap();
    let phase = instance_phase(pawn.to_raw(), table.duration(clip).unwrap());
    animate_entity(animation, now, animation.loop_phase(state, phase)).expect("a usable state")
}

/// How far into its stride `pawn` is drawn at `now`.
fn drawn_at(registry: &EntityRegistry, pawn: EntityId, now: f64) -> f32 {
    let primary = drawn(registry, pawn, now).sample.primary;
    primary.time.rem_euclid(STRIDE)
}

/// `pawn` enters `state` at `at`.
fn enter(registry: &mut EntityRegistry, pawn: EntityId, state: &str, at: f64) {
    switch_animation_state(registry, pawn, state);
    edit(registry, pawn, |animation| {
        animation.entered_at = Some(at);
        animation.rebase_time = Some(at);
    });
}

/// A body part-way through a run it began at 5 s.
pub(in crate::seam_carry) fn running(registry: &mut EntityRegistry) -> EntityId {
    let pawn = body(registry, BODY, 0, 1);
    enter(registry, pawn, "run", 5.0);
    edit(registry, pawn, |animation| {
        animation.locomotion_direction = LocomotionDirection::Backward;
    });
    pawn
}

/// The two clips a fade blends, and how far into each.
fn legs(sample: &MeshSampleParams) -> [(usize, f32); 2] {
    let Some(FadeSource::Clip(from)) = sample.fade.map(|fade| fade.from) else {
        panic!("a fade out of a clip");
    };
    [from, sample.primary].map(|leg| (leg.clip_index, leg.time))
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

// A loop goes on from the point it was drawn at, and a clip played once from its
// start.
#[test]
fn a_body_goes_on_fading_from_and_into_what_it_was() {
    for (from, into) in [("run", "idle"), ("idle", "run")] {
        let mut registry = EntityRegistry::new();
        let once = |registry: &mut EntityRegistry, pawn| {
            edit(registry, pawn, |animation| {
                animation.states.get_mut("idle").unwrap().looping = false;
            });
        };
        let left = body(&mut registry, BODY, 0, 1);
        once(&mut registry, left);
        enter(&mut registry, left, from, 5.0);
        enter(&mut registry, left, into, 7.0);
        let carried = CarriedAnimation::of(&registry, left).unwrap();
        let before = legs(&drawn(&registry, left, 7.05).sample);
        let heir = body(&mut registry, BODY, 0, 1);
        once(&mut registry, heir);
        carried.hand_to(heir, &mut registry, &tables());
        let after = legs(&drawn(&registry, heir, 7.05).sample);
        for (before, after) in before.into_iter().zip(after) {
            assert_eq!(before.0, after.0, "out of {from}");
            let off = (before.1 - after.1).abs();
            assert!(off < 1e-4, "{off} s off, out of {from}");
        }
    }
}

// A fade cut short blends out of a pose kept for the body that is gone.
#[test]
fn a_body_whose_fade_was_cut_short_plays_what_it_entered_alone() {
    let mut registry = EntityRegistry::new();
    let left = body(&mut registry, BODY, 0, 1);
    enter(&mut registry, left, "idle", 1.0);
    enter(&mut registry, left, "run", 5.0);
    enter(&mut registry, left, "idle", 5.05);
    assert!(drawn(&registry, left, 5.1).capture.is_some());
    let carried = CarriedAnimation::of(&registry, left).unwrap();
    let heir = body(&mut registry, BODY, 0, 1);
    carried.hand_to(heir, &mut registry, &tables());
    let after = drawn(&registry, heir, 5.1);
    assert_eq!(animation(&registry, heir).current_state, "idle");
    assert_eq!(after.sample.fade, None);
    assert!(after.capture.is_none());
}

#[test]
fn a_body_keeps_what_its_own_level_says_of_it() {
    let mut registry = EntityRegistry::new();
    let left = running(&mut registry);
    edit(&mut registry, left, |animation| {
        animation.action = ActionLayer::playing(ActionClip {
            clip_index: 1,
            time: 0.2,
            looping: false,
        });
    });
    let carried = CarriedAnimation::of(&registry, left).unwrap();
    let heir = body(&mut registry, BODY, 0, 1);
    let of_its_level = |animation: &mut MeshAnimation| {
        animation.default_state = "run".into();
        animation.speed_scale = false;
        animation.zero_phase_states = ZeroPhaseStates::of(["idle"]);
        animation.declares_glow = true;
    };
    edit(&mut registry, heir, of_its_level);
    carried.hand_to(heir, &mut registry, &tables());
    let own = animation(&registry, heir);
    assert_eq!(own.default_state, "run");
    assert!(!own.speed_scale);
    assert!(own.zero_phase_states.contains("idle"));
    assert!(own.declares_glow);
    assert_eq!(own.action.blend(), None);
}

#[test]
fn a_body_whose_level_has_no_clip_for_its_state_starts_over() {
    let mut registry = EntityRegistry::new();
    let left = running(&mut registry);
    let carried = CarriedAnimation::of(&registry, left).unwrap();
    let heir = body(&mut registry, BODY, 0, 1);
    edit(&mut registry, heir, |animation| {
        animation.states.get_mut("run").unwrap().clip_index = None;
    });
    carried.hand_to(heir, &mut registry, &tables());
    assert_eq!(animation(&registry, heir).current_state, "idle");
}
