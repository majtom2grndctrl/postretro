// Host AI enemies on the render tick: animation states and removal.
// See: context/lib/networking.md §Time sync (Enemy animation, Enemy removal) ·
// research O33, O34, O39, O45

use std::collections::HashMap as StateMap;

use postretro_entities::components::health::Hitbox;
use postretro_entities::components::hit_volume::HitVolumeComponent;
use postretro_entities::components::mesh::{
    AnimationState, DEFAULT_CROSSFADE_MS, InterruptPolicy, MeshAnimation, MeshComponent,
};
use postretro_net::wire::WireMeshAnimationState;

use super::*;

#[path = "enemy_rate_scale_tests.rs"]
mod rate_scale;

const ENEMY: u32 = 30;

fn animated_mesh() -> MeshComponent {
    let unresolved = |clip: &str| AnimationState {
        clip: clip.to_string(),
        looping: true,
        crossfade_ms: DEFAULT_CROSSFADE_MS,
        interrupt: InterruptPolicy::Smooth,
        travel_speed: None,
        max_playback_rate: None,
        scale_with_speed: true,
        playback_rate: None,
        clip_index: None,
        glow: None,
    };
    let mut states = StateMap::new();
    for state in ["idle", "attack", "pain", "death", "windup"] {
        states.insert(state.to_string(), unresolved(state));
    }
    MeshComponent::animated(
        "models/enemy/scene.gltf".to_string(),
        MeshAnimation::new(states, "idle".to_string()),
    )
}

fn enemy(x: f32, state: Option<&str>) -> EntitySnapshot {
    let mut snapshot = entity(ENEMY, x);
    if let Some(state) = state {
        snapshot
            .components
            .push(ComponentPayload::MeshAnimationState(wire_state(state, 1.0)));
    }
    snapshot
}

fn wire_state(state: &str, rate_scale: f32) -> WireMeshAnimationState {
    WireMeshAnimationState {
        current_state: state.to_string(),
        rate_scale,
    }
}

struct Observer {
    registry: EntityRegistry,
    client: ClientReplication,
}

impl Observer {
    /// An enemy mapped inside the opening window at tick 10, materialized as a
    /// host AI enemy with an animated mesh and a hit volume.
    fn new(ai_enemy: bool) -> Self {
        let mut registry = EntityRegistry::new();
        let mut client = ClientReplication::new();
        receive(
            &mut client,
            &mut registry,
            &packet(1, vec![enemy(0.0, None)]),
            &mut NoPresentationBindings,
        );
        let id = client.entity_for_network_id(NetworkId(ENEMY)).unwrap();
        registry.set_component(id, animated_mesh()).unwrap();
        registry
            .set_component(
                id,
                HitVolumeComponent {
                    hitbox: Hitbox {
                        half_extents: Vec3::ONE,
                        offset: Vec3::ZERO,
                    },
                    on_pawn: false,
                },
            )
            .unwrap();
        client.cache_remote_ai_enemy(NetworkId(ENEMY), ai_enemy);
        client.sample_into_registry(&mut registry, 10.0, 0.0, 1.0);
        Self { registry, client }
    }

    fn receive(&mut self, raw: &RawSnapshotMessage) -> ApplyOutcome {
        receive(
            &mut self.client,
            &mut self.registry,
            raw,
            &mut NoPresentationBindings,
        )
    }

    fn state_at(&mut self, sequence: u32, state: &str) {
        self.receive(&packet(sequence, vec![enemy(sequence as f32, Some(state))]));
    }

    fn id(&self) -> EntityId {
        self.client.entity_for_network_id(NetworkId(ENEMY)).unwrap()
    }

    fn current_state(&self) -> String {
        self.registry
            .get_component::<MeshComponent>(self.id())
            .unwrap()
            .animation
            .as_ref()
            .unwrap()
            .current_state
            .clone()
    }
}

// AC 35: a host enemy's state applies when the render tick reaches its server
// tick, not on receipt.
#[test]
fn enemy_state_applies_when_render_tick_reaches_its_tick_not_on_receipt() {
    let mut observer = Observer::new(true);
    observer.state_at(3, "attack");
    assert_eq!(observer.current_state(), "idle", "not on receipt");
    observer
        .client
        .sample_into_registry(&mut observer.registry, 29.5, 0.0, 1.0);
    assert_eq!(observer.current_state(), "idle");
    observer
        .client
        .sample_into_registry(&mut observer.registry, 30.0, 0.0, 1.0);
    assert_eq!(observer.current_state(), "attack");
}

// Research O33: a pain and a death due on one frame apply only the death.
// Before time sync names a render tick, a state applies on arrival.
#[test]
fn pain_and_death_due_together_apply_only_death_and_pre_clock_states_apply_on_arrival() {
    let mut observer = Observer::new(true);
    observer.state_at(3, "pain");
    observer.state_at(4, "death");
    observer
        .client
        .sample_into_registry(&mut observer.registry, 45.0, 0.0, 1.0);
    assert_eq!(observer.current_state(), "death");

    let mut observer = Observer::new(true);
    observer.state_at(3, "attack");
    observer
        .client
        .apply_all_enemy_states(&mut observer.registry);
    assert_eq!(
        observer.current_state(),
        "attack",
        "no render tick: on arrival"
    );
}

// AC 36: a mesh-animated entity that is not a host AI enemy takes its state
// on receipt as today.
#[test]
fn non_ai_mesh_takes_its_state_on_receipt() {
    let mut observer = Observer::new(false);
    observer.state_at(3, "attack");
    assert_eq!(observer.current_state(), "attack");
}

