// Fades through switches and restarts made before a frame renders.
// See: context/lib/scripting.md §10.3 (Mesh Animation)

use super::test_support::{spawn_animated, usable_state};
use super::*;
use crate::components::mesh::MeshComponent;
use crate::registry::{EntityId, EntityRegistry};

/// An entity in `attack`, and `walk` and `run` to switch it to, the second
/// under `run_interrupt`.
fn attacking(run_interrupt: InterruptPolicy) -> (EntityRegistry, EntityId) {
    let mut reg = EntityRegistry::new();
    let id = spawn_animated(&mut reg);
    let mut mesh = reg.get_component::<MeshComponent>(id).unwrap().clone();
    let states = &mut mesh.animation.as_mut().unwrap().states;
    states.insert("walk".into(), usable_state("walk_clip", true, 2));
    let mut run = usable_state("run_clip", true, 3);
    run.interrupt = run_interrupt;
    states.insert("run".into(), run);
    reg.set_component(id, mesh).unwrap();
    resolve_pending_animation_stamps(&mut reg, 1.0);
    switch_animation_state(&mut reg, id, "attack");
    (reg, id)
}

fn animation(reg: &EntityRegistry, id: EntityId) -> MeshAnimation {
    let mesh = reg.get_component::<MeshComponent>(id).unwrap();
    mesh.animation.clone().unwrap()
}

// Regression: the second switch of a tick dropped the fade the first had begun,
// and the body popped out of the pose on screen.
#[test]
fn a_second_switch_in_a_tick_keeps_the_fade_out_of_the_rendered_pose() {
    let (mut reg, id) = attacking(InterruptPolicy::Smooth);
    resolve_pending_animation_stamps(&mut reg, 2.0);
    resolve_pending_animation_stamps(&mut reg, 3.0);
    switch_animation_state(&mut reg, id, "walk");
    switch_animation_state(&mut reg, id, "run");
    let anim = animation(&reg, id);
    assert_eq!(anim.current_state, "run");
    assert_eq!(anim.previous_state.as_deref(), Some("attack"));
    assert_eq!(anim.previous_entered_at, Some(2.0));
    assert_eq!(anim.fade_source, FadeSourceKind::Clip);
    assert_eq!(anim.interrupted_outgoing, None);
}

// The rendered pose is itself a blend: a smooth target still captures it, and
// one that snaps blends from the interrupted state's clip.
#[test]
fn a_second_switch_in_a_tick_keeps_an_interrupted_fade_by_its_own_policy() {
    for (interrupt, source) in [
        (InterruptPolicy::Smooth, FadeSourceKind::Snapshot),
        (InterruptPolicy::Snap, FadeSourceKind::Clip),
    ] {
        let (mut reg, id) = attacking(interrupt);
        resolve_pending_animation_stamps(&mut reg, 2.0);
        switch_animation_state(&mut reg, id, "walk");
        switch_animation_state(&mut reg, id, "run");
        let anim = animation(&reg, id);
        assert_eq!(anim.previous_state.as_deref(), Some("attack"));
        assert_eq!(anim.fade_source, source, "{interrupt:?}");
        assert_eq!(
            anim.interrupted_outgoing.is_some(),
            source == FadeSourceKind::Snapshot,
            "{interrupt:?}"
        );
    }
}

#[test]
fn restarting_a_clip_with_its_fade_starts_both_over() {
    let (mut reg, id) = attacking(InterruptPolicy::Smooth);
    resolve_pending_animation_stamps(&mut reg, 2.0);
    let before = animation(&reg, id);
    assert_eq!(
        restart_animation_clip_and_fade(&mut reg, id, "attack"),
        RestartResult::Restarted
    );
    resolve_pending_animation_stamps(&mut reg, 2.05);
    let after = animation(&reg, id);
    assert_eq!(after.entered_at, Some(2.05));
    assert!(after.scaled_elapsed(2.05).abs() < 1.0e-9);
    assert_eq!(after.previous_state.as_deref(), Some("idle"));
    assert_eq!(after.previous_entered_at, before.previous_entered_at);
    assert_eq!(after.switches.get(), before.switches.get());
    resolve_pending_animation_stamps(&mut reg, 3.0);
    assert_eq!(animation(&reg, id).previous_state, None, "it plays out");
}
