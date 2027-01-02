//! Partial tuning update encoding, diffing, and client application.
//!
//! Full payloads carry `"wieldables"`; partial updates omit `"wieldables"` and
//! carry only changed sections (`movement`, `environment`, `life_states`,
//! `weapon_switch_speed`, `weapon_attack_speed`, `quick_melee`, `quick_weapons`,
//! and touched `rows`). Absent fields remain unchanged.

use std::collections::HashSet;

use postretro_combat_model::{
    EnvironmentTuning, TUNING_PAYLOAD_EPOCH, TuningPayload, WieldableTuningPayload,
    deserialize_slot_list,
};
use postretro_entities::components::inventory::WIELDABLE_SLOT_CAPACITY;
use postretro_foundation::{LifeStateProfile, PlayerMovementDescriptor};
use serde::de::IgnoredAny;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use super::{
    TuningPayloadError, payload_json_error, validate_life_states, validate_quick_melee,
    validate_status_names, validate_weapon_speed,
};

/// Serde adapter for `Option<Option<T>>`: absent = `None`, `null` = `Some(None)`,
/// value = `Some(Some(value))`.
mod double_option {
    use super::*;

    pub(super) fn serialize<S, T>(
        value: &Option<Option<T>>,
        serializer: S,
    ) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
        T: Serialize,
    {
        match value {
            None => serializer.serialize_none(),
            Some(None) => serializer.serialize_none(),
            Some(Some(inner)) => serializer.serialize_some(inner),
        }
    }

    pub(super) fn deserialize<'de, D, T>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
    where
        D: Deserializer<'de>,
        T: Deserialize<'de>,
    {
        Option::<T>::deserialize(deserializer).map(Some)
    }
}

/// Life-state names, profiles, and revision travel together as one unit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct LifeStatesUpdate {
    pub life_state_names: Vec<(u8, String)>,
    pub life_state_profiles: Vec<(u8, LifeStateProfile)>,
    pub life_state_table_revision: u8,
}

/// Sparse delta over an already-installed [`TuningPayload`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct TuningUpdate {
    pub epoch: u32,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "double_option"
    )]
    pub movement: Option<Option<PlayerMovementDescriptor>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub environment: Option<EnvironmentTuning>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub life_states: Option<LifeStatesUpdate>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weapon_switch_speed: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weapon_attack_speed: Option<f32>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "double_option"
    )]
    pub quick_melee: Option<Option<String>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub quick_weapons: Vec<WieldableTuningPayload>,
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "deserialize_slot_list"
    )]
    pub rows: Vec<(usize, Option<WieldableTuningPayload>)>,
}

