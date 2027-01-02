// Per-pawn values of the owner-private engine player slots.
// See: context/lib/scripting.md §5 (Per-player engine slots)

// One lookup from pawn to value, read straight from the pawn's components.
// Owner-private replication, the host HUD, player-event condition reads and
// `byPlayer` reads all call it, so no per-player copy can drift from the
// components it describes. Wire shaping stays with replication.

use crate::components::ammo_reserve::AmmoReserve;
use crate::components::health::HealthComponent;
use crate::components::immersion::ImmersionComponent;
use crate::components::inventory::Inventory;
use crate::components::limits::{health_max_now, resource_max_now, weapon_slots_now};
use crate::components::player_movement::PlayerMovementComponent;
use crate::components::weapon::{ReloadFeedbackConsumer, WeaponComponent};
use crate::ir::IrType;
use crate::registry::{EntityId, EntityRegistry};
use crate::slot_table::SlotValue;
use postretro_entities::engine_state_collections::{EngineStateFamily, OCCUPANCY_INSIDE_FIELD};
use postretro_foundation::{MovementStateKind, NO_ATTACK_MODE};

/// An owner-private engine player slot. The engine-state catalog marks
/// exactly these (`ReplicationScope::OwnerPrivatePlayer`); a catalog test
/// keeps the two in step.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PlayerSlot {
    Health,
    MaxHealth,
    Ammo,
    AmmoReserve,
    AmmoReserveMax,
    Heat,
    OverheatAt,
    Overheated,
    ReloadActive,
    ReloadProgress,
    WeaponCooldownMs,
    Swimming,
    Immersion,
    LifeStateMs,
    AssistProgress,
    AssistReceivedProgress,
    AttackMode,
    WeaponSlotsCurrent,
    WeaponSlotsMax,
}

