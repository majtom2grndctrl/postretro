//! A pawn's weapon action and a mesh's rate scale through the real tracker and
//! codec.

use crate::replication::{EntitySnapshot, ServerReplication};
use crate::wire::{
    self, ComponentPayload, EntityRecord, RawSnapshotMessage, ValidationError, WireGroundRef,
    WireMeshAnimationState, WireMovementState, WirePlayerMovementState, WireTransform,
    WireWeaponAction, WireWeaponActionKind,
};

pub(super) const OWNER: u64 = 1;
pub(super) const OBSERVER: u64 = 2;
pub(super) const PAWN: u32 = 7;

pub(super) const SHELL: WireWeaponAction = WireWeaponAction {
    kind: WireWeaponActionKind::Reload,
    start_tick: 40,
    duration_ms: 320,
};

pub(super) fn pawn(
    weapon: Option<&str>,
    action: Option<WireWeaponAction>,
    scale: f32,
) -> EntitySnapshot {
    let mut snapshot = EntitySnapshot::unowned(
        PAWN,
        vec![
            ComponentPayload::Transform(WireTransform {
                position: [0.0; 3],
                rotation: [0.0, 0.0, 0.0, 1.0],
                scale: [1.0; 3],
            }),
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
            }),
            ComponentPayload::MeshAnimationState(WireMeshAnimationState {
                current_state: "attack".into(),
                rate_scale: scale,
            }),
        ],
    );
    snapshot.owner_client_id = Some(OWNER);
    snapshot.active_weapon_archetype = weapon.map(str::to_owned);
    snapshot.weapon_action = action;
    snapshot
}

/// The pawn's record in the next snapshot to `client`, through the byte codec,
/// acked so the one after it is a delta.
pub(super) fn receive(
    server: &mut ServerReplication,
    client: u64,
    tick: u32,
) -> Option<EntityRecord> {
    let sent = server.encode_for_client(client, tick).unwrap();
    let raw: RawSnapshotMessage = wire::decode(&wire::encode(&sent)).unwrap();
    let record = raw.validate().unwrap().records.pop()?;
    let baseline = match &record {
        EntityRecord::FullBaseline { baseline_id, .. } => *baseline_id,
        EntityRecord::Delta {
            new_baseline_id, ..
        } => *new_baseline_id,
        EntityRecord::Despawn { .. } => panic!("the pawn is live"),
    };
    server.apply_ack(client, sent.sequence, &[(PAWN, baseline)], &[]);
    Some(record)
}

/// Whether `record` is a delta, whether it names the recipient's own pawn, its
/// action, and its mesh's rate scale.
fn carried(record: &EntityRecord) -> (bool, bool, Option<WireWeaponAction>, f32) {
    let (delta, components, local, action) = match record {
        EntityRecord::FullBaseline {
            components,
            local_player,
            weapon_action,
            ..
        } => (false, components, *local_player, *weapon_action),
        EntityRecord::Delta {
            components,
            local_player,
            weapon_action,
            ..
        } => (true, components, *local_player, *weapon_action),
        EntityRecord::Despawn { .. } => panic!("the pawn is live"),
    };
    let scale = components
        .iter()
        .find_map(|payload| match payload {
            ComponentPayload::MeshAnimationState(state) => Some(state.rate_scale),
            _ => None,
        })
        .unwrap();
    (delta, local, action, scale)
}

#[test]
fn weapon_action_and_rate_scale_round_trip() {
    let mut server = ServerReplication::new();
    server.register_client(OWNER);
    server.register_client(OBSERVER);
    let next_shell = WireWeaponAction {
        start_tick: 60,
        ..SHELL
    };
    // Each step changes the action or the scale alone.
    for (step, (action, scale)) in [
        (Some(SHELL), 1.0),
        (Some(next_shell), 1.0),
        (Some(next_shell), 0.75),
        (None, 0.75),
    ]
    .into_iter()
    .enumerate()
    {
        server.ingest_tick(vec![pawn(Some("shotgun"), action, scale)]);
        for (client, owned) in [(OWNER, true), (OBSERVER, false)] {
            let record = receive(&mut server, client, 40 + step as u32)
                .unwrap_or_else(|| panic!("step {step} reaches client {client}"));
            assert_eq!(
                carried(&record),
                (step > 0, owned, action, scale),
                "step {step}, client {client}"
            );
        }
    }
}

// An unchanged action must not keep resending a pawn that stands still.
#[test]
fn an_unchanged_action_and_scale_send_an_observer_nothing() {
    let mut server = ServerReplication::new();
    server.register_client(OBSERVER);
    server.ingest_tick(vec![pawn(Some("shotgun"), Some(SHELL), 0.75)]);
    assert!(receive(&mut server, OBSERVER, 40).is_some());
    server.ingest_tick(vec![pawn(Some("shotgun"), Some(SHELL), 0.75)]);
    assert_eq!(receive(&mut server, OBSERVER, 41), None);
}

/// One real baseline record of a pawn that reloads, for `edit` to break.
fn validate_edited(
    edit: impl FnOnce(&mut wire::RawEntityRecord),
) -> Result<EntityRecord, ValidationError> {
    let mut server = ServerReplication::new();
    server.register_client(OBSERVER);
    server.ingest_tick(vec![pawn(Some("shotgun"), Some(SHELL), 1.0)]);
    let mut raw = server.encode_for_client(OBSERVER, 40).unwrap();
    let mut record = raw.records.remove(0);
    edit(&mut record);
    record.validate()
}

#[test]
fn an_action_off_a_pawn_is_refused() {
    assert!(validate_edited(|_| {}).is_ok());
    assert_eq!(
        validate_edited(|record| {
            record.has_active_weapon_archetype = false;
            record.active_weapon_archetype.clear();
        }),
        Err(ValidationError::WeaponActionWithoutActiveWeapon)
    );
    // No movement state: the weapon it hangs on is refused first.
    assert_eq!(
        validate_edited(|record| {
            record
                .components
                .retain(|component| component.player_movement.is_none());
        }),
        Err(ValidationError::ActiveWeaponMetadataWithoutMovement)
    );
    let tombstone = |record: &mut wire::RawEntityRecord| {
        record.record_kind = wire::RECORD_KIND_DESPAWN;
        record.components.clear();
        record.has_active_weapon_archetype = false;
        record.active_weapon_archetype.clear();
    };
    assert_eq!(
        validate_edited(tombstone),
        Err(ValidationError::MetadataOnDespawn)
    );
    assert!(
        validate_edited(|record| {
            tombstone(record);
            record.weapon_action = None;
        })
        .is_ok(),
        "the action alone refused it"
    );
}

#[test]
fn an_action_of_no_length_is_refused() {
    assert_eq!(
        validate_edited(|record| {
            record.weapon_action = Some(WireWeaponAction {
                duration_ms: 0,
                ..SHELL
            });
        }),
        Err(ValidationError::ZeroWeaponActionDuration)
    );
}

// The host drops the action of a pawn whose weapon it cannot name, rather than
// send a record the peer refuses.
#[test]
fn an_action_without_a_named_weapon_is_not_sent() {
    let mut server = ServerReplication::new();
    server.register_client(OBSERVER);
    server.ingest_tick(vec![pawn(None, Some(SHELL), 1.0)]);
    let record = receive(&mut server, OBSERVER, 40).unwrap();
    assert_eq!(carried(&record).2, None);
}
