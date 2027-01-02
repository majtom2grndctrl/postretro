//! Engine-side codec for host-resolved pawn tuning and weapon placement.
//!
//! The net crate carries these bytes opaquely. Keeping the JSON codec here
//! avoids a wire mirror that would make the transport registry-aware.

use postretro_combat_model::{TUNING_PAYLOAD_EPOCH, TuningPayload};
use postretro_entities::EntityTypeDescriptor;
use postretro_foundation::{LifeStateProfile, UNDECLARED_LIFE_STATE, WEAPON_SPEED_RANGE};
use serde::Deserialize;
use thiserror::Error;

#[derive(Debug, Error)]
pub(crate) enum TuningPayloadError {
    #[error("tuning payload is truncated")]
    Truncated,
    #[error("tuning payload is malformed: {source}")]
    Malformed {
        #[source]
        source: serde_json::Error,
    },
    #[error("tuning payload has invalid weapon data: {0}")]
    InvalidWeapon(postretro_foundation::DescriptorError),
    #[error("tuning payload has invalid quick melee: {0}")]
    InvalidQuickMelee(String),
    #[error("tuning payload has invalid row update: {0}")]
    InvalidRow(String),
    #[error("tuning payload update arrived with no installed base payload")]
    UpdateWithoutBase,
    #[error("tuning payload has invalid life states: {0}")]
    InvalidLifeStates(String),
    #[error("tuning payload has invalid status names: {0}")]
    InvalidStatusNames(String),
    #[error(
        "tuning payload has an invalid `{name}`: {speed} must be finite and within [{min}, {max}]",
        min = WEAPON_SPEED_RANGE.0,
        max = WEAPON_SPEED_RANGE.1
    )]
    InvalidWeaponSpeed { name: &'static str, speed: f32 },
    #[error("tuning payload epoch mismatch: expected {expected}, received {received}")]
    EpochMismatch { expected: u32, received: u32 },
}

#[derive(Deserialize)]
struct PayloadEpoch {
    epoch: u32,
}

/// The host table's ids and names, without the names that no player archetype
/// declares.
pub(crate) fn player_life_state_names<'a>(
    descriptors: &'a [EntityTypeDescriptor],
    life_state_names: &'a [String],
) -> impl Iterator<Item = (u8, &'a String)> {
    let a_player_declares = move |name: &String| {
        descriptors
            .iter()
            .filter(|descriptor| descriptor.movement.is_some())
            .filter_map(|descriptor| descriptor.life_states.as_ref())
            .any(|block| block.states.contains_key(name))
    };
    life_state_names
        .iter()
        .enumerate()
        .filter(move |(_, name)| a_player_declares(name))
        .map(|(id, name)| (id as u8, name))
}

/// The profiles of `descriptor`'s own life states, by their ids in the host's
/// table.
pub(crate) fn life_state_profiles(
    descriptor: Option<&EntityTypeDescriptor>,
) -> impl Iterator<Item = (u8, &LifeStateProfile)> {
    descriptor
        .and_then(|descriptor| descriptor.life_states.as_ref())
        .into_iter()
        .flat_map(|states| {
            let ids = states.state_ids.iter();
            ids.filter_map(move |(name, &id)| Some((id, states.states.get(name)?)))
        })
}

fn payload_json_error(source: serde_json::Error) -> TuningPayloadError {
    if source.is_eof() {
        TuningPayloadError::Truncated
    } else {
        TuningPayloadError::Malformed { source }
    }
}

/// Serialize a payload in its canonical JSON form.
pub(crate) fn encode_tuning_payload(payload: &TuningPayload) -> Vec<u8> {
    let mut canonical = TuningPayload::new(
        payload.movement.clone(),
        payload.wieldables.clone(),
        payload.environment.clone(),
    )
    .with_quick_melee(payload.quick_melee.clone(), payload.quick_weapons.clone())
    .with_spawn_active_slot(payload.spawn_active_slot)
    .with_weapon_switch_speed(payload.weapon_switch_speed)
    .with_weapon_attack_speed(payload.weapon_attack_speed);
    canonical.life_state_names = payload.life_state_names.clone();
    canonical.life_state_profiles = payload.life_state_profiles.clone();
    canonical.life_state_table_revision = payload.life_state_table_revision;
    serde_json::to_vec(&canonical)
        .expect("tuning payload only contains validated descriptor values")
}

/// Decode and validate an opaque tuning payload received over Control.
pub(crate) fn decode_tuning_payload(data: &[u8]) -> Result<TuningPayload, TuningPayloadError> {
    // Read the epoch before the full shape. A valid legacy payload has no
    // `wieldables` field, but it should explain its stale epoch rather than
    // degrade into an unhelpful missing-field diagnostic.
    let received = serde_json::from_slice::<PayloadEpoch>(data)
        .map_err(payload_json_error)?
        .epoch;
    if received != TUNING_PAYLOAD_EPOCH {
        return Err(TuningPayloadError::EpochMismatch {
            expected: TUNING_PAYLOAD_EPOCH,
            received,
        });
    }
    let mut payload: TuningPayload = serde_json::from_slice(data).map_err(payload_json_error)?;
    validate_life_states(&payload)?;
    validate_status_names(&payload)?;
    validate_quick_melee(&payload)?;
    validate_weapon_speed("weapon_switch_speed", payload.weapon_switch_speed)?;
    validate_weapon_speed("weapon_attack_speed", payload.weapon_attack_speed)?;
    if let Some(descriptor) = payload.movement.as_mut() {
        descriptor.view_feel = None;
        descriptor.sounds = None;
    }
    for weapon in payload.weapons_mut() {
        weapon.strip_local_presentation();
        weapon
            .validate()
            .map_err(TuningPayloadError::InvalidWeapon)?;
    }
    Ok(payload)
}

/// Decode either a full tuning payload (carries `"wieldables"`) or a partial
/// update applied onto `previous`. Epoch is checked first in both forms.
pub(crate) fn decode_and_apply_tuning(
    previous: Option<&TuningPayload>,
    data: &[u8],
) -> Result<TuningPayload, TuningPayloadError> {
    let received = serde_json::from_slice::<PayloadEpoch>(data)
        .map_err(payload_json_error)?
        .epoch;
    if received != TUNING_PAYLOAD_EPOCH {
        return Err(TuningPayloadError::EpochMismatch {
            expected: TUNING_PAYLOAD_EPOCH,
            received,
        });
    }
    if partial::is_full_payload_json(data)? {
        return decode_tuning_payload(data);
    }
    let Some(previous) = previous else {
        return Err(TuningPayloadError::UpdateWithoutBase);
    };
    let update = partial::decode_tuning_update(data)?;
    partial::apply_tuning_update(previous, update)
}