impl PlayerSlot {
    pub const ALL: &'static [PlayerSlot] = &[
        PlayerSlot::Health,
        PlayerSlot::MaxHealth,
        PlayerSlot::Ammo,
        PlayerSlot::AmmoReserve,
        PlayerSlot::AmmoReserveMax,
        PlayerSlot::Heat,
        PlayerSlot::OverheatAt,
        PlayerSlot::Overheated,
        PlayerSlot::ReloadActive,
        PlayerSlot::ReloadProgress,
        PlayerSlot::WeaponCooldownMs,
        PlayerSlot::Swimming,
        PlayerSlot::Immersion,
        PlayerSlot::LifeStateMs,
        PlayerSlot::AssistProgress,
        PlayerSlot::AssistReceivedProgress,
        PlayerSlot::AttackMode,
        PlayerSlot::WeaponSlotsCurrent,
        PlayerSlot::WeaponSlotsMax,
    ];

    /// The stable dotted wire name.
    pub const fn name(self) -> &'static str {
        match self {
            PlayerSlot::Health => "player.health",
            PlayerSlot::MaxHealth => "player.maxHealth",
            PlayerSlot::Ammo => "player.ammo",
            PlayerSlot::AmmoReserve => "player.ammoReserve",
            PlayerSlot::AmmoReserveMax => "player.ammoReserveMax",
            PlayerSlot::Heat => "player.heat",
            PlayerSlot::OverheatAt => "player.overheatAt",
            PlayerSlot::Overheated => "player.overheated",
            PlayerSlot::ReloadActive => "player.reloadActive",
            PlayerSlot::ReloadProgress => "player.reloadProgress",
            PlayerSlot::WeaponCooldownMs => "player.weaponCooldownMs",
            PlayerSlot::Swimming => "player.swimming",
            PlayerSlot::Immersion => "player.immersion",
            PlayerSlot::LifeStateMs => "player.lifeStateMs",
            PlayerSlot::AssistProgress => "player.assistProgress",
            PlayerSlot::AssistReceivedProgress => "player.assistReceivedProgress",
            PlayerSlot::AttackMode => "player.attackMode",
            PlayerSlot::WeaponSlotsCurrent => "player.weaponSlots.current",
            PlayerSlot::WeaponSlotsMax => "player.weaponSlots.max",
        }
    }

    /// The IR type the slot projects to.
    pub const fn ir_type(self) -> IrType {
        match self {
            PlayerSlot::Overheated | PlayerSlot::ReloadActive | PlayerSlot::Swimming => {
                IrType::Bool
            }
            PlayerSlot::Health
            | PlayerSlot::MaxHealth
            | PlayerSlot::Ammo
            | PlayerSlot::AmmoReserve
            | PlayerSlot::AmmoReserveMax
            | PlayerSlot::Heat
            | PlayerSlot::OverheatAt
            | PlayerSlot::ReloadProgress
            | PlayerSlot::WeaponCooldownMs
            | PlayerSlot::Immersion
            | PlayerSlot::LifeStateMs
            | PlayerSlot::AssistProgress
            | PlayerSlot::AssistReceivedProgress
            | PlayerSlot::AttackMode
            | PlayerSlot::WeaponSlotsCurrent
            | PlayerSlot::WeaponSlotsMax => IrType::Number,
        }
    }

    /// Whether the slot reads the pawn's active weapon. The others read the
    /// pawn's own components, so an unarmed pawn has them: `attackMode` reads
    /// the inventory and holds 0 with no live, modal active weapon.
    pub const fn reads_active_weapon(self) -> bool {
        match self {
            PlayerSlot::Health
            | PlayerSlot::MaxHealth
            | PlayerSlot::Swimming
            | PlayerSlot::Immersion
            | PlayerSlot::LifeStateMs
            | PlayerSlot::AssistProgress
            | PlayerSlot::AssistReceivedProgress
            | PlayerSlot::AttackMode
            | PlayerSlot::WeaponSlotsCurrent
            | PlayerSlot::WeaponSlotsMax => false,
            PlayerSlot::Ammo
            | PlayerSlot::AmmoReserve
            | PlayerSlot::AmmoReserveMax
            | PlayerSlot::Heat
            | PlayerSlot::OverheatAt
            | PlayerSlot::Overheated
            | PlayerSlot::ReloadActive
            | PlayerSlot::ReloadProgress
            | PlayerSlot::WeaponCooldownMs => true,
        }
    }

    /// This slot's position in [`Self::ALL`].
    pub fn index(self) -> usize {
        self as usize
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|slot| slot.name() == name)
    }
}

/// How a reload slot is sampled. The other slots read the same either way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReloadRead {
    /// The weapon's state right now: per-tick readers.
    Current,
    /// One consumer's endpoint stream, so a reload shorter than that
    /// consumer's cadence still shows. The HUD and owner-private projection
    /// each keep their own cursor.
    Feedback(ReloadFeedbackConsumer),
}

/// The pawn's live active weapon: the wieldable slot it sits in and its
/// component.
#[derive(Debug, Clone, Copy)]
pub struct ActiveWeapon<'a> {
    pub slot: usize,
    pub entity: EntityId,
    pub weapon: &'a WeaponComponent,
}

/// The weapon in `pawn`'s active wieldable slot, when it is live.
pub fn active_weapon(registry: &EntityRegistry, pawn: EntityId) -> Option<ActiveWeapon<'_>> {
    if !registry.exists(pawn) {
        return None;
    }
    let inventory = registry.get_component::<Inventory>(pawn).ok()?;
    let entity = inventory.active_wieldable()?;
    let weapon = registry.get_component::<WeaponComponent>(entity).ok()?;
    Some(ActiveWeapon {
        slot: inventory.active_slot,
        entity,
        weapon,
    })
}

