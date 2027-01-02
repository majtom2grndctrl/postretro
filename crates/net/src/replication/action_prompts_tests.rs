//! Action-prompt delivery: owner-only stamping, and the held-baseline resend of a
//! change and of a clear.

use crate::replication::{EntitySnapshot, ServerReplication, typed_records};
use crate::wire::{
    ComponentPayload, EntityRecord, RawSnapshotMessage, WireActionPrompt, WireGroundRef,
    WireMovementState, WirePlayerMovementState, WireTransform,
};

const CLIENT_A: u64 = 1;
const CLIENT_B: u64 = 2;

fn pawn(network_id: u32, owner: Option<u64>) -> EntitySnapshot {
    EntitySnapshot {
        network_id,
        components: vec![
            ComponentPayload::Transform(WireTransform {
                position: [network_id as f32, 0.0, 0.0],
                rotation: [0.0, 0.0, 0.0, 1.0],
                scale: [1.0, 1.0, 1.0],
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
        ],
        owner_client_id: owner,
        // No resolved cursor, so only the prompt can force a resend.
        last_processed_client_tick: None,
        entity_class: Some("player".into()),
        active_weapon_archetype: None,
        npc_equipment: None,
        projectile_presentation: None,
        presentation_binding: None,
        rays_pass: false,
        takes_up_space: None,
        weapon_action: None,
        weapon_mode: 0,
    }
}

fn record_for(snapshot: &RawSnapshotMessage, network_id: u32) -> Option<EntityRecord> {
    typed_records(snapshot)
        .into_iter()
        .find(|record| match record {
            EntityRecord::FullBaseline { network_id: n, .. }
            | EntityRecord::Delta { network_id: n, .. }
            | EntityRecord::Despawn { network_id: n, .. } => *n == network_id,
        })
}

fn baseline_of(record: &EntityRecord) -> u32 {
    match record {
        EntityRecord::FullBaseline { baseline_id, .. } => *baseline_id,
        EntityRecord::Delta {
            new_baseline_id, ..
        } => *new_baseline_id,
        EntityRecord::Despawn { .. } => panic!("live record"),
    }
}

fn item(network_id: u32) -> WireActionPrompt {
    WireActionPrompt {
        use_item: Some(network_id),
        ..Default::default()
    }
}

fn prompt_of(record: &EntityRecord) -> Option<WireActionPrompt> {
    match record {
        EntityRecord::FullBaseline { action_prompt, .. }
        | EntityRecord::Delta { action_prompt, .. } => action_prompt.clone(),
        EntityRecord::Despawn { .. } => panic!("live record"),
    }
}

fn set(server: &mut ServerReplication, prompt: Option<WireActionPrompt>) {
    server.ingest_action_prompts(
        prompt
            .map(|prompt| (CLIENT_A, prompt))
            .into_iter()
            .collect(),
    );
}

/// A and B each own a pawn and hold both baselines, with A's prompt `item(9)`.
fn settled() -> ServerReplication {
    let mut server = ServerReplication::new();
    server.register_client(CLIENT_A);
    server.register_client(CLIENT_B);
    server.ingest_tick(vec![pawn(1, Some(CLIENT_A)), pawn(2, Some(CLIENT_B))]);
    set(&mut server, Some(item(9)));
    let sequence = server.begin_batch();
    for client in [CLIENT_A, CLIENT_B] {
        let snapshot = server.encode_in_batch(client, 1, sequence).unwrap();
        let records = typed_records(&snapshot);
        for record in &records {
            let EntityRecord::FullBaseline { network_id, .. } = record else {
                panic!("first records are full baselines");
            };
            let own = client == CLIENT_A && *network_id == 1;
            assert_eq!(prompt_of(record), own.then_some(item(9)));
        }
        let acks: Vec<(u32, u32)> = [1, 2]
            .map(|id| (id, baseline_of(&record_for(&snapshot, id).unwrap())))
            .to_vec();
        server.apply_ack(client, sequence, &acks, &[]);
    }
    server
}

fn quiet(server: &mut ServerReplication, client: u64) {
    let snapshot = server.encode_for_client(client, 9).unwrap();
    assert!(snapshot.records.is_empty(), "{:?}", snapshot.records);
}

#[test]
fn a_changed_prompt_resends_only_the_owners_still_pawn_until_it_is_acked() {
    let mut server = settled();
    quiet(&mut server, CLIENT_A);
    set(&mut server, Some(item(10)));
    for _ in 0..2 {
        let lost = server.encode_for_client(CLIENT_A, 2).unwrap();
        assert_eq!(
            prompt_of(&record_for(&lost, 1).unwrap()),
            Some(item(10)),
            "a lost snapshot is not delivery"
        );
        quiet(&mut server, CLIENT_B);
    }
    let sent = server.encode_for_client(CLIENT_A, 3).unwrap();
    server.apply_ack(CLIENT_A, sent.sequence, &[], &[]);
    quiet(&mut server, CLIENT_A);
}

// A prompt that went away has to be said: a client keeps the last one it read.
#[test]
fn a_cleared_prompt_is_sent_until_it_is_acked() {
    let mut server = settled();
    set(&mut server, None);
    let _lost = server.encode_for_client(CLIENT_A, 2).unwrap();
    let sent = server.encode_for_client(CLIENT_A, 3).unwrap();
    assert_eq!(prompt_of(&record_for(&sent, 1).expect("resent")), None);
    server.apply_ack(CLIENT_A, sent.sequence, &[], &[]);
    quiet(&mut server, CLIENT_A);
}

// The client may have read the change, so going back to the value it last
// confirmed is a change too.
#[test]
fn a_prompt_back_at_its_confirmed_value_is_sent_over_an_unacked_change() {
    let mut server = settled();
    set(&mut server, Some(item(10)));
    let _unacked = server.encode_for_client(CLIENT_A, 2).unwrap();
    set(&mut server, Some(item(9)));
    let back = server.encode_for_client(CLIENT_A, 3).unwrap();
    assert_eq!(
        prompt_of(&record_for(&back, 1).expect("resent")),
        Some(item(9))
    );
    server.apply_ack(CLIENT_A, back.sequence, &[], &[]);
    quiet(&mut server, CLIENT_A);
}