fn validate_life_states(payload: &TuningPayload) -> Result<(), TuningPayloadError> {
    let names = &payload.life_state_names;
    if names
        .iter()
        .any(|(id, name)| *id == UNDECLARED_LIFE_STATE || name.is_empty())
        || names
            .windows(2)
            .any(|pair| pair[0].0 >= pair[1].0 || pair[0].1 >= pair[1].1)
    {
        return Err(TuningPayloadError::InvalidLifeStates(
            "life-state ids and nonempty names must be sorted and unique; id 255 is reserved"
                .into(),
        ));
    }
    let mut seen = [false; 255];
    for (id, profile) in &payload.life_state_profiles {
        if names.binary_search_by_key(id, |(key, _)| *key).is_err() || seen[usize::from(*id)] {
            return Err(TuningPayloadError::InvalidLifeStates(
                "profile ids must be unique and name an installed state".into(),
            ));
        }
        seen[usize::from(*id)] = true;
        if !profile.movement.speed_scale.is_finite()
            || !(0.0..=1.0).contains(&profile.movement.speed_scale)
        {
            return Err(TuningPayloadError::InvalidLifeStates(
                "movement speedScale must be finite and within [0, 1]".into(),
            ));
        }
        if let Some(message) = profile
            .assistable
            .as_ref()
            .and_then(assistable::literal_fault_message)
        {
            return Err(TuningPayloadError::InvalidLifeStates(message));
        }
    }
    Ok(())
}

/// The host's status table is the bit order of the replicated presence word:
/// at most `MAX_STATUSES` names, none empty, none repeated. Order is the host's
/// declaration order, so it is not required to be sorted.
fn validate_status_names(payload: &TuningPayload) -> Result<(), TuningPayloadError> {
    let names = &payload.environment.status_names;
    if names.len() > postretro_foundation::status::MAX_STATUSES {
        return Err(TuningPayloadError::InvalidStatusNames(format!(
            "at most {} names",
            postretro_foundation::status::MAX_STATUSES
        )));
    }
    let mut seen = std::collections::HashSet::with_capacity(names.len());
    for name in names {
        if name.is_empty() {
            return Err(TuningPayloadError::InvalidStatusNames(
                "names must not be empty".into(),
            ));
        }
        if !seen.insert(name.as_str()) {
            return Err(TuningPayloadError::InvalidStatusNames(format!(
                "duplicate name `{name}`"
            )));
        }
    }
    Ok(())
}

/// Every weapon that the pawn or a wieldable row names for quick melee has its one row:
/// an install that met no row would swing the client's own tuning of it.
fn validate_quick_melee(payload: &TuningPayload) -> Result<(), TuningPayloadError> {
    let mut rows = std::collections::HashSet::with_capacity(payload.quick_weapons.len());
    for weapon in &payload.quick_weapons {
        if !rows.insert(weapon.canonical_name.as_str()) {
            return Err(TuningPayloadError::InvalidQuickMelee(format!(
                "duplicate weapon `{}`",
                weapon.canonical_name
            )));
        }
    }
    let chosen = payload.wieldables.iter().flatten();
    let named = chosen
        .filter_map(|row| row.quick_melee.over(None))
        .chain(payload.quick_melee.as_deref());
    for name in named {
        if !rows.contains(name) {
            return Err(TuningPayloadError::InvalidQuickMelee(format!(
                "no row for named weapon `{name}`"
            )));
        }
    }
    Ok(())
}

/// The host clamps every speed it evaluates, so one outside the range is a
/// malformed payload, refused as a life state's `speedScale` is.
fn validate_weapon_speed(name: &'static str, speed: f32) -> Result<(), TuningPayloadError> {
    let (min, max) = WEAPON_SPEED_RANGE;
    if speed.is_finite() && (min..=max).contains(&speed) {
        Ok(())
    } else {
        Err(TuningPayloadError::InvalidWeaponSpeed { name, speed })
    }
}

mod assistable;
#[cfg(test)]
mod assistable_tests;
pub(crate) mod partial;

#[cfg(test)]
mod tests {
    mod clips;
    mod glow;
    mod melee_bytes;
    mod resend;
    mod strikes;

    use std::fs;
    use std::path::PathBuf;

    use postretro_combat_model::{
        EnvironmentTuning, FluidMovementTable, FluidMovementTuning, WieldableTuningPayload,
    };
    use postretro_entities::components::inventory::WIELDABLE_SLOT_CAPACITY;
    use postretro_foundation::{
        AirParams, BoolOrIr, CapsuleParams, DashParams, FallParams, FluidRegistry,
        ForgivenessParams, GroundParams, NumberOrIr, PlayerMovementDescriptor, PoseChannels,
        PoseParams, PoseRow, ResolutionMode, SharedMovementParams, SlideParams, SlopeFalloffPoint,
        SlopeParams, SpeedParams, VaultEntry, VaultParams, VaultTrigger, ViewFeelParams,
        WeaponPlacementDescriptor,
    };

    use super::*;

    const BLESS_ENV: &str = "POSTRETRO_BLESS_COMPATIBILITY_FIXTURES";
    const FIXTURE_PATH: &str = "src/tests/fixtures/tuning_payload.expected.json";

    /// Slopes distinct from the engine default, so a payload that dropped them
    /// could not round-trip by accident.
    fn host_slopes() -> SlopeParams {
        SlopeParams {
            climb_angle: 48.0,
            falloff: [(0.0, 1.0), (12.5, 0.25), (15.0, -0.2)]
                .map(|(degrees_past, speed_scale)| SlopeFalloffPoint {
                    degrees_past,
                    speed_scale,
                })
                .to_vec(),
        }
    }

    fn movement_descriptor() -> PlayerMovementDescriptor {
        PlayerMovementDescriptor {
            sounds: None,
            shared: SharedMovementParams {
                slopes: host_slopes(),
                knockback: Default::default(),
                spacing_radius: Some(0.6),
            },
            capsule: CapsuleParams {
                radius: 0.4,
                half_height: 0.8,
                eye_height: 0.5,
            },
            ground: GroundParams {
                speed: SpeedParams {
                    walk: 4.0,
                    run: 7.5,
                    crouch: 2.0,
                },
                accel: 18.0,
                step_height: 0.35,
                friction: GroundParams::DEFAULT_FRICTION,
                stop_speed: GroundParams::DEFAULT_STOP_SPEED,
            },
            air: AirParams {
                forward_steer: 0.25,
                accel: 3.0,
                max_control_speed: 8.0,
                bunny_hop: true,
                jumps: 2,
                jump_velocity: 5.5,
                climb_jump_cap: 3.25,
                jump_ceiling: 1.5,
            },
            fall: FallParams {
                terminal_velocity: 42.0,
            },
            stuck_stop_enabled: false,
            stuck_stop_threshold: 0.02,
            dash: Some(DashParams {
                boost_speed: NumberOrIr::Literal(18.0),
                momentum_retention: NumberOrIr::Ir(postretro_foundation::ir::IrNode::Clamp {
                    x: Box::new(postretro_foundation::ir::IrNode::Input {
                        name: "movement.speed".to_string(),
                        owner: None,
                    }),
                    lo: Box::new(postretro_foundation::ir::IrNode::Const {
                        value: postretro_foundation::ir::IrValue::Number(0.0),
                    }),
                    hi: Box::new(postretro_foundation::ir::IrNode::Const {
                        value: postretro_foundation::ir::IrValue::Number(1.0),
                    }),
                }),
                steer_control: NumberOrIr::Literal(0.2),
                dash_drag: NumberOrIr::Literal(4.0),
                cooldown_ms: NumberOrIr::Literal(300.0),
                air_dashes: 1,
                preserve_vertical: BoolOrIr::Literal(true),
            }),
            forgiveness: Some(ForgivenessParams {
                coyote_ms: 90.0,
                jump_buffer_ms: 110.0,
            }),
            crouch: None,
            slide: None,
            swim: None,
            vault: Some(VaultParams {
                max_height: 1.6,
                swim_max_height: 0.9,
                duration_ms: 320.0,
                from: VaultEntry {
                    air: Some(VaultTrigger::Auto),
                    ground: Some(VaultTrigger::Jump),
                    swim: None,
                },
                allow_fire: true,
            }),
            view_feel: Some(ViewFeelParams {
                bob: None,
                tilt: None,
                sway: None,
                impulse: None,
                pose: Some(PoseParams {
                    slide: Some(PoseRow {
                        channels: PoseChannels {
                            pitch: 0.0,
                            roll: 0.0,
                            eye_drop: 0.15,
                            fov: 5.0,
                        },
                        enter_rate: 18.0,
                        exit_rate: 12.0,
                    }),
                    vault: None,
                }),
            }),
        }
    }