/// A per-player defense-layer slot, `player.defense.<layer>` or
/// `player.defense.<layer>.capacity`: the layer name and whether the slot
/// reads capacity. Layer names hold no `.`, so the split is unambiguous.
pub fn defense_slot(name: &str) -> Option<(&str, bool)> {
    use postretro_foundation::defense::{DEFENSE_CAPACITY_SUFFIX, PLAYER_DEFENSE_SLOT_PREFIX};
    let rest = name.strip_prefix(PLAYER_DEFENSE_SLOT_PREFIX)?;
    let (layer, capacity) = match rest.strip_suffix(DEFENSE_CAPACITY_SUFFIX) {
        Some(layer) => (layer, true),
        None => (rest, false),
    };
    (!layer.is_empty() && !layer.contains('.')).then_some((layer, capacity))
}

/// The value a defense-layer slot holds for `pawn`: the outer option says
/// whether `name` is one, the inner is `None` for a pawn without that layer.
/// Absent never falls back to another player's value.
pub fn defense_slot_value(
    registry: &EntityRegistry,
    name: &str,
    pawn: EntityId,
) -> Option<Option<SlotValue>> {
    let (layer, capacity) = defense_slot(name)?;
    let component = registry
        .get_component::<crate::components::defense_layers::DefenseLayersComponent>(pawn)
        .ok();
    Some(
        component
            .and_then(|component| component.layer(layer))
            .map(|layer| {
                SlotValue::Number(if capacity {
                    layer.capacity
                } else {
                    layer.value
                })
            }),
    )
}

/// A per-player resource slot, `player.resource.<name>` or
/// `player.resource.<name>.max`: the resource name and whether the slot reads
/// the limit (`max`). Resource names hold no `.`, so the split is unambiguous.
pub fn resource_slot(name: &str) -> Option<(&str, bool)> {
    use postretro_foundation::resources::{PLAYER_RESOURCE_SLOT_PREFIX, RESOURCE_MAX_SUFFIX};
    let rest = name.strip_prefix(PLAYER_RESOURCE_SLOT_PREFIX)?;
    let (resource, is_max) = match rest.strip_suffix(RESOURCE_MAX_SUFFIX) {
        Some(resource) => (resource, true),
        None => (rest, false),
    };
    (!resource.is_empty() && !resource.contains('.')).then_some((resource, is_max))
}

/// The value a resource slot holds for `pawn`: the outer option says whether
/// `name` is one, the inner is `None` when `pawn` has no [`AmmoReserve`] or
/// the resource is absent from it.
pub fn resource_slot_value(
    registry: &EntityRegistry,
    name: &str,
    pawn: EntityId,
) -> Option<Option<SlotValue>> {
    let (resource, is_max) = resource_slot(name)?;
    let reserve = registry.get_component::<AmmoReserve>(pawn).ok();
    Some(
        reserve
            .and_then(|reserve| reserve.entry(resource))
            .map(|entry| {
                SlotValue::Number(if is_max {
                    entry.max as f32
                } else {
                    entry.count() as f32
                })
            }),
    )
}

/// The tag an `occupancy.<tag>.inside` slot asks about. Allocates nothing: the
/// HUD asks it of every slot.
pub fn inside_slot(name: &str) -> Option<&str> {
    let (tag, field) = name.strip_prefix("occupancy.")?.rsplit_once('.')?;
    (field == OCCUPANCY_INSIDE_FIELD && EngineStateFamily::is_slot_safe_key(tag)).then_some(tag)
}

/// Whether `pawn` is inside a trigger or seam with the slot's tag, read from
/// the one record of it. `None` when `name` is no such slot.
pub fn inside_slot_value(
    registry: &EntityRegistry,
    name: &str,
    pawn: EntityId,
) -> Option<SlotValue> {
    let tag = inside_slot(name)?;
    let inside = registry.is_body_inside_tag(pawn, tag);
    Some(SlotValue::Boolean(inside))
}

/// The value `slot` holds for `pawn` right now, or `None` when the pawn has no
/// source for it. See [`player_slot_value_with`].
pub fn player_slot_value(
    registry: &EntityRegistry,
    slot: PlayerSlot,
    pawn: EntityId,
) -> Option<SlotValue> {
    player_slot_value_with(registry, slot, pawn, ReloadRead::Current)
}