// Research O34: a state queued before a level reset, demotion or despawn never
// applies after it, also to an entity materialized after the reset.
#[test]
fn queued_enemy_states_never_apply_across_reset_or_despawn() {
    for reset in 0..3 {
        let mut observer = Observer::new(true);
        observer.state_at(3, "attack");
        match reset {
            0 => {
                observer.client.reset_for_level_unload();
                observer.registry.clear_for_level_unload();
            }
            1 => {
                observer.client.despawn_all_mapped(&mut observer.registry);
                observer.client.reset_for_demotion();
            }
            _ => {
                let mut raw = packet(4, vec![]);
                raw.records.push(tombstone(ENEMY));
                observer
                    .client
                    .cache_remote_ai_enemy(NetworkId(ENEMY), false);
                observer.receive(&raw);
            }
        }
        assert_eq!(
            observer.client.enemy_presentation.len(),
            (0, 0, 0, 0),
            "reset {reset}"
        );
    }
}

// Research O39; AC 39: the tombstone is acked on receipt; the enemy stays drawn
// until the render tick reaches the tombstone's tick, its death state applies
// at its own tick first, and it takes no hit meanwhile.
#[test]
fn enemy_tombstone_while_death_queued_keeps_it_drawn_until_tombstone_tick() {
    let mut observer = Observer::new(true);
    observer.state_at(4, "death");
    let id = observer.id();
    assert!(!observer.registry.rays_pass(id));
    let mut raw = packet(5, vec![]);
    raw.records.push(tombstone(ENEMY));
    let outcome = observer.receive(&raw);
    assert_eq!(
        outcome.ack.unwrap().despawn_tombstones.len(),
        1,
        "acked on receipt"
    );
    assert!(
        observer.registry.rays_pass(id),
        "tagged mesh zones also cease blocking shots"
    );
    assert!(
        observer
            .registry
            .get_component::<HitVolumeComponent>(id)
            .is_err(),
        "takes no hit while it plays out"
    );
    observer
        .client
        .sample_into_registry(&mut observer.registry, 40.0, 0.0, 1.0);
    assert_eq!(observer.current_state(), "death");
    assert!(observer.registry.presentation().draws(id));
    observer
        .client
        .sample_into_registry(&mut observer.registry, 49.0, 0.0, 1.0);
    assert!(observer.registry.exists(id));
    observer
        .client
        .sample_into_registry(&mut observer.registry, 50.0, 0.0, 1.0);
    assert!(
        !observer.registry.exists(id),
        "removed when it visibly dies"
    );
    assert!(!observer.registry.rays_pass(id));
    assert_eq!(observer.client.enemy_presentation.len(), (0, 0, 0, 0));
}

// AC 20 clip half, research O45: a gated enemy's first state starts its clip
// on its emergence frame, so a spawn windup plays whole; inside the opening
// window it applies on the mapping frame. An emergence deferred past its first
// sample (AC 18) applies nothing until it emerges.
#[test]
fn gated_enemy_first_state_waits_for_emergence_and_window_enemy_applies_at_once() {
    let mut observer = Observer::new(true);
    assert!(
        !observer
            .client
            .defer_initial_enemy_state(NetworkId(ENEMY), &wire_state("windup", 1.0)),
        "inside the window: applies on the mapping frame"
    );
    // A second enemy mapped after the window closes.
    const LATE: u32 = 31;
    let mut late = entity(LATE, 3.0);
    late.entity_class = None;
    observer.receive(&packet(3, vec![late]));
    let late_id = observer
        .client
        .entity_for_network_id(NetworkId(LATE))
        .unwrap();
    observer
        .registry
        .set_component(late_id, animated_mesh())
        .unwrap();
    observer.client.cache_remote_ai_enemy(NetworkId(LATE), true);
    assert!(
        observer
            .client
            .defer_initial_enemy_state(NetworkId(LATE), &wire_state("windup", 1.0))
    );
    let state = |observer: &Observer| {
        observer
            .registry
            .get_component::<MeshComponent>(late_id)
            .unwrap()
            .animation
            .as_ref()
            .unwrap()
            .current_state
            .clone()
    };
    observer
        .client
        .sample_into_registry(&mut observer.registry, 29.0, 0.0, 1.0);
    assert_eq!(state(&observer), "idle", "hidden: no clip yet");
    observer
        .client
        .sample_into_registry(&mut observer.registry, 30.0, 0.0, 1.0);
    assert!(
        !observer.registry.presentation().draws(late_id),
        "its one sample would hold: deferred"
    );
    assert_eq!(state(&observer), "idle", "deferred: no clip yet");
    let mut moved = entity(LATE, 4.0);
    moved.entity_class = None;
    observer.receive(&packet(4, vec![moved]));
    observer
        .client
        .sample_into_registry(&mut observer.registry, 31.0, 0.0, 1.0);
    assert!(observer.registry.presentation().draws(late_id));
    assert_eq!(state(&observer), "windup", "starts on its emergence frame");
}

// Before the render clock names a tick, a tombstoned enemy leaves at once, as
// its states apply on arrival.
#[test]
fn tombstoned_enemy_leaves_at_once_before_the_render_clock_names_a_tick() {
    let mut observer = Observer::new(true);
    let mut raw = packet(5, vec![]);
    raw.records.push(tombstone(ENEMY));
    observer.receive(&raw);
    let id = observer.id();
    observer
        .client
        .end_pending_presentation_without_clock(&mut observer.registry);
    assert!(!observer.registry.exists(id));
}