    fn weapon_slots() -> Box<[Option<WieldableTuningPayload>; WIELDABLE_SLOT_CAPACITY]> {
        let mut slots = TuningPayload::empty_wieldables();
        slots[0] = Some(WieldableTuningPayload {
            canonical_name: "reference_pistol".to_string(),
            placement: WeaponPlacementDescriptor::default(),
            muzzle_offset: Some([0.1, -0.2, -0.7]),
            range: 128.0,
            primary: postretro_foundation::WeaponActivationDescriptor::single(
                postretro_foundation::ActivationTrigger::Hold,
                125.0,
            ),
            secondary: None,
            damage: 10.0,
            knockback: None,
            projectile: None,
            splash: None,
            ammo: None,
            heat: None,
            pellet_count: 1,
            spread_degrees: 0.0,
            bloom_per_shot_degrees: 1.5,
            bloom_max_degrees: 6.0,
            bloom_decay_degrees_per_second: 2.5,
            bloom_decay_delay_ms: 175.0,
            movement_spread_degrees: 3.0,
            spread_vertical_bias: 0.2,
            resolution: ResolutionMode::Hitscan,
            lower_ms: 40,
            raise_ms: 60,
            block_during_reload: None,
            // A modal row: two modes with the host's interned numbers, a
            // cycle route on alt-fire, a switch delay, and the host instance
            // applying its second mode.
            secondary_route: Some(postretro_foundation::AttackModeRoute::Cycle),
            modes: vec![
                serde_json::from_value(serde_json::json!({
                    "name": "semi",
                }))
                .unwrap(),
                serde_json::from_value(serde_json::json!({
                    "name": "burst",
                    "label": "Burst",
                    "primary": {
                        "trigger": "press",
                        "recoveryMs": 1000.0,
                        "steps": [{ "kind": "shot" }],
                    },
                    "rangeScale": 0.6,
                }))
                .unwrap(),
            ],
            mode_numbers: vec![4, 2],
            default_mode: Some("semi".to_string()),
            mode_switch_ms: 250,
            quick_melee: Default::default(),
            instance: 0x0003_0011,
            applied_mode: 2,
        });
        slots[2] = Some(WieldableTuningPayload {
            canonical_name: "ion_rifle".to_string(),
            placement: WeaponPlacementDescriptor::default(),
            muzzle_offset: None,
            range: 256.0,
            primary: postretro_foundation::WeaponActivationDescriptor::single(
                postretro_foundation::ActivationTrigger::Press,
                240.0,
            ),
            // A charge a vault does not interrupt: the client's fire gate
            // reads it from this row.
            secondary: Some({
                let mut secondary = postretro_foundation::WeaponActivationDescriptor::single(
                    postretro_foundation::ActivationTrigger::Press,
                    400.0,
                );
                secondary.charge = Some(postretro_foundation::ActivationCharge {
                    min_ms: 100.0,
                    full_ms: 800.0,
                    interrupted_by: Some(postretro_foundation::ChargeInterrupts {
                        quick_melee: true,
                        vault: false,
                    }),
                    view: None,
                    body: None,
                });
                secondary
            }),
            damage: 10.0,
            knockback: None,
            projectile: None,
            splash: None,
            ammo: None,
            heat: None,
            pellet_count: 8,
            spread_degrees: 4.0,
            bloom_per_shot_degrees: 2.0,
            bloom_max_degrees: 12.0,
            bloom_decay_degrees_per_second: 1.0,
            bloom_decay_delay_ms: 250.0,
            movement_spread_degrees: 4.0,
            spread_vertical_bias: 0.5,
            resolution: ResolutionMode::Hitscan,
            lower_ms: 75,
            raise_ms: 90,
            block_during_reload: None,
            secondary_route: None,
            modes: Vec::new(),
            mode_numbers: Vec::new(),
            default_mode: None,
            mode_switch_ms: 0,
            quick_melee: Default::default(),
            instance: 0,
            applied_mode: 0,
        });
        slots
    }

    /// A level gravity distinct from every default, so a dropped or defaulted
    /// field cannot round-trip by accident.
    const HOST_LEVEL_GRAVITY: f32 = -7.25;

    /// The host's fluid table: names and viscosities distinct from every
    /// default, in an order a sorted encoding would change.
    fn host_fluids() -> FluidMovementTable {
        FluidMovementTable::new(vec![
            FluidMovementTuning {
                name: "water".to_string(),
                viscosity: 2.25,
            },
            FluidMovementTuning {
                name: "sludge".to_string(),
                viscosity: 6.5,
            },
            FluidMovementTuning {
                name: "aether".to_string(),
                viscosity: 0.0,
            },
        ])
        .expect("valid fixture table")
    }

    fn host_environment() -> EnvironmentTuning {
        EnvironmentTuning {
            level_gravity: HOST_LEVEL_GRAVITY,
            fluids: host_fluids(),
            status_names: Vec::new(),
        }
    }

    /// The engine's fists, as the row for a player whose mod names no other.
    fn quick_melee_row() -> WieldableTuningPayload {
        let mut row = weapon_slots()[2].clone().expect("the fixture fills slot 2");
        let fists = postretro_foundation::fists_weapon();
        row.canonical_name = "fists".to_string();
        row.range = fists.range;
        row.damage = fists.damage;
        row.resolution = fists.resolution;
        row.primary = fists.primary;
        row.knockback = fists.knockback;
        row.secondary = None;
        row.pellet_count = fists.pellet_count;
        row.quick_melee = Default::default();
        row
    }

    pub(super) fn full_payload() -> TuningPayload {
        use postretro_foundation::QuickMeleeChoice;
        let mut slots = weapon_slots();
        let choices = [
            QuickMeleeChoice::Weapon("fists".to_string()),
            QuickMeleeChoice::Off,
        ];
        for (row, choice) in slots.iter_mut().flatten().zip(choices) {
            row.quick_melee = choice;
        }
        TuningPayload::new(Some(movement_descriptor()), slots, host_environment())
            .with_quick_melee(Some("fists".to_string()), vec![quick_melee_row()])
            .with_spawn_active_slot(2)
            .with_weapon_switch_speed(1.25)
            .with_weapon_attack_speed(1.5)
    }