/// The value `slot` holds for `pawn`, or `None` when the pawn has no source
/// for it. Absence is never filled with a default — a missing value must not
/// read as another player's, or as zero:
///
/// - health slots need a `HealthComponent`;
/// - `swimming` needs a `PlayerMovementComponent` (true in its `Swim` state),
///   and `immersion` the output-only `ImmersionComponent` host movement writes;
/// - every weapon slot needs a live weapon in the active wieldable slot;
/// - `attackMode` needs an `Inventory`, and reads the active weapon's applied
///   mode number, or 0 for an empty hand or a weapon listing no modes;
/// - ammo and reserve need a weapon that spends a resource, heat numbers a heat
///   weapon. `overheated` is false for any other weapon;
/// - a non-finite cooldown is absent.
pub fn player_slot_value_with(
    registry: &EntityRegistry,
    slot: PlayerSlot,
    pawn: EntityId,
    reload: ReloadRead,
) -> Option<SlotValue> {
    match slot {
        PlayerSlot::Health | PlayerSlot::MaxHealth => {
            let health = registry.get_component::<HealthComponent>(pawn).ok()?;
            let value = if slot == PlayerSlot::Health {
                health.current
            } else {
                health.max
            };
            return Some(SlotValue::Number(value));
        }
        PlayerSlot::LifeStateMs => {
            let movement = registry
                .get_component::<PlayerMovementComponent>(pawn)
                .ok()?;
            return Some(SlotValue::Number(
                life_state_milliseconds(movement.life_state_elapsed_ticks) as f32,
            ));
        }
        PlayerSlot::AssistProgress | PlayerSlot::AssistReceivedProgress => {
            let movement = registry
                .get_component::<PlayerMovementComponent>(pawn)
                .ok()?;
            // Received progress reads 0 while the pawn's state declares no
            // `assistable`, so a target revived in the pass reads 0 at once.
            let value = match slot {
                PlayerSlot::AssistProgress => movement.assist_progress,
                _ if movement.assistable => movement.assist_received_progress,
                _ => 0.0,
            };
            return Some(SlotValue::Number(value));
        }
        PlayerSlot::Swimming => {
            let movement = registry
                .get_component::<PlayerMovementComponent>(pawn)
                .ok()?;
            return Some(SlotValue::Boolean(
                movement.movement_state.kind() == MovementStateKind::Swim,
            ));
        }
        PlayerSlot::Immersion => {
            let immersion = registry.get_component::<ImmersionComponent>(pawn).ok()?;
            return Some(SlotValue::Number(immersion.immersion));
        }
        PlayerSlot::AttackMode => {
            registry.get_component::<Inventory>(pawn).ok()?;
            let number = active_weapon(registry, pawn).map_or(NO_ATTACK_MODE, |active| {
                applied_attack_mode_number(active.weapon)
            });
            return Some(SlotValue::Number(number as f32));
        }
        PlayerSlot::WeaponSlotsCurrent => {
            let inventory = registry.get_component::<Inventory>(pawn).ok()?;
            return Some(SlotValue::Number(
                inventory.occupied_wieldable_count() as f32
            ));
        }
        PlayerSlot::WeaponSlotsMax => {
            let inventory = registry.get_component::<Inventory>(pawn).ok()?;
            return Some(SlotValue::Number(f32::from(inventory.max_slots)));
        }
        _ => {}
    }

    let ActiveWeapon { weapon, .. } = active_weapon(registry, pawn)?;
    let reserve = registry.get_component::<AmmoReserve>(pawn).ok();
    weapon_slot_value(weapon, reserve, slot, reload)
}

