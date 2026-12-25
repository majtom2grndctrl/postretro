// A host AI enemy's rate scale, drawn with the state it came with.
// See: context/lib/networking.md §Time sync (Enemy animation)
//
// No enemy here has a walk playback reference, so the scale never leans on one.

use super::*;

impl Observer {
    /// An AI enemy whose clips have resolved, so a repeated state is no switch.
    fn resolved() -> Self {
        let mut observer = Self::new(true);
        let id = observer.id();
        let mut mesh = observer
            .registry
            .get_component::<MeshComponent>(id)
            .unwrap()
            .clone();
        for state in mesh.animation.as_mut().unwrap().states.values_mut() {
            state.clip_index = Some(0);
        }
        observer.registry.set_component(id, mesh).unwrap();
        observer
    }

    fn scaled_at(&mut self, sequence: u32, state: &str, rate_scale: f32) {
        let mut snapshot = entity(ENEMY, sequence as f32);
        snapshot
            .components
            .push(ComponentPayload::MeshAnimationState(wire_state(
                state, rate_scale,
            )));
        self.receive(&packet(sequence, vec![snapshot]));
    }

    fn sample(&mut self, tick: f64) {
        self.client
            .sample_into_registry(&mut self.registry, tick, tick / 60.0, 1.0);
        // The frame's draw stamps a state entered this frame.
        postretro_entities::components::mesh::resolve_pending_animation_stamps(
            &mut self.registry,
            tick / 60.0,
        );
    }

    fn animation(&self) -> &MeshAnimation {
        self.registry
            .get_component::<MeshComponent>(self.id())
            .unwrap()
            .animation
            .as_ref()
            .unwrap()
    }

    fn drawn(&self) -> (&str, f32) {
        let animation = self.animation();
        (&animation.current_state, animation.rate_scale)
    }
}

#[test]
fn a_scale_change_under_one_state_applies_at_its_host_tick_without_a_restart() {
    let mut observer = Observer::resolved();
    observer.scaled_at(3, "attack", 1.0);
    observer.sample(30.0);
    let entered = observer.animation().entered_at;
    observer.scaled_at(4, "attack", 0.5);
    observer.scaled_at(5, "attack", 2.0);
    observer.sample(39.0);
    assert_eq!(observer.drawn(), ("attack", 1.0), "not on receipt");
    observer.sample(40.0);
    assert_eq!(observer.drawn(), ("attack", 0.5));
    observer.sample(50.0);
    assert_eq!(observer.drawn(), ("attack", 2.0));
    assert_eq!(
        observer.animation().entered_at,
        entered,
        "the clip never restarts"
    );
}

#[test]
fn a_flinch_plays_at_its_own_scale_between_scaled_attacks() {
    let mut observer = Observer::resolved();
    observer.scaled_at(3, "attack", 0.5);
    observer.scaled_at(4, "pain", 1.0);
    observer.scaled_at(5, "attack", 0.5);
    observer.scaled_at(6, "pain", 1.5);
    for (tick, drawn) in [
        (30.0, ("attack", 0.5)),
        (40.0, ("pain", 1.0)),
        (50.0, ("attack", 0.5)),
        (60.0, ("pain", 1.5)),
    ] {
        observer.sample(tick);
        assert_eq!(observer.drawn(), drawn, "tick {tick}");
    }
}

#[test]
fn a_scale_out_of_range_is_held() {
    let (lowest, highest) = postretro_foundation::WEAPON_SPEED_RANGE;
    for (sent, held) in [
        (0.0, lowest),
        (-3.0, lowest),
        (1.0e6, highest),
        (f32::NAN, 1.0),
        (f32::INFINITY, 1.0),
    ] {
        let mut observer = Observer::resolved();
        observer.scaled_at(3, "attack", sent);
        observer.sample(30.0);
        assert_eq!(observer.drawn(), ("attack", held), "sent {sent}");
    }
}

// The scale belongs to the state it came with: a mesh that draws another one
// keeps that one's own.
#[test]
fn a_mesh_drawing_another_state_takes_no_scale() {
    let mut observer = Observer::resolved();
    observer.scaled_at(3, "no_such_state", 0.5);
    observer.sample(30.0);
    assert_eq!(observer.drawn(), ("idle", 1.0));
}

// Before the render clock names a tick, the scale applies with its state.
#[test]
fn a_scale_applies_before_the_render_clock_names_a_tick() {
    let mut observer = Observer::resolved();
    observer.scaled_at(3, "attack", 0.5);
    observer
        .client
        .apply_all_enemy_states(&mut observer.registry);
    observer
        .client
        .apply_held_remote_enemy_walk_playback_rates(&mut observer.registry, 0.0);
    assert_eq!(observer.drawn(), ("attack", 0.5));
}

#[test]
fn a_removed_enemys_scale_is_forgotten() {
    let mut observer = Observer::resolved();
    observer.scaled_at(3, "attack", 0.5);
    observer.sample(30.0);
    assert!(
        !observer
            .client
            .enemy_presentation
            .presented_states()
            .is_empty()
    );
    observer.client.reset_for_level_unload();
    assert!(
        observer
            .client
            .enemy_presentation
            .presented_states()
            .is_empty()
    );
}