    #[test]
    fn life_state_names_profiles_and_revision_survive_canonical_codec() {
        let mut payload = full_payload();
        payload.life_state_names = vec![(1, "alive".into()), (3, "down".into())];
        let mut profile = postretro_foundation::LifeStateProfile::default();
        profile.movement.speed_scale = 0.3;
        profile.fire = false;
        payload.life_state_profiles = vec![(3, profile)];
        payload.life_state_table_revision = 231;
        let encoded = encode_tuning_payload(&payload);
        assert_eq!(decode_tuning_payload(&encoded).unwrap(), payload);
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&encoded).unwrap()["epoch"],
            TUNING_PAYLOAD_EPOCH
        );
    }

    #[test]
    fn life_state_codec_rejects_unbounded_names_and_unresolvable_profiles() {
        let mut payload = full_payload();
        payload.life_state_names = (0..=255).map(|id| (id, format!("state{id:03}"))).collect();
        assert!(matches!(
            decode_tuning_payload(&encode_tuning_payload(&payload)),
            Err(TuningPayloadError::InvalidLifeStates(_))
        ));
        payload.life_state_names = vec![(0, "alive".into())];
        payload.life_state_profiles = vec![(1, postretro_foundation::LifeStateProfile::default())];
        assert!(matches!(
            decode_tuning_payload(&encode_tuning_payload(&payload)),
            Err(TuningPayloadError::InvalidLifeStates(_))
        ));
        payload.life_state_profiles =
            vec![(0, postretro_foundation::LifeStateProfile::default()); 2];
        assert!(matches!(
            decode_tuning_payload(&encode_tuning_payload(&payload)),
            Err(TuningPayloadError::InvalidLifeStates(_))
        ));
    }

    fn payload_with_status_names(names: Vec<String>) -> TuningPayload {
        let mut payload = full_payload();
        payload.environment.status_names = names;
        payload
    }

    #[test]
    fn status_names_round_trip_in_host_order_up_to_the_presence_width() {
        let unsorted = vec!["burn".to_string(), "chill".into(), "ablaze".into()];
        let decoded = decode_tuning_payload(&encode_tuning_payload(&payload_with_status_names(
            unsorted.clone(),
        )))
        .unwrap();
        assert_eq!(decoded.environment.status_names, unsorted);

        let full: Vec<String> = (0..postretro_foundation::status::MAX_STATUSES)
            .map(|index| format!("status{index}"))
            .collect();
        assert!(
            decode_tuning_payload(&encode_tuning_payload(&payload_with_status_names(full))).is_ok()
        );
    }

    #[test]
    fn status_names_over_the_presence_width_are_rejected() {
        let names = (0..=postretro_foundation::status::MAX_STATUSES)
            .map(|index| format!("status{index}"))
            .collect();
        assert!(matches!(
            decode_tuning_payload(&encode_tuning_payload(&payload_with_status_names(names))),
            Err(TuningPayloadError::InvalidStatusNames(_))
        ));
    }

    #[test]
    fn status_names_with_an_empty_name_are_rejected() {
        let names = vec!["burn".to_string(), String::new()];
        assert!(matches!(
            decode_tuning_payload(&encode_tuning_payload(&payload_with_status_names(names))),
            Err(TuningPayloadError::InvalidStatusNames(_))
        ));
    }

    #[test]
    fn status_names_with_a_duplicate_name_are_rejected() {
        let names = vec!["burn".to_string(), "chill".into(), "burn".into()];
        assert!(matches!(
            decode_tuning_payload(&encode_tuning_payload(&payload_with_status_names(names))),
            Err(TuningPayloadError::InvalidStatusNames(_))
        ));
    }

    // The client composes its install selection from this slot, so it must
    // survive canonical encoding rather than reset to the constructor default.
    #[test]
    fn payload_round_trips_spawn_active_slot() {
        let encoded = encode_tuning_payload(&full_payload());
        let json: serde_json::Value = serde_json::from_slice(&encoded).unwrap();
        assert_eq!(json["spawn_active_slot"], 2);
        let decoded = decode_tuning_payload(&encoded).unwrap();
        assert_eq!(decoded.spawn_active_slot, 2);
        assert_eq!(decoded, full_payload());

        let mut missing = json;
        missing.as_object_mut().unwrap().remove("spawn_active_slot");
        assert!(matches!(
            decode_tuning_payload(&serde_json::to_vec(&missing).unwrap()),
            Err(TuningPayloadError::Malformed { .. })
        ));
    }

    // The owning client divides by these at every press, so a missing or
    // unusable speed is refused rather than read as some default the host never
    // sent.
    #[test]
    fn payload_round_trips_the_weapon_speeds_and_refuses_one_the_host_never_sends() {
        let encoded = encode_tuning_payload(&full_payload());
        let decoded = decode_tuning_payload(&encoded).unwrap();
        assert_eq!(decoded.weapon_switch_speed, 1.25);
        assert_eq!(decoded.weapon_attack_speed, 1.5);
        for bound in [WEAPON_SPEED_RANGE.0, WEAPON_SPEED_RANGE.1] {
            for payload in [
                full_payload().with_weapon_switch_speed(bound),
                full_payload().with_weapon_attack_speed(bound),
            ] {
                assert_eq!(
                    decode_tuning_payload(&encode_tuning_payload(&payload)).unwrap(),
                    payload
                );
            }
        }

        let json: serde_json::Value = serde_json::from_slice(&encoded).unwrap();
        for (field, speed) in [("weapon_switch_speed", 1.25), ("weapon_attack_speed", 1.5)] {
            assert_eq!(json[field], speed);
            let with = |speed: serde_json::Value| {
                let mut json = json.clone();
                json[field] = speed;
                decode_tuning_payload(&serde_json::to_vec(&json).unwrap())
            };
            // The last reads as an infinite `f32`.
            for outside in [0.0, 0.09, 10.5, -1.0, 1.0e300] {
                let error = with(serde_json::json!(outside)).unwrap_err();
                assert!(
                    matches!(
                        error,
                        TuningPayloadError::InvalidWeaponSpeed { name, .. } if name == field
                    ),
                    "{field} {outside}: {error}"
                );
                assert!(error.to_string().contains(field), "{error}");
            }
            // A NaN or infinity reaches JSON as null.
            assert!(matches!(
                with(serde_json::Value::Null),
                Err(TuningPayloadError::Malformed { .. })
            ));
            let mut missing = json.clone();
            missing.as_object_mut().unwrap().remove(field);
            assert!(matches!(
                decode_tuning_payload(&serde_json::to_vec(&missing).unwrap()),
                Err(TuningPayloadError::Malformed { .. })
            ));
        }
    }

    #[test]
    fn payload_round_trips_nested_ir_slide_and_knockback_tuning_without_view_feel() {
        let mut descriptor = movement_descriptor();
        descriptor.shared.knockback.air_drag = 3.0;
        descriptor.shared.knockback.control = 0.4;
        descriptor.slide = Some(SlideParams {
            min_speed: 8.0,
            slide_drag: 12.0,
            slope_assist: 1.5,
            steer_rate: 180.0,
            entry_boost: 2.0,
            min_duration_ms: 120.0,
        });
        assert!(descriptor.view_feel.as_ref().unwrap().pose.is_some());
        descriptor.sounds = Some(postretro_foundation::MovementSounds {
            land: Some("sfx/land".to_string()),
            jump: Some("sfx/jump".to_string()),
        });
        let payload = TuningPayload::new_for_test_preserving_view_feel(
            Some(descriptor),
            weapon_slots(),
            host_environment(),
        );

        let encoded = encode_tuning_payload(&payload);
        let json: serde_json::Value = serde_json::from_slice(&encoded).unwrap();
        assert!(json["movement"]["view_feel"].is_null());
        // This tuning payload omits sound keys; observer cues transport frozen
        // effective keys separately (`audio.md` §4).
        assert!(json["movement"]["sounds"].is_null());
        assert_eq!(json["movement"]["slide"]["min_speed"], 8.0);
        let slopes = &json["movement"]["slopes"];
        assert_eq!(slopes["climb_angle"], 48.0);
        assert_eq!(slopes["falloff"][1]["degrees_past"], 12.5);
        assert_eq!(slopes["falloff"][1]["speed_scale"], 0.25);
        let wieldables = json["wieldables"].as_array().unwrap();
        assert_eq!(wieldables.len(), 3, "rows end at the last filled slot");
        assert_eq!(wieldables[0]["canonical_name"], "reference_pistol");
        assert_eq!(
            wieldables[0]["placement"]["positionFromCenter"]["right"],
            0.0
        );
        assert_eq!(wieldables[0]["muzzle_offset"][2], -0.7);
        assert_eq!(wieldables[2]["pellet_count"], 8);
        assert_eq!(wieldables[2]["spread_degrees"], 4.0);
        assert!(wieldables[1].is_null());
        assert_eq!(wieldables[2]["lower_ms"], 75);

        assert_eq!(
            payload.placement_for_slot(0),
            Some(&WeaponPlacementDescriptor::default())
        );
        assert_eq!(
            payload.placement_for_archetype("ion_rifle"),
            Some(&WeaponPlacementDescriptor::default())
        );
        assert_eq!(payload.muzzle_for_slot(0), Some(&[0.1, -0.2, -0.7]));

        let decoded = decode_tuning_payload(&encoded).unwrap();
        assert_eq!(
            decoded,
            TuningPayload::new(payload.movement, payload.wieldables, payload.environment)
        );
        let movement = decoded.movement.unwrap();
        assert_eq!(movement.shared.slopes, host_slopes());
        assert_eq!(movement.shared.spacing_radius, Some(0.6));
        assert_eq!(movement.air.climb_jump_cap, 3.25);
        assert!((movement.shared.knockback.air_drag - 3.0).abs() < 1.0e-6);
        assert!((movement.shared.knockback.control - 0.4).abs() < 1.0e-6);
        let dash = movement.dash.as_ref().unwrap();
        assert_eq!(dash.boost_speed, NumberOrIr::Literal(18.0));
        assert!(matches!(dash.momentum_retention, NumberOrIr::Ir(_)));
        assert_eq!(movement.slide.unwrap().entry_boost, 2.0);
    }

    // Empty slots past the last weapon cost nothing on the wire, and a row past
    // the ceiling is refused rather than dropped.
    #[test]
    fn rows_end_at_the_last_filled_slot_and_never_pass_the_ceiling() {
        let mut payload = full_payload();
        for last in [None, Some(0), Some(WIELDABLE_SLOT_CAPACITY - 1)] {
            payload.wieldables = TuningPayload::empty_wieldables();
            if let Some(slot) = last {
                payload.wieldables[slot] = weapon_slots()[0].take();
            }
            let encoded = encode_tuning_payload(&payload);
            let json: serde_json::Value = serde_json::from_slice(&encoded).unwrap();
            let rows = json["wieldables"].as_array().unwrap();
            assert_eq!(rows.len(), last.map_or(0, |slot| slot + 1));
            assert_eq!(decode_tuning_payload(&encoded).unwrap(), payload);
        }

        let mut json: serde_json::Value =
            serde_json::from_slice(&encode_tuning_payload(&payload)).unwrap();
        let rows = json["wieldables"].as_array_mut().unwrap();
        rows.push(serde_json::Value::Null);
        assert_stops_past_the_last_slot(&json);

        // Nothing after the row that is one too many is read.
        json["wieldables"].as_array_mut().unwrap().push(1.into());
        assert_stops_past_the_last_slot(&json);
        let mut rows: Vec<_> = (0..=WIELDABLE_SLOT_CAPACITY)
            .map(|slot| serde_json::json!([slot, null]))
            .collect();
        rows.push(1.into());
        let update = serde_json::json!({ "epoch": TUNING_PAYLOAD_EPOCH, "rows": rows });
        assert_stops_past_the_last_slot(&update);
    }

    #[track_caller]
    fn assert_stops_past_the_last_slot(json: &serde_json::Value) {
        let bytes = serde_json::to_vec(json).unwrap();
        let refusal = decode_and_apply_tuning(Some(&full_payload()), &bytes).unwrap_err();
        assert!(matches!(refusal, TuningPayloadError::Malformed { .. }));
        let refusal = refusal.to_string();
        assert!(refusal.contains("invalid length 65"), "{refusal}");
    }

    #[test]
    fn payload_round_trips_absent_halves() {
        let payload =
            TuningPayload::new(None, TuningPayload::empty_wieldables(), host_environment());
        let decoded = decode_tuning_payload(&encode_tuning_payload(&payload)).unwrap();
        assert_eq!(decoded, payload);
    }

    #[test]
    fn payload_round_trips_host_level_gravity() {
        let encoded = encode_tuning_payload(&full_payload());
        let json: serde_json::Value = serde_json::from_slice(&encoded).unwrap();
        assert_eq!(
            json["environment"]["level_gravity"],
            f64::from(HOST_LEVEL_GRAVITY)
        );

        let decoded = decode_tuning_payload(&encoded).unwrap();
        assert_eq!(decoded.environment.level_gravity, HOST_LEVEL_GRAVITY);
        assert_eq!(decoded, full_payload());

        // Upward and weightless level gravity are legitimate host values.
        for level_gravity in [4.0, 0.0] {
            let payload = TuningPayload::new(
                None,
                TuningPayload::empty_wieldables(),
                EnvironmentTuning {
                    level_gravity,
                    fluids: FluidMovementTable::default(),
                    status_names: Vec::new(),
                },
            );
            let decoded = decode_tuning_payload(&encode_tuning_payload(&payload)).unwrap();
            assert_eq!(decoded.environment.level_gravity, level_gravity);
        }
    }

    // A current-epoch payload must carry the host's level gravity: a client that
    // defaulted a missing value would predict against a gravity nobody sent.
    #[test]
    fn payload_rejects_missing_or_non_numeric_level_gravity() {
        let encoded = encode_tuning_payload(&full_payload());
        let mut missing: serde_json::Value = serde_json::from_slice(&encoded).unwrap();
        missing.as_object_mut().unwrap().remove("environment");
        assert!(matches!(
            decode_tuning_payload(&serde_json::to_vec(&missing).unwrap()),
            Err(TuningPayloadError::Malformed { .. })
        ));

        // JSON has no non-finite numbers; a NaN or infinity reaches the wire as null.
        let mut null_gravity: serde_json::Value = serde_json::from_slice(&encoded).unwrap();
        null_gravity["environment"]["level_gravity"] = serde_json::Value::Null;
        assert!(matches!(
            decode_tuning_payload(&serde_json::to_vec(&null_gravity).unwrap()),
            Err(TuningPayloadError::Malformed { .. })
        ));
    }

    // The host's fluid table rides the payload in declaration order, movement
    // fields only: index i on the client is the host's fluid i.
    #[test]
    fn payload_round_trips_host_fluid_table_in_declaration_order_without_presentation() {
        let encoded = encode_tuning_payload(&full_payload());
        let json: serde_json::Value = serde_json::from_slice(&encoded).unwrap();
        assert_eq!(
            json["environment"]["fluids"],
            serde_json::json!([
                {"name": "water", "viscosity": 2.25},
                {"name": "sludge", "viscosity": 6.5},
                {"name": "aether", "viscosity": 0.0},
            ]),
            "each entry carries only the name and the viscosity"
        );

        let decoded = decode_tuning_payload(&encoded).unwrap();
        assert_eq!(decoded.environment.fluids, host_fluids());
        assert_eq!(
            decoded.environment.fluids.names(),
            ["water", "sludge", "aether"]
        );
        assert_eq!(decoded.environment.fluids.viscosities(), [2.25, 6.5, 0.0]);

        // A host with no fluids sends an empty table.
        let dry = TuningPayload::new(
            None,
            TuningPayload::empty_wieldables(),
            EnvironmentTuning {
                level_gravity: HOST_LEVEL_GRAVITY,
                fluids: FluidMovementTable::default(),
                status_names: Vec::new(),
            },
        );
        let decoded = decode_tuning_payload(&encode_tuning_payload(&dry)).unwrap();
        assert!(decoded.environment.fluids.names().is_empty());
    }

    // A malformed table is refused whole: a client that kept part of it would
    // resolve some fluid indices differently from the host.
    #[test]
    fn payload_rejects_a_malformed_fluid_table() {
        let encoded = encode_tuning_payload(&full_payload());
        let base: serde_json::Value = serde_json::from_slice(&encoded).unwrap();
        type Edit = fn(&mut serde_json::Value);
        let edits: [(&str, Edit); 7] = [
            ("missing table", |json| {
                json["environment"]
                    .as_object_mut()
                    .unwrap()
                    .remove("fluids");
            }),
            ("negative viscosity", |json| {
                json["environment"]["fluids"][1]["viscosity"] = serde_json::json!(-0.5);
            }),
            // JSON has no non-finite numbers; a NaN or infinity reaches the wire as null.
            ("non-finite viscosity", |json| {
                json["environment"]["fluids"][0]["viscosity"] = serde_json::Value::Null;
            }),
            ("empty name", |json| {
                json["environment"]["fluids"][2]["name"] = serde_json::json!("");
            }),
            ("duplicate name", |json| {
                json["environment"]["fluids"][2]["name"] = serde_json::json!("water");
            }),
            ("missing name", |json| {
                json["environment"]["fluids"][0]
                    .as_object_mut()
                    .unwrap()
                    .remove("name");
            }),
            ("over the fluid index range", |json| {
                let entry = serde_json::json!({"name": "x", "viscosity": 1.0});
                let table: Vec<serde_json::Value> = (0..=FluidRegistry::MAX_FLUIDS)
                    .map(|index| {
                        let mut entry = entry.clone();
                        entry["name"] = serde_json::json!(format!("fluid{index}"));
                        entry
                    })
                    .collect();
                json["environment"]["fluids"] = serde_json::Value::Array(table);
            }),
        ];
        for (case, edit) in edits {
            let mut json = base.clone();
            edit(&mut json);
            assert!(
                matches!(
                    decode_tuning_payload(&serde_json::to_vec(&json).unwrap()),
                    Err(TuningPayloadError::Malformed { .. })
                ),
                "{case} must be rejected"
            );
        }

        // Exactly the index range is accepted.
        let mut at_limit = base;
        at_limit["environment"]["fluids"] = serde_json::Value::Array(
            (0..FluidRegistry::MAX_FLUIDS)
                .map(|index| serde_json::json!({"name": format!("fluid{index}"), "viscosity": 1.0}))
                .collect(),
        );
        let decoded = decode_tuning_payload(&serde_json::to_vec(&at_limit).unwrap()).unwrap();
        assert_eq!(
            decoded.environment.fluids.names().len(),
            FluidRegistry::MAX_FLUIDS
        );
    }

    #[test]
    fn payload_rejects_truncation_and_epoch_mismatch() {
        let encoded = encode_tuning_payload(&full_payload());
        assert!(matches!(
            decode_tuning_payload(&encoded[..encoded.len() - 1]),
            Err(TuningPayloadError::Truncated)
        ));

        let mut json: serde_json::Value = serde_json::from_slice(&encoded).unwrap();
        json["epoch"] = serde_json::json!(TUNING_PAYLOAD_EPOCH + 1);
        let mismatched = serde_json::to_vec(&json).unwrap();
        assert!(matches!(
            decode_tuning_payload(&mismatched),
            Err(TuningPayloadError::EpochMismatch {
                expected: TUNING_PAYLOAD_EPOCH,
                received
            }) if received == TUNING_PAYLOAD_EPOCH + 1
        ));

        let stale_shape = br#"{"epoch":1,"movement":null,"default_weapon":null}"#;
        assert!(matches!(
            decode_tuning_payload(stale_shape),
            Err(TuningPayloadError::EpochMismatch {
                expected: TUNING_PAYLOAD_EPOCH,
                received: 1,
            })
        ));
    }

    // Epoch 10 predates the host's level gravity. Its payload has no
    // `environment`, and it must explain its stale epoch rather than fail as a
    // missing field.
    #[test]
    fn payload_rejects_previous_epoch_without_level_gravity() {
        let mut json: serde_json::Value =
            serde_json::from_slice(&encode_tuning_payload(&full_payload())).unwrap();
        json.as_object_mut().unwrap().remove("environment");
        json["epoch"] = serde_json::json!(10);
        let previous_epoch = serde_json::to_vec(&json).unwrap();

        assert!(matches!(
            decode_tuning_payload(&previous_epoch),
            Err(TuningPayloadError::EpochMismatch {
                expected: TUNING_PAYLOAD_EPOCH,
                received: 10,
            })
        ));
    }

    // Epoch 11 predates descriptor `vault` tuning and the nullable
    // `swim.fluid_jump_velocity`. Its payload must report the stale epoch rather
    // than fail as a shape error on either field.
    #[test]
    fn payload_rejects_previous_epoch_without_vault_tuning() {
        let mut json: serde_json::Value =
            serde_json::from_slice(&encode_tuning_payload(&full_payload())).unwrap();
        json["epoch"] = serde_json::json!(11);
        let previous_epoch = serde_json::to_vec(&json).unwrap();

        assert!(matches!(
            decode_tuning_payload(&previous_epoch),
            Err(TuningPayloadError::EpochMismatch {
                expected: TUNING_PAYLOAD_EPOCH,
                received: 11,
            })
        ));
    }

    // Epoch 12 predates `charge.interruptedBy`. A payload stamped 12 must
    // report the stale epoch, even carrying the new field, rather than fail as
    // a shape error on it.
    #[test]
    fn payload_rejects_epoch_12_before_charge_interrupts() {
        let mut json: serde_json::Value =
            serde_json::from_slice(&encode_tuning_payload(&full_payload())).unwrap();
        assert_eq!(
            json["wieldables"][2]["secondary"]["charge"]["interruptedBy"]["vault"],
            serde_json::json!(false),
            "the fixture carries a charge interrupt map"
        );
        json["epoch"] = serde_json::json!(12);
        let previous_epoch = serde_json::to_vec(&json).unwrap();

        assert!(matches!(
            decode_tuning_payload(&previous_epoch),
            Err(TuningPayloadError::EpochMismatch {
                expected: TUNING_PAYLOAD_EPOCH,
                received: 12,
            })
        ));
    }

    // Epoch 13 predates `spawn_active_slot`. A payload stamped 13 must report
    // the stale epoch rather than fail as a shape error on the field.
    #[test]
    fn payload_rejects_epoch_13_before_spawn_active_slot() {
        let mut json: serde_json::Value =
            serde_json::from_slice(&encode_tuning_payload(&full_payload())).unwrap();
        json["epoch"] = serde_json::json!(13);
        json.as_object_mut().unwrap().remove("spawn_active_slot");
        let previous_epoch = serde_json::to_vec(&json).unwrap();

        assert!(matches!(
            decode_tuning_payload(&previous_epoch),
            Err(TuningPayloadError::EpochMismatch {
                expected: TUNING_PAYLOAD_EPOCH,
                received: 13,
            })
        ));
    }

    // Epoch 17 predates `statusNames`. A payload stamped 17 reports the stale
    // epoch, so a client never maps presence without the host's name table.
    #[test]
    fn payload_rejects_epoch_17_before_status_names() {
        let mut json: serde_json::Value =
            serde_json::from_slice(&encode_tuning_payload(&full_payload())).unwrap();
        json["epoch"] = serde_json::json!(17);
        let previous_epoch = serde_json::to_vec(&json).unwrap();
        assert!(matches!(
            decode_tuning_payload(&previous_epoch),
            Err(TuningPayloadError::EpochMismatch {
                expected: TUNING_PAYLOAD_EPOCH,
                received: 17,
            })
        ));
    }

    #[test]
    fn payload_rejects_epoch_18_before_decoding_an_implicit_life_state_table() {
        let mut json: serde_json::Value =
            serde_json::from_slice(&encode_tuning_payload(&full_payload())).unwrap();
        json["epoch"] = serde_json::json!(18);
        json["life_state_names"] = serde_json::json!(["alive", "down"]);
        assert!(matches!(
            decode_tuning_payload(&serde_json::to_vec(&json).unwrap()),
            Err(TuningPayloadError::EpochMismatch {
                expected: TUNING_PAYLOAD_EPOCH,
                received: 18,
            })
        ));
    }

    // Epoch 19 predates attack modes in the wieldable row: a client reading
    // one would predict every weapon in its own primary and send mode numbers
    // the host never interned.
    #[test]
    fn payload_rejects_epoch_19_before_attack_modes() {
        let mut json: serde_json::Value =
            serde_json::from_slice(&encode_tuning_payload(&full_payload())).unwrap();
        json["epoch"] = serde_json::json!(19);
        assert!(matches!(
            decode_tuning_payload(&serde_json::to_vec(&json).unwrap()),
            Err(TuningPayloadError::EpochMismatch {
                expected: TUNING_PAYLOAD_EPOCH,
                received: 19,
            })
        ));
    }

    // Epoch 21 predates `weapon_switch_speed`. A payload stamped 21 reports the
    // stale epoch rather than fail as a shape error on the field.
    #[test]
    fn payload_rejects_epoch_21_before_the_switch_speed() {
        let mut json: serde_json::Value =
            serde_json::from_slice(&encode_tuning_payload(&full_payload())).unwrap();
        json["epoch"] = serde_json::json!(21);
        json.as_object_mut().unwrap().remove("weapon_switch_speed");
        assert!(matches!(
            decode_tuning_payload(&serde_json::to_vec(&json).unwrap()),
            Err(TuningPayloadError::EpochMismatch {
                expected: TUNING_PAYLOAD_EPOCH,
                received: 21,
            })
        ));
    }

    // Epoch 24 predates strikes and `weapon_attack_speed`: the same report.
    #[test]
    fn payload_rejects_epoch_24_and_25_before_resource_split() {
        assert_eq!(TUNING_PAYLOAD_EPOCH, 26);
        let mut json: serde_json::Value =
            serde_json::from_slice(&encode_tuning_payload(&full_payload())).unwrap();
        for stale in [24_u32, 25_u32] {
            json["epoch"] = serde_json::json!(stale);
            if stale == 24 {
                json.as_object_mut().unwrap().remove("weapon_attack_speed");
            }
            assert!(matches!(
                decode_tuning_payload(&serde_json::to_vec(&json).unwrap()),
                Err(TuningPayloadError::EpochMismatch {
                    expected: TUNING_PAYLOAD_EPOCH,
                    received,
                }) if received == stale
            ));
        }
    }

    // A row's modes reach the client's descriptor with the host's numbers,
    // its default, route and switch delay.
    #[test]
    fn payload_modes_project_into_the_descriptor_with_host_numbers() {
        let payload = full_payload();
        let row = payload.wieldables[0].as_ref().unwrap();
        let descriptor = row.weapon_descriptor();
        let numbers: Vec<_> = descriptor
            .modes
            .iter()
            .map(|mode| (mode.name.as_str(), mode.number))
            .collect();
        assert_eq!(numbers, [("semi", 4), ("burst", 2)]);
        assert_eq!(descriptor.default_mode.as_deref(), Some("semi"));
        assert_eq!(descriptor.mode_switch_ms, 250);
        assert_eq!(
            descriptor.secondary_route,
            Some(postretro_foundation::AttackModeRoute::Cycle)
        );
        descriptor.validate().expect("the modal row validates");
    }

    // A row's `mode_numbers` name one distinct, nonzero host number per listed
    // mode. A short list, a zero or a repeat would stamp a mode with a number
    // the host never interned, or two modes with one.
    #[test]
    fn payload_rejects_mode_numbers_that_are_not_one_per_mode() {
        for (numbers, reason) in [
            (vec![4], "`mode_numbers` lists 1 numbers for 2 modes"),
            (vec![4, 2, 7], "`mode_numbers` lists 3 numbers for 2 modes"),
            (vec![4, 0], "`mode_numbers[1]` is zero"),
            (vec![2, 2], "`mode_numbers[1]` repeats number 2"),
        ] {
            let mut payload = full_payload();
            payload.wieldables[0].as_mut().unwrap().mode_numbers = numbers;
            let error = decode_tuning_payload(&encode_tuning_payload(&payload)).unwrap_err();
            assert!(
                matches!(error, TuningPayloadError::InvalidWeapon(_)),
                "{error}"
            );
            assert!(error.to_string().contains(reason), "{error}");
        }
    }

    #[test]
    fn payload_json_matches_committed_fixture() {
        let actual = String::from_utf8(encode_tuning_payload(&full_payload())).unwrap();
        if std::env::var_os(BLESS_ENV).is_some() {
            let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(FIXTURE_PATH);
            fs::write(path, actual).expect("write tuning payload fixture");
            return;
        }

        assert_eq!(
            actual,
            include_str!("tests/fixtures/tuning_payload.expected.json").trim_end_matches('\n'),
            "tuning payload JSON changed; bump TUNING_PAYLOAD_EPOCH for a semantic payload change, or re-bless with {BLESS_ENV}=1 for a non-semantic rendering change"
        );
    }
    #[test]
    fn payload_carries_host_scale_bases_and_charge_expression_and_rejects_other_scope() {
        use postretro_foundation::{
            ActivationCharge, ActivationStepDescriptor, ActivationTrigger, AmmoResource,
            CompiledActivation, IrNode, IrValue, ShotScaleDescriptor, WeaponActivationDescriptor,
        };
        let mut payload = full_payload();
        let row = payload.wieldables[0].as_mut().unwrap();
        row.damage = 13.0;
        row.range = 230.0;
        row.block_during_reload = Some(true);
        row.ammo = Some(AmmoResource::direct("plasma", 7));
        row.resolution = ResolutionMode::Projectile;
        row.projectile = Some(
            serde_json::from_value(serde_json::json!({
                "speed":57.0,"radius":0.25,"lifetimeMs":2500.0,
                "visual":{"body":{"kind":"sprite","sprite":"effects/host-bolt","size":2.0}}
            }))
            .unwrap(),
        );
        let mut secondary = WeaponActivationDescriptor::single(ActivationTrigger::Press, 400.0);
        secondary.charge = Some(ActivationCharge {
            min_ms: 200.0,
            full_ms: 1000.0,
            interrupted_by: None,
            view: None,
            body: None,
        });
        secondary.steps = vec![ActivationStepDescriptor::Shot {
            scale: Box::new(ShotScaleDescriptor {
                damage: NumberOrIr::Ir(IrNode::Add {
                    a: Box::new(IrNode::Mul {
                        a: Box::new(IrNode::Input {
                            name: "charge".into(),
                            owner: None,
                        }),
                        b: Box::new(IrNode::Const {
                            value: IrValue::Number(5.0),
                        }),
                    }),
                    b: Box::new(IrNode::Const {
                        value: IrValue::Number(1.0),
                    }),
                }),
                ..Default::default()
            }),
        }];
        row.secondary = Some(secondary);
        // The fixture row routes alt-fire through its modes; this row's alt-fire
        // is a lane of its own instead.
        row.secondary_route = None;
        let encoded = encode_tuning_payload(&payload);
        let decoded = decode_tuning_payload(&encoded).unwrap();
        assert_eq!(decoded, payload);
        let row = decoded.wieldables[0].as_ref().unwrap();
        assert_eq!(row.block_during_reload, Some(true));
        assert_eq!(row.projectile.as_ref().unwrap().speed, 57.0);
        assert_eq!(row.damage, 13.0);
        assert_eq!(row.ammo, payload.wieldables[0].as_ref().unwrap().ammo);
        let compiled =
            CompiledActivation::compile(row.secondary.as_ref().unwrap(), "fixture.secondary")
                .unwrap();
        assert_eq!(compiled.resolve_scales(0, 1.0).unwrap().damage, 6.0);
        let mut invalid: serde_json::Value = serde_json::from_slice(&encoded).unwrap();
        invalid["wieldables"][0]["secondary"]["steps"][0]["scale"]["damage"] =
            serde_json::json!({"op":"input","name":"player.health"});
        assert!(matches!(
            decode_tuning_payload(&serde_json::to_vec(&invalid).unwrap()),
            Err(TuningPayloadError::InvalidWeapon(_))
        ));
    }

    /// The host's payload for `full_payload`'s pawn with slot 2 firing a
    /// projectile whose descriptor `ghost` is `ghost`.
    fn payload_with_projectile_ghost(ghost: bool) -> TuningPayload {
        use postretro_foundation::{ProjectileBodyVisual, ProjectileDescriptor, ProjectileVisual};
        let mut wieldables = weapon_slots();
        let row = wieldables[2].as_mut().unwrap();
        row.resolution = ResolutionMode::Projectile;
        row.pellet_count = 1;
        row.projectile = Some(ProjectileDescriptor {
            speed: 30.0,
            radius: 0.1,
            lifetime_ms: 2_000.0,
            visual: ProjectileVisual {
                body: ProjectileBodyVisual::Sprite {
                    sprite: "sprites/projectiles/rocket.png".to_string(),
                    size: 0.2,
                    opacity: 1.0,
                    rotation: 0.0,
                    tint: [1.0; 3],
                    emissive: 0.0,
                    frame_duration_ms: None,
                },
                trail: None,
                light: None,
                impact_light: None,
            },
            ghost,
        });
        TuningPayload::new(Some(movement_descriptor()), wieldables, host_environment())
            .with_spawn_active_slot(2)
    }

    // `projectile.ghost` resolves on each peer from its own
    // descriptor. The host strips it, so flipping it encodes the same bytes:
    // whole-struct dedupe sends no new payload and the client keeps its pawn.
    #[test]
    fn projectile_ghost_flip_encodes_the_same_tuning_and_keeps_the_pawn() {
        let opted_in = payload_with_projectile_ghost(true);
        let opted_out = payload_with_projectile_ghost(false);
        assert_eq!(
            opted_in, opted_out,
            "the canonical payload drops the opt-in at construction"
        );
        assert!(opted_in.same_pawn_tuning(&opted_out));
        let encoded = encode_tuning_payload(&opted_in);
        assert_eq!(encoded, encode_tuning_payload(&opted_out));
        let json: serde_json::Value = serde_json::from_slice(&encoded).unwrap();
        assert!(
            json["wieldables"][2]["projectile"].get("ghost").is_none(),
            "the opt-in never rides the wire: {json}"
        );

        // A peer that sent the field anyway does not plant it in the client's
        // installed tuning either.
        let mut forged = json;
        forged["wieldables"][2]["projectile"]["ghost"] = serde_json::Value::Bool(true);
        let decoded = decode_tuning_payload(&serde_json::to_vec(&forged).unwrap()).unwrap();
        assert_eq!(decoded, opted_out);
    }
}