/// The limit `slot` names for `pawn`, evaluated now: [`player_slot_value`] reads
/// it as the tick began. `None` for a slot that is no limit.
pub fn player_limit_now(
    registry: &EntityRegistry,
    slot: PlayerSlot,
    pawn: EntityId,
) -> Option<f32> {
    match slot {
        PlayerSlot::MaxHealth => health_max_now(registry, pawn),
        PlayerSlot::WeaponSlotsMax => weapon_slots_now(registry, pawn).map(f32::from),
        PlayerSlot::AmmoReserveMax => {
            let ammo = active_weapon(registry, pawn)?.weapon.effective().ammo?;
            resource_max_now(registry, pawn, ammo.ammo_type).map(|max| max as f32)
        }
        _ => None,
    }
}

/// The value a weapon slot holds for the pawn wielding `weapon` as its active
/// weapon, with that pawn's `reserve`. `None` for the pawn-component slots and
/// for a weapon slot this weapon has no source for (see [`player_slot_value_with`]).
pub fn weapon_slot_value(
    weapon: &WeaponComponent,
    reserve: Option<&AmmoReserve>,
    slot: PlayerSlot,
    reload: ReloadRead,
) -> Option<SlotValue> {
    let number = |value: f32| Some(SlotValue::Number(value));
    match slot {
        PlayerSlot::Health
        | PlayerSlot::MaxHealth
        | PlayerSlot::Swimming
        | PlayerSlot::Immersion
        | PlayerSlot::LifeStateMs
        | PlayerSlot::AssistProgress
        | PlayerSlot::AssistReceivedProgress
        | PlayerSlot::AttackMode
        | PlayerSlot::WeaponSlotsCurrent
        | PlayerSlot::WeaponSlotsMax => None,
        PlayerSlot::Ammo => weapon
            .effective()
            .ammo
            .filter(|ammo| ammo.capacity.is_some())
            .map(|_| SlotValue::Number(weapon.magazine as f32)),
        PlayerSlot::AmmoReserve => {
            let ammo = weapon.effective().ammo?;
            number(reserve.map_or(0, |reserve| reserve.available(ammo.ammo_type)) as f32)
        }
        PlayerSlot::AmmoReserveMax => {
            let ammo = weapon.effective().ammo?;
            let max = reserve
                .and_then(|reserve| reserve.max_for(ammo.ammo_type))
                .filter(|max| *max != u32::MAX)
                .unwrap_or(postretro_foundation::resources::DEFAULT_RESOURCE_MAX);
            number(max as f32)
        }
        PlayerSlot::Heat => number(weapon.heat.as_ref()?.heat),
        PlayerSlot::OverheatAt => number(weapon.heat.as_ref()?.effective().overheat_at),
        PlayerSlot::Overheated => Some(SlotValue::Boolean(
            weapon.heat.as_ref().is_some_and(|heat| heat.overheated),
        )),
        PlayerSlot::ReloadActive | PlayerSlot::ReloadProgress => {
            let (progress, active) = match reload {
                ReloadRead::Current => weapon.reload_state(),
                ReloadRead::Feedback(consumer) => {
                    let sample = weapon.reload_feedback_sample(consumer);
                    (sample.progress, sample.active)
                }
            };
            Some(if slot == PlayerSlot::ReloadActive {
                SlotValue::Boolean(active)
            } else {
                SlotValue::Number(progress)
            })
        }
        PlayerSlot::WeaponCooldownMs => {
            let shown = weapon.shown_cooldown_ms();
            shown.is_finite().then_some(SlotValue::Number(shown))
        }
    }
}

/// The interned number of `weapon`'s applied mode: the per-player
/// `player.attackMode` value. [`NO_ATTACK_MODE`] for a weapon listing none.
pub fn applied_attack_mode_number(weapon: &WeaponComponent) -> u32 {
    weapon
        .attack_mode(weapon.applied_mode)
        .map_or(NO_ATTACK_MODE, |(_, mode)| mode.number)
}

/// Floor once after multiplying ticks, preserving the exact fixed-step duration.
pub fn life_state_milliseconds(ticks: u32) -> u64 {
    (u64::from(ticks) * postretro_foundation::TICK_DURATION.as_micros() as u64) / 1_000
}