impl TuningUpdate {
    pub(crate) fn empty() -> Self {
        Self {
            epoch: TUNING_PAYLOAD_EPOCH,
            movement: None,
            environment: None,
            life_states: None,
            weapon_switch_speed: None,
            weapon_attack_speed: None,
            quick_melee: None,
            quick_weapons: Vec::new(),
            rows: Vec::new(),
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.movement.is_none()
            && self.environment.is_none()
            && self.life_states.is_none()
            && self.weapon_switch_speed.is_none()
            && self.weapon_attack_speed.is_none()
            && self.quick_melee.is_none()
            && self.quick_weapons.is_empty()
            && self.rows.is_empty()
    }

    pub(crate) fn has_weapon_speed_change(&self) -> bool {
        self.weapon_switch_speed.is_some() || self.weapon_attack_speed.is_some()
    }

    pub(crate) fn only_weapon_speeds(&self) -> bool {
        self.has_weapon_speed_change()
            && self.movement.is_none()
            && self.environment.is_none()
            && self.life_states.is_none()
            && self.quick_melee.is_none()
            && self.quick_weapons.is_empty()
            && self.rows.is_empty()
    }
}

pub(crate) fn encode_tuning_update(update: &TuningUpdate) -> Vec<u8> {
    serde_json::to_vec(update).expect("tuning update only contains validated descriptor values")
}

/// Whether raw JSON bytes represent a full tuning payload (carries `"wieldables"`)
/// rather than a partial update.
pub(crate) fn is_full_payload_json(data: &[u8]) -> Result<bool, TuningPayloadError> {
    // The decode that follows reads the values.
    #[derive(Deserialize)]
    struct Keys {
        wieldables: Option<IgnoredAny>,
    }
    let keys: Keys = serde_json::from_slice(data).map_err(payload_json_error)?;
    Ok(keys.wieldables.is_some())
}

/// Decode a partial update JSON message.
pub(crate) fn decode_tuning_update(data: &[u8]) -> Result<TuningUpdate, TuningPayloadError> {
    serde_json::from_slice(data).map_err(payload_json_error)
}

/// Apply a validated [`TuningUpdate`] onto `previous`, rebuilding
/// `quick_weapons` in canonical [`Inventory::quick_weapons`] order (pawn's own
/// quick melee first, then wieldable slots `0..64` first-seen order) and
/// pruning unreferenced rows so host and client payloads match identically.
pub(crate) fn apply_tuning_update(
    previous: &TuningPayload,
    mut update: TuningUpdate,
) -> Result<TuningPayload, TuningPayloadError> {
    if update.epoch != TUNING_PAYLOAD_EPOCH {
        return Err(TuningPayloadError::EpochMismatch {
            expected: TUNING_PAYLOAD_EPOCH,
            received: update.epoch,
        });
    }
    let mut seen_slots = [false; WIELDABLE_SLOT_CAPACITY];
    for (slot, row) in &mut update.rows {
        if *slot >= WIELDABLE_SLOT_CAPACITY {
            return Err(TuningPayloadError::InvalidRow(format!(
                "slot index {slot} exceeds capacity {WIELDABLE_SLOT_CAPACITY}"
            )));
        }
        if seen_slots[*slot] {
            return Err(TuningPayloadError::InvalidRow(format!(
                "duplicate slot index {slot}"
            )));
        }
        seen_slots[*slot] = true;
        if let Some(weapon) = row.as_mut() {
            weapon.strip_local_presentation();
            weapon
                .validate()
                .map_err(TuningPayloadError::InvalidWeapon)?;
        }
    }

    let mut seen_quick: HashSet<String> = HashSet::with_capacity(update.quick_weapons.len());
    for weapon in &mut update.quick_weapons {
        if !seen_quick.insert(weapon.canonical_name.clone()) {
            return Err(TuningPayloadError::InvalidQuickMelee(format!(
                "duplicate weapon `{}` in update",
                weapon.canonical_name
            )));
        }
        weapon.strip_local_presentation();
        weapon
            .validate()
            .map_err(TuningPayloadError::InvalidWeapon)?;
    }

    let mut next = previous.clone();
    if let Some(mut movement) = update.movement {
        if let Some(descriptor) = movement.as_mut() {
            descriptor.view_feel = None;
            descriptor.sounds = None;
        }
        next.movement = movement;
    }
    if let Some(environment) = update.environment {
        next.environment = environment;
        validate_status_names(&next)?;
    }
    if let Some(life_states) = update.life_states {
        next.life_state_names = life_states.life_state_names;
        next.life_state_profiles = life_states.life_state_profiles;
        next.life_state_table_revision = life_states.life_state_table_revision;
        validate_life_states(&next)?;
    }
    if let Some(speed) = update.weapon_switch_speed {
        validate_weapon_speed("weapon_switch_speed", speed)?;
        next.weapon_switch_speed = speed;
    }
    if let Some(speed) = update.weapon_attack_speed {
        validate_weapon_speed("weapon_attack_speed", speed)?;
        next.weapon_attack_speed = speed;
    }
    if let Some(quick_melee) = update.quick_melee {
        next.quick_melee = quick_melee;
    }
    for (slot, row) in update.rows {
        next.wieldables[slot] = row;
    }

    let referenced = canonical_quick_weapon_order(&next);
    // Reject updates that carry a quick-weapon row nothing live references.
    for weapon in &update.quick_weapons {
        if !referenced
            .iter()
            .any(|name| *name == weapon.canonical_name.as_str())
        {
            return Err(TuningPayloadError::InvalidQuickMelee(format!(
                "unreferenced weapon `{}` in update",
                weapon.canonical_name
            )));
        }
    }
    let mut rebuilt_quick = Vec::with_capacity(referenced.len());
    for name in referenced {
        if let Some(updated) = update
            .quick_weapons
            .iter()
            .find(|row| row.canonical_name == name)
        {
            rebuilt_quick.push(updated.clone());
        } else if let Some(existing) = previous
            .quick_weapons
            .iter()
            .find(|row| row.canonical_name == name)
        {
            rebuilt_quick.push(existing.clone());
        } else {
            return Err(TuningPayloadError::InvalidQuickMelee(format!(
                "no row for named weapon `{name}`"
            )));
        }
    }
    next.quick_weapons = rebuilt_quick;
    validate_quick_melee(&next)?;
    Ok(next)
}

/// Ordered, deduplicated quick-weapon names referenced by `payload`: pawn's own
/// first, then wieldable slots `0..64` in slot order (matching
/// `Inventory::quick_weapons()`).
pub(crate) fn canonical_quick_weapon_order(payload: &TuningPayload) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut push = |name: &str| {
        if !out.iter().any(|existing| existing == name) {
            out.push(name.to_string());
        }
    };
    if let Some(own) = payload.quick_melee.as_deref() {
        push(own);
    }
    for row in payload.wieldables.iter().flatten() {
        if let Some(name) = row.quick_melee.over(None) {
            push(name);
        }
    }
    out
}

/// Compute the minimal [`TuningUpdate`] transforming `last` into `next`.
pub(crate) fn diff_payloads(last: &TuningPayload, next: &TuningPayload) -> TuningUpdate {
    let mut update = TuningUpdate::empty();
    if last.movement != next.movement {
        update.movement = Some(next.movement.clone());
    }
    if last.environment != next.environment {
        update.environment = Some(next.environment.clone());
    }
    if last.life_state_names != next.life_state_names
        || last.life_state_profiles != next.life_state_profiles
        || last.life_state_table_revision != next.life_state_table_revision
    {
        update.life_states = Some(LifeStatesUpdate {
            life_state_names: next.life_state_names.clone(),
            life_state_profiles: next.life_state_profiles.clone(),
            life_state_table_revision: next.life_state_table_revision,
        });
    }
    if last.weapon_switch_speed != next.weapon_switch_speed {
        update.weapon_switch_speed = Some(next.weapon_switch_speed);
    }
    if last.weapon_attack_speed != next.weapon_attack_speed {
        update.weapon_attack_speed = Some(next.weapon_attack_speed);
    }
    if last.quick_melee != next.quick_melee {
        update.quick_melee = Some(next.quick_melee.clone());
    }
    for slot in 0..WIELDABLE_SLOT_CAPACITY {
        if last.wieldables[slot] != next.wieldables[slot] {
            update.rows.push((slot, next.wieldables[slot].clone()));
        }
    }
    for row in &next.quick_weapons {
        let same = last
            .quick_weapons
            .iter()
            .find(|prev| prev.canonical_name == row.canonical_name)
            .is_some_and(|prev| prev == row);
        if !same {
            update.quick_weapons.push(row.clone());
        }
    }
    update
}
