// The per-pawn weapon action a client keeps from its snapshots.
// See: context/lib/networking.md §Combat authority

use postretro_entities::EntityRegistry;
use postretro_net::wire::{
    EntityRecord, SnapshotMessage, WireGroundRef, WireMovementState, WirePlayerMovementState,
    WireTransform, WireWeaponActionKind,
};

use super::*;
use crate::state_slots::HOLD_CAP_TICKS;

const PAWN: NetworkId = NetworkId(7);
const RELOAD: WireWeaponAction = WireWeaponAction {
    kind: WireWeaponActionKind::Reload,
    start_tick: 12,
    duration_ms: 500,
};

fn transform() -> ComponentPayload {
    ComponentPayload::Transform(WireTransform {
        position: [0.0; 3],
        rotation: [0.0, 0.0, 0.0, 1.0],
        scale: [1.0; 3],
    })
}

fn movement() -> ComponentPayload {
    ComponentPayload::PlayerMovementState(WirePlayerMovementState {
        life_state: 255,
        life_state_elapsed_ticks: 0,
        life_state_table_revision: 0,
        assistable: false,
        teleport: Default::default(),
        knockback_velocity: [0.0; 3],
        push_velocity: [0.0; 3],
        velocity: [0.0; 3],
        ground: WireGroundRef::World,
        air_jumps_remaining: 1,
        air_dashes_remaining: 1,
        dash_cooldown_ms: 0.0,
        air_ticks: 0,
        movement_state: WireMovementState::Normal,
        coyote_timer_ms: 0.0,
        jump_buffer_timer_ms: 0.0,
        jump_spent: false,
        swim_reentry_latched: false,
        capsule_half_height: 0.8,
        capsule_eye_height: 1.5,
        aim_pitch: 0.0,
    })
}

struct Peer {
    registry: EntityRegistry,
    client: ClientReplication,
    sequence: u32,
}

impl Peer {
    fn new() -> Self {
        Self {
            registry: EntityRegistry::new(),
            client: ClientReplication::new(),
            sequence: 0,
        }
    }

    /// Receive one snapshot of the pawn: its baseline first, deltas after.
    fn receive(
        &mut self,
        server_tick: u32,
        local_player: bool,
        components: Vec<ComponentPayload>,
        weapon_action: Option<WireWeaponAction>,
    ) {
        self.sequence += 1;
        let active_weapon_archetype = weapon_action.map(|_| "shotgun".to_string());
        let record = if self.sequence == 1 {
            EntityRecord::FullBaseline {
                assist_facts: None,
                network_id: PAWN.0,
                baseline_id: 1,
                last_processed_client_tick: None,
                local_player,
                entity_class: None,
                active_weapon_archetype,
                npc_equipment: None,
                projectile_presentation: None,
                presentation_binding: None,
                rays_pass: false,
                takes_up_space: None,
                weapon_action,
                components,
            }
        } else {
            EntityRecord::Delta {
                assist_facts: None,
                network_id: PAWN.0,
                baseline_ref: self.sequence - 1,
                new_baseline_id: self.sequence,
                last_processed_client_tick: None,
                local_player,
                entity_class: None,
                active_weapon_archetype,
                npc_equipment: None,
                projectile_presentation: None,
                presentation_binding: None,
                rays_pass: false,
                takes_up_space: None,
                weapon_action,
                components,
            }
        };
        self.apply(server_tick, record);
    }

    fn apply(&mut self, server_tick: u32, record: EntityRecord) {
        let snapshot = SnapshotMessage {
            sequence: self.sequence,
            server_tick,
            records: vec![record],
            state_schema_fingerprint: [0; 32],
            state_records: Vec::new(),
            faction_sentiment_record: None,
            friendly_fire_record: None,
            ghost_audio: None,
            server_script_time: 0.0,
            level_tick: 0,
        };
        self.client.apply_snapshot(&mut self.registry, &snapshot);
    }

    fn observed(&self) -> Option<ObservedWeaponAction> {
        self.client.observed_weapon_action(PAWN)
    }
}

#[test]
fn only_a_record_with_movement_state_speaks_for_the_action() {
    let mut peer = Peer::new();
    assert_eq!(peer.observed(), None);
    peer.receive(14, false, vec![transform(), movement()], Some(RELOAD));
    let reloading = ObservedWeaponAction {
        action: Some(RELOAD),
        server_tick: 14,
        owned: false,
    };
    assert_eq!(peer.observed(), Some(reloading), "from the baseline");

    peer.receive(16, false, vec![transform()], None);
    assert_eq!(peer.observed(), Some(reloading), "nothing was said");

    peer.receive(18, false, vec![transform(), movement()], None);
    assert_eq!(
        peer.observed(),
        Some(ObservedWeaponAction {
            action: None,
            server_tick: 18,
            owned: false,
        }),
        "the delta ended it"
    );
}

#[test]
fn the_owners_own_pawn_reads_as_owned() {
    let mut peer = Peer::new();
    peer.receive(14, true, vec![transform(), movement()], Some(RELOAD));
    assert_eq!(
        peer.observed(),
        Some(ObservedWeaponAction {
            action: Some(RELOAD),
            server_tick: 14,
            owned: true,
        })
    );
}

#[test]
fn a_despawn_and_a_level_unload_forget_the_action() {
    for unload in [true, false] {
        let mut peer = Peer::new();
        peer.receive(14, false, vec![transform(), movement()], Some(RELOAD));
        assert!(peer.observed().is_some());
        if unload {
            peer.client.reset_for_level_unload();
        } else {
            peer.sequence += 1;
            peer.apply(
                16,
                EntityRecord::Despawn {
                    network_id: PAWN.0,
                    tombstone_id: 1,
                    reason: 0,
                },
            );
        }
        assert_eq!(peer.observed(), None, "unload: {unload}");
    }
}

/// Draw the pawn on a frame whose meters stand at `clock`, and read its tick.
fn draws_at(peer: &mut Peer, clock: Option<f64>) -> f64 {
    let (registry, client) = (&mut peer.registry, &mut peer.client);
    client.present_pawn_weapons(
        clock,
        registry,
        &[],
        &Default::default(),
        &Default::default(),
    );
    let own = client.presented_own_weapon().expect("it is drawn");
    assert!(own.own);
    own.timeline.tick()
}

/// The clock counts completed ticks, one behind the stamp of the state they left.
#[test]
fn the_own_pawn_is_drawn_on_the_meters_clock() {
    let mut peer = Peer::new();
    peer.receive(14, true, vec![transform(), movement()], Some(RELOAD));
    assert_eq!(draws_at(&mut peer, None), 14.0, "its newest news");
    assert_eq!(draws_at(&mut peer, Some(13.5)), 14.5);
    let progress = |peer: &Peer| {
        let own = peer.client.presented_own_weapon().unwrap();
        own.timeline.reload().map(|reload| reload.progress)
    };
    // 2.5 ticks past the start of 30.
    assert!((progress(&peer).unwrap() - 2.5 / 30.0).abs() < 1.0e-3);

    peer.receive(16, true, vec![transform(), movement()], Some(RELOAD));
    assert_eq!(draws_at(&mut peer, Some(12.0)), 14.5, "it never rewinds");
    // In an outage it holds where the meters do.
    let held = 16.0 + HOLD_CAP_TICKS;
    assert_eq!(draws_at(&mut peer, Some(90.0)), held);
    let then = progress(&peer);
    assert!(then.is_some_and(|progress| progress < 1.0), "{then:?}");
    assert_eq!(draws_at(&mut peer, Some(95.0)), held);
    assert_eq!(progress(&peer), then);
}
