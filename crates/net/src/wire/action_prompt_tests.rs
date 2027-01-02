//! The action prompt on the local-pawn record: where it may ride and what it
//! may say.

use super::super::{
    COMPONENT_KIND_PLAYER_MOVEMENT_STATE, EntityRecord, RECORD_KIND_DELTA, RECORD_KIND_DESPAWN,
    RECORD_KIND_FULL_BASELINE, RawComponentPayload, RawEntityRecord, ValidationError,
    WireGroundRef, WireMovementState, WirePlayerMovementState, decode, encode,
};
use super::*;

fn movement_payload() -> RawComponentPayload {
    RawComponentPayload {
        teleporter: None,
        component_kind: COMPONENT_KIND_PLAYER_MOVEMENT_STATE,
        transform: None,
        player_movement: Some(WirePlayerMovementState {
            life_state: 255,
            life_state_elapsed_ticks: 0,
            life_state_table_revision: 0,
            assistable: false,
            teleport: Default::default(),
            knockback_velocity: [0.0; 3],
            push_velocity: [0.0; 3],
            velocity: [0.0; 3],
            ground: WireGroundRef::Airborne,
            air_jumps_remaining: 0,
            air_dashes_remaining: 0,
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
        mesh_animation_state: None,
        kinematic_mover: None,
        light: None,
        emitter: None,
        fog: None,
        ghost_link: None,
        status_presence: None,
        emissive: None,
    }
}

fn record(
    record_kind: u16,
    local_player: bool,
    action_prompt: Option<WireActionPrompt>,
) -> RawEntityRecord {
    RawEntityRecord {
        record_kind,
        network_id: 4,
        baseline_id_or_ref: 2,
        new_baseline_id_or_tombstone_id: if record_kind == RECORD_KIND_DELTA {
            3
        } else {
            0
        },
        reason: 0,
        has_last_processed_client_tick: false,
        last_processed_client_tick: 0,
        local_player,
        has_assist_facts: false,
        action_prompt,
        assist_pairs: Vec::new(),
        received_required_ticks: 0,
        has_entity_class: false,
        entity_class: String::new(),
        has_active_weapon_archetype: false,
        active_weapon_archetype: String::new(),
        has_npc_equipment: false,
        npc_equipment: crate::wire::WireNpcEquipment::default(),
        components: vec![movement_payload()],
        projectile_presentation: None,
        presentation_binding: None,
        rays_pass: false,
        takes_up_space: None,
        weapon_action: None,
        weapon_mode: 0,
    }
}

fn prompt() -> WireActionPrompt {
    WireActionPrompt {
        use_item: Some(9),
        use_trades: true,
        price: Some(WirePrice {
            resource: "cash".into(),
            amount: 300,
        }),
        world_use: false,
        trade_item: Some(11),
        trade_price: None,
    }
}

fn carried(record: &EntityRecord) -> Option<WireActionPrompt> {
    match record {
        EntityRecord::FullBaseline { action_prompt, .. }
        | EntityRecord::Delta { action_prompt, .. } => action_prompt.clone(),
        EntityRecord::Despawn { .. } => panic!("live record"),
    }
}

#[test]
fn a_prompt_crosses_on_the_recipients_own_pawn_in_both_live_records() {
    for kind in [RECORD_KIND_FULL_BASELINE, RECORD_KIND_DELTA] {
        for sent in [None, Some(prompt())] {
            let raw = record(kind, true, sent.clone());
            let crossed: RawEntityRecord = decode(&encode(&raw)).unwrap();
            assert_eq!(carried(&crossed.validate().unwrap()), sent);
        }
    }
}

#[test]
fn a_prompt_on_another_pawn_or_a_removal_is_refused() {
    for kind in [RECORD_KIND_FULL_BASELINE, RECORD_KIND_DELTA] {
        assert_eq!(
            record(kind, false, Some(prompt())).validate(),
            Err(ValidationError::InvalidActionPrompt)
        );
    }
    let mut removal = record(RECORD_KIND_DESPAWN, false, Some(prompt()));
    removal.components.clear();
    assert_eq!(removal.validate(), Err(ValidationError::MetadataOnDespawn));
}

#[test]
fn a_prompt_no_choice_could_make_is_refused() {
    let price = |resource: &str, amount| {
        Some(WirePrice {
            resource: resource.into(),
            amount,
        })
    };
    let nothing = WireActionPrompt::default();
    let world = WireActionPrompt {
        world_use: true,
        ..nothing.clone()
    };
    assert!(world.is_valid());
    for (case, prompt) in [
        ("empty", nothing),
        (
            "a trade with no item",
            WireActionPrompt {
                use_trades: true,
                ..world.clone()
            },
        ),
        (
            "a price with no item",
            WireActionPrompt {
                price: price("cash", 5),
                ..world.clone()
            },
        ),
        (
            "a trade price with no trade",
            WireActionPrompt {
                trade_price: price("cash", 5),
                ..world.clone()
            },
        ),
        (
            "a price of nothing",
            WireActionPrompt {
                price: price("cash", 0),
                ..prompt()
            },
        ),
        (
            "a price in nothing",
            WireActionPrompt {
                price: price("", 5),
                ..prompt()
            },
        ),
    ] {
        assert_eq!(
            record(RECORD_KIND_DELTA, true, Some(prompt)).validate(),
            Err(ValidationError::InvalidActionPrompt),
            "{case}"
        );
    }
}
