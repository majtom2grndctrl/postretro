// Carried-seat and tuning-payload types shared by gameplay and netcode.
// See: context/lib/networking.md

use postretro_entities::components::inventory::WIELDABLE_SLOT_CAPACITY;
use postretro_entities::components::weapon_speed::NEUTRAL_WEAPON_SPEED;
use postretro_entities::{AmmoReserve, EntityId, EntityRegistry};
use postretro_foundation::{
    AmmoResource, AttackModeDescriptor, AttackModeRoute, HeatResource, KnockbackDescriptor,
    LifeStateProfile, PlayerMovementDescriptor, ProjectileDescriptor, QuickMeleeChoice,
    ResolutionMode, SplashDescriptor, WeaponActivationDescriptor, WeaponDescriptor,
    WeaponPlacementDescriptor,
};
use serde::{Deserialize, Serialize};

use crate::FluidMovementTable;

/// State retained by a session seat when its current pawn leaves a level.
///
/// A missing record deliberately seeds no defaults on a fresh seat.
#[derive(Debug, Clone)]
pub struct CarriedState {
    pub health_current: Option<f32>,
    /// Host-local authored name, independent of reload-lowered numeric ids.
    pub life_state: Option<String>,
    pub reserve: AmmoReserve,
    pub wieldables: [Option<String>; WIELDABLE_SLOT_CAPACITY],
    pub magazines: [Option<u32>; WIELDABLE_SLOT_CAPACITY],
    /// Each slot's applied attack-mode name, paired with `wieldables`; `None`
    /// for a slot whose weapon lists no modes. Names, never interned numbers.
    pub modes: [Option<String>; WIELDABLE_SLOT_CAPACITY],
    pub active_slot: usize,
    /// Each defense layer's value by layer name. The last-hit stamp is not
    /// carried, so a carried layer recharges from its first tick.
    pub layers: Vec<(String, f32)>,
    /// True when `CarriedState` came from a restored save or joining player
    /// (warns if counts or health clamp down to `max`), false when harvested
    /// across a level change (clamps silently, AC 11).
    pub warn_on_clamp: bool,
}

impl PartialEq for CarriedState {
    fn eq(&self, other: &Self) -> bool {
        self.health_current == other.health_current
            && self.life_state == other.life_state
            && self.reserve == other.reserve
            && self.wieldables == other.wieldables
            && self.magazines == other.magazines
            && self.modes == other.modes
            && self.active_slot == other.active_slot
            && self.layers == other.layers
    }
}

impl Default for CarriedState {
    fn default() -> Self {
        Self {
            health_current: None,
            life_state: None,
            reserve: AmmoReserve::new(),
            wieldables: std::array::from_fn(|_| None),
            magazines: [None; WIELDABLE_SLOT_CAPACITY],
            modes: std::array::from_fn(|_| None),
            active_slot: 0,
            layers: Vec::new(),
            warn_on_clamp: false,
        }
    }
}

/// Restore carried health after descriptor materialization.
///
/// Missing and nonpositive values keep the descriptor default so a fresh or
/// dead seat never materializes a dead pawn.
pub fn restore_carried_health(
    carried: Option<&CarriedState>,
    registry: &mut EntityRegistry,
    pawn: EntityId,
) {
    let Some((health_current, warn_on_clamp)) = carried
        .and_then(|state| state.health_current.map(|h| (h, state.warn_on_clamp)))
        .filter(|(health, _)| *health > 0.0)
    else {
        return;
    };
    registry.set_health_pending_settle(
        pawn,
        postretro_entities::components::health::HealthPendingSettle::Restore {
            carried: health_current,
            warn_on_clamp,
        },
    );
    postretro_entities::components::health::set_health_absolute(registry, pawn, health_current);
    postretro_entities::components::health::settle_health_now(registry, pawn, |_| {});
}

/// Restore carried layer values by name, only when carried health restores:
/// a seat carrying health 0 arrives with full layers. Each value clamps to
/// the capacity evaluated with the seat's per-owner values, so it waits on
/// the seat bind (or the next tick start) as a pending restore.
pub fn restore_carried_layers(
    carried: Option<&CarriedState>,
    registry: &mut EntityRegistry,
    pawn: EntityId,
) {
    use postretro_entities::components::defense_layers::{DefenseLayersComponent, LayerRefill};
    let Some(state) =
        carried.filter(|state| state.health_current.is_some_and(|health| health > 0.0))
    else {
        return;
    };
    let Ok(component) = registry.get_component::<DefenseLayersComponent>(pawn) else {
        return;
    };
    let mut component = component.clone();
    for (name, value) in &state.layers {
        if let Some(layer) = component
            .layers
            .iter_mut()
            .find(|layer| layer.name == *name)
        {
            layer.refill = LayerRefill::Restore(*value);
            // `max(0.0)` maps a NaN carried value to 0, so keep max-then-min
            // rather than `clamp`, which would pass NaN through.
            layer.value = value.max(0.0).min(layer.capacity);
        }
    }
    // The pawn was just read, so a failed write only means it despawned; the
    // restore is then moot.
    let _ = registry.set_component(pawn, component);
}

/// Bump whenever the payload's semantic contract changes. This is independent
/// of the bitcode wire version because the payload itself is JSON. 12: the
/// movement descriptor gains `vault` tuning, and `swim.fluid_jump_velocity`
/// becomes nullable (an epoch-11 reader rejects the null). 13: a weapon
/// action's `charge` gains `interruptedBy`, which the client's vault fire gate
/// reads (an epoch-12 reader rejects the unknown field). 14: the payload
/// gains `spawn_active_slot`, the slot the host composed the pawn active with,
/// which the client's install composition selects. An epoch-13 reader rejects
/// the payload on the epoch check; without the bump it would silently drop the
/// field and start on the first populated slot. 15: the movement descriptor's
/// `ground` gains `friction` and `stop_speed`, and ground friction runs every
/// grounded tick. An epoch-14 client would predict the old friction model
/// against a host running the new one; the epoch check rejects it instead.
/// 16: sorted life-state names, per-pawn capability profiles and table revision
/// supply the client prediction and reconcile gates. 17: a life-state profile
/// gains `assistable` (a literal or IR `radius` and `holdMs`); an epoch-16
/// reader rejects the unknown profile key. 18: the environment gains
/// `statusNames`, the host's status kinds in declaration order, which name the
/// bits of each entity's status presence. 19: the life-state name table
/// carries explicit ids so the payload can omit host-only NPC names. 20: a
/// wieldable row gains its attack modes with the host's interned numbers, the
/// default mode, the alt-fire route, `mode_switch_ms`, and the host instance
/// and the mode it applies; an epoch-19 client would predict every weapon in
/// its own primary and send numbers the host never interned. 21: the movement
/// descriptor's `capsule` gains `spacing_radius`; an epoch-20 client would drop
/// it and predict its pawn nearer to a teammate than the host lets it. 22: the
/// payload gains `weapon_switch_speed`, the pawn's evaluated switch speed; an
/// epoch-21 client would switch at the authored timing whatever its stats. 23:
/// the movement descriptor's `air` gains `climb_jump_cap`; an epoch-22 client
/// would predict its uphill jumps lower than the host launches them. In the same
/// epoch the movement descriptor gains `slopes`, always resolved, in place of
/// `ground.max_slope`, and `spacing_radius` moves out of `capsule` to sit beside
/// it: an epoch-22 client would refuse the payload for its missing `max_slope`.
/// 24: a projectile's trail is the name of a particle effect; an epoch-23
/// client would refuse the payload for a trail that is not an emitter block. 25:
/// an action's step may be a strike, carrying the length, window and chain the
/// host resolved, and the payload gains `weapon_attack_speed` and the pawn's
/// quick-melee weapons with what names each; an epoch-24 reader rejects the
/// strike, and would swing at the authored timing whatever its stats. 26: a
/// wieldable row splits `resource` into `ammo` (handle + optional magazine) and
/// `heat` (`perShot`), retiring `cell`.
pub const TUNING_PAYLOAD_EPOCH: u32 = 26;

/// Host-resolved values for one occupied wieldable slot.
///
/// The archetype is part of the payload because a connected client owns local
/// wieldable instances. It needs the canonical identity to materialize each
/// slot and select its presentation without consulting a host-only entity.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WieldableTuningPayload {
    pub canonical_name: String,
    /// Effective host placement after mod-default and per-weapon resolution.
    pub placement: WeaponPlacementDescriptor,
    /// Host-authored model-local projectile origin. Clients pair this with
    /// `placement` from this same row rather than consulting local content.
    pub muzzle_offset: Option<[f32; 3]>,
    pub range: f32,
    pub primary: WeaponActivationDescriptor,
    pub secondary: Option<WeaponActivationDescriptor>,
    pub damage: f32,
    pub knockback: Option<KnockbackDescriptor>,
    pub projectile: Option<ProjectileDescriptor>,
    pub splash: Option<SplashDescriptor>,
    pub ammo: Option<AmmoResource>,
    pub heat: Option<HeatResource>,
    pub pellet_count: u32,
    pub spread_degrees: f32,
    pub bloom_per_shot_degrees: f32,
    pub bloom_max_degrees: f32,
    pub bloom_decay_degrees_per_second: f32,
    pub bloom_decay_delay_ms: f32,
    pub movement_spread_degrees: f32,
    pub spread_vertical_bias: f32,
    pub resolution: ResolutionMode,
    pub lower_ms: u32,
    pub raise_ms: u32,
    pub block_during_reload: Option<bool>,
    /// The alt-fire selection route in place of `secondary`.
    pub secondary_route: Option<AttackModeRoute>,
    /// The listed attack modes, in list order, as the host resolved them. No
    /// mode names a damage type here: each peer reads its own.
    pub modes: Vec<AttackModeDescriptor>,
    /// Each listed mode's host-interned number, parallel to `modes`: the number
    /// a client's selection press sends and the host's conditions compare.
    pub mode_numbers: Vec<u32>,
    pub default_mode: Option<String>,
    pub mode_switch_ms: u32,
    /// What quick melee swings while this weapon is in hand, as the host resolved it:
    /// a named weapon is one of [`TuningPayload::quick_weapons`].
    pub quick_melee: QuickMeleeChoice,
    /// The host instance in this slot (its raw entity id) and the number of
    /// the mode it applies, 0 for none. Not gameplay tuning: a client adopts the
    /// mode only for an instance it has not seen, as on a pickup or a join, and
    /// otherwise keeps its own prediction, which the host's acknowledgement
    /// settles.
    pub instance: u32,
    pub applied_mode: u32,
}

impl WieldableTuningPayload {
    pub fn ammo_and_heat_from_weapon(
        weapon: &postretro_entities::components::weapon::WeaponComponent,
    ) -> (Option<AmmoResource>, Option<HeatResource>) {
        let ammo = weapon.ammo.as_ref().map(|ammo| AmmoResource {
            resource: AmmoResource::resource_handle(&ammo.ammo_type),
            magazine: ammo.capacity,
            cost_per_shot: ammo.cost_per_shot,
            reserve: 0,
            reload_ms: ammo.capacity.map(|_| ammo.reload_ms),
            reload_style: ammo.capacity.map(|_| ammo.reload_style),
        });
        let heat = weapon.heat.as_ref().map(|heat| heat.tuning);
        (ammo, heat)
    }
    /// The modes `weapon` lists, in list order, with their interned numbers.
    /// Each mode's damage type stays behind: a client reads its own.
    pub fn modes_from_weapon(
        weapon: &postretro_entities::components::weapon::WeaponComponent,
    ) -> (Vec<AttackModeDescriptor>, Vec<u32>) {
        weapon
            .attack_modes
            .iter()
            .map(|mode| {
                (
                    AttackModeDescriptor {
                        name: mode.name.to_string(),
                        label: (mode.label != mode.name).then(|| mode.label.to_string()),
                        primary: mode.primary.as_deref().cloned(),
                        secondary: mode.secondary.as_deref().cloned(),
                        secondary_route: mode.secondary_route.clone(),
                        range_scale: (mode.range_scale != 1.0).then_some(mode.range_scale),
                        damage_type: None,
                        projectile: mode.projectile.clone(),
                        splash: mode.splash.clone(),
                        clips: None,
                        number: mode.number,
                    },
                    mode.number,
                )
            })
            .unzip()
    }

    /// Project host-owned gameplay bases and expressions into a validated descriptor.
    pub fn weapon_descriptor(&self) -> WeaponDescriptor {
        let modes = self
            .modes
            .iter()
            .zip(
                self.mode_numbers
                    .iter()
                    .copied()
                    .chain(std::iter::repeat(0)),
            )
            .map(|(mode, number)| AttackModeDescriptor {
                number,
                ..mode.clone()
            })
            .collect();
        WeaponDescriptor {
            secondary_route: self.secondary_route.clone(),
            damage: self.damage,
            knockback: self.knockback,
            range: self.range,
            primary: self.primary.clone(),
            secondary: self.secondary.clone(),
            pellet_count: self.pellet_count,
            spread_degrees: self.spread_degrees,
            bloom_per_shot_degrees: self.bloom_per_shot_degrees,
            bloom_max_degrees: self.bloom_max_degrees,
            bloom_decay_degrees_per_second: self.bloom_decay_degrees_per_second,
            bloom_decay_delay_ms: self.bloom_decay_delay_ms,
            movement_spread_degrees: self.movement_spread_degrees,
            spread_vertical_bias: self.spread_vertical_bias,
            resolution: self.resolution,
            projectile: self.projectile.clone(),
            splash: self.splash.clone(),
            ammo: self.ammo.clone(),
            heat: self.heat,
            lower_ms: self.lower_ms,
            raise_ms: self.raise_ms,
            credit_source: None,
            viewmodel: None,
            sounds: None,
            placement: None,
            viewmodel_motion: None,
            quick_melee: self.quick_melee.clone(),
            clips: None,
            glow: None,
            impact: None,
            muzzle_offset: self.muzzle_offset,
            block_during_reload: self.block_during_reload,
            damage_type: None,
            modes,
            default_mode: self.default_mode.clone(),
            mode_switch_ms: self.mode_switch_ms,
        }
    }

    /// Clear the fields each peer resolves from its own descriptors: sound keys,
    /// strikes' and charges' clips, and the projectile's `ghost` opt-in, glow and
    /// `followGlow`. None is predicted simulation tuning, so a host change to one
    /// never resends tuning or rebuilds a client's pawn. The weapon's own glow
    /// and `impact` have no field here.
    pub fn strip_local_presentation(&mut self) {
        self.primary.strip_local_presentation();
        if let Some(secondary) = &mut self.secondary {
            secondary.strip_local_presentation();
        }
        if let Some(projectile) = &mut self.projectile {
            projectile.ghost = false;
            projectile.strip_glow();
        }
        for mode in &mut self.modes {
            for action in [&mut mode.primary, &mut mode.secondary]
                .into_iter()
                .flatten()
            {
                action.strip_local_presentation();
            }
            if let Some(projectile) = &mut mode.projectile {
                projectile.ghost = false;
                projectile.strip_glow();
            }
        }
    }

    /// Whether `other` carries the same tuning, its host `instance` and
    /// `applied_mode` aside: neither is gameplay tuning, so a resend for a host
    /// selection or a pickup rebuilds nothing on the client. Compared in place.
    pub fn same_tuning(&self, other: &Self) -> bool {
        // Exhaustive, so a new field joins the compare.
        let Self {
            canonical_name,
            placement,
            muzzle_offset,
            range,
            primary,
            secondary,
            damage,
            knockback,
            projectile,
            splash,
            ammo,
            heat,
            pellet_count,
            spread_degrees,
            bloom_per_shot_degrees,
            bloom_max_degrees,
            bloom_decay_degrees_per_second,
            bloom_decay_delay_ms,
            movement_spread_degrees,
            spread_vertical_bias,
            resolution,
            lower_ms,
            raise_ms,
            block_during_reload,
            secondary_route,
            modes,
            mode_numbers,
            default_mode,
            mode_switch_ms,
            quick_melee,
            instance: _,
            applied_mode: _,
        } = other;
        self.canonical_name == *canonical_name
            && self.placement == *placement
            && self.muzzle_offset == *muzzle_offset
            && self.range == *range
            && self.primary == *primary
            && self.secondary == *secondary
            && self.damage == *damage
            && self.knockback == *knockback
            && self.projectile == *projectile
            && self.splash == *splash
            && self.ammo == *ammo
            && self.heat == *heat
            && self.pellet_count == *pellet_count
            && self.spread_degrees == *spread_degrees
            && self.bloom_per_shot_degrees == *bloom_per_shot_degrees
            && self.bloom_max_degrees == *bloom_max_degrees
            && self.bloom_decay_degrees_per_second == *bloom_decay_degrees_per_second
            && self.bloom_decay_delay_ms == *bloom_decay_delay_ms
            && self.movement_spread_degrees == *movement_spread_degrees
            && self.spread_vertical_bias == *spread_vertical_bias
            && self.resolution == *resolution
            && self.lower_ms == *lower_ms
            && self.raise_ms == *raise_ms
            && self.block_during_reload == *block_during_reload
            && self.secondary_route == *secondary_route
            && self.modes == *modes
            && self.mode_numbers == *mode_numbers
            && self.default_mode == *default_mode
            && self.mode_switch_ms == *mode_switch_ms
            && self.quick_melee == *quick_melee
    }

    /// Validate the row as the client installs it. `mode_numbers` must name
    /// one distinct, nonzero number per listed mode: the client stamps them
    /// on its instance, and a selection press sends them back.
    pub fn validate(&self) -> Result<(), postretro_foundation::DescriptorError> {
        self.placement.validate()?;
        let invalid =
            |reason: String| postretro_foundation::DescriptorError::InvalidShape { reason };
        if self.mode_numbers.len() != self.modes.len() {
            return Err(invalid(format!(
                "`mode_numbers` lists {} numbers for {} modes",
                self.mode_numbers.len(),
                self.modes.len()
            )));
        }
        for (index, number) in self.mode_numbers.iter().enumerate() {
            if *number == postretro_foundation::NO_ATTACK_MODE {
                return Err(invalid(format!("`mode_numbers[{index}]` is zero")));
            }
            if self.mode_numbers[..index].contains(number) {
                return Err(invalid(format!(
                    "`mode_numbers[{index}]` repeats number {number}"
                )));
            }
        }
        self.weapon_descriptor().validate().map(|_| ())
    }
}

type SlotRows = Box<[Option<WieldableTuningPayload>; WIELDABLE_SLOT_CAPACITY]>;

/// Wieldable rows on the wire, one for each slot up to the last filled one, so
/// a payload grows with the weapons carried and not with the slot ceiling.
mod slot_rows {
    use serde::{Deserialize, Deserializer, Serializer, de::Error};

    use super::{SlotRows, TuningPayload, WIELDABLE_SLOT_CAPACITY, WieldableTuningPayload};

    pub fn serialize<S: Serializer>(rows: &SlotRows, serializer: S) -> Result<S::Ok, S::Error> {
        let filled = rows.iter().rposition(Option::is_some);
        serializer.collect_seq(&rows[..filled.map_or(0, |last| last + 1)])
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<SlotRows, D::Error> {
        let sent = Vec::<Option<WieldableTuningPayload>>::deserialize(deserializer)?;
        if sent.len() > WIELDABLE_SLOT_CAPACITY {
            return Err(D::Error::custom(format!(
                "{} wieldable rows exceed the {WIELDABLE_SLOT_CAPACITY} slots",
                sent.len()
            )));
        }
        let mut rows = TuningPayload::empty_wieldables();
        for (slot, row) in rows.iter_mut().zip(sent) {
            *slot = row;
        }
        Ok(rows)
    }
}

/// Host-resolved tuning for one participating pawn.
///
/// Movement is optional for pawn classes without a movement descriptor. The
/// wieldable array is capacity-sized so a slot's identity survives empty
/// positions; on the wire it ends at the last filled slot.
/// `movement.view_feel` and `movement.sounds` are always cleared
/// because they are local presentation rather than predicted simulation tuning;
/// this tuning payload omits sound keys, and the projectile `ghost` opt-in and
/// glow ([`WieldableTuningPayload::strip_local_presentation`]). Observer cues
/// carry frozen effective sound keys separately. `environment` is the host's
/// level state the client predicts against ([`EnvironmentTuning`]).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TuningPayload {
    epoch: u32,
    pub movement: Option<PlayerMovementDescriptor>,
    #[serde(with = "slot_rows")]
    pub wieldables: SlotRows,
    /// Archetype of the pawn's own quick-melee weapon, one of `quick_weapons`; `None`
    /// for a pawn with none.
    pub quick_melee: Option<String>,
    /// Every weapon that the pawn or a wieldable row names for quick melee, each once.
    pub quick_weapons: Vec<WieldableTuningPayload>,
    /// The wieldable slot the host composed this pawn's inventory active with
    /// (a carried selection after a level change or rejoin). Fixed at spawn and
    /// never tracking a later switch, so the host's whole-struct dedupe never
    /// resends tuning for one. A client composing its own inventory from this
    /// payload starts on it; one naming no populated slot falls back to the
    /// first populated slot. Not pawn tuning: [`Self::same_pawn_tuning`]
    /// ignores it.
    pub spawn_active_slot: usize,
    /// The speed the host last evaluated for this pawn's switches: the owning
    /// client divides each weapon's lower and raise by it, at the press. Only
    /// the result travels, because the authored expression may read host-local
    /// slots. Not pawn tuning: [`Self::same_pawn_tuning`] ignores it, so a
    /// change rebuilds nothing and leaves a switch in flight alone. The host
    /// still resends it, a run of changes at most four times a second.
    pub weapon_switch_speed: f32,
    /// The speed the host last evaluated for this pawn's strikes: the owning
    /// client latches it at each start, which declares it. Treated as
    /// [`Self::weapon_switch_speed`] is, and resent on the same clock.
    pub weapon_attack_speed: f32,
    pub environment: EnvironmentTuning,
    /// Player-declared names keyed by their id in the host's shared life-state
    /// table. A gap is a host-only state.
    pub life_state_names: Vec<(u8, String)>,
    pub life_state_profiles: Vec<(u8, LifeStateProfile)>,
    pub life_state_table_revision: u8,
}

/// Host level state a connected client resolves environment volumes against.
///
/// It rides every pawn's payload because the client never reads its own copy:
/// prediction and reconcile replay build their environment view from the
/// installed value. Whole-struct `PartialEq` dedupe on the host resends the
/// payload whenever a field here changes. Level-scoped, not pawn-scoped, so a
/// change here alone never rebuilds the client's pawn tuning.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EnvironmentTuning {
    /// The level default gravity, signed vertical m/s² (worldspawn
    /// `initialGravity`, then `setGravity`). Never a volume's gravity.
    pub level_gravity: f32,
    /// The host's fluid table, movement fields only: a connected client
    /// resolves level fluid names against this, never its own registry.
    pub fluids: FluidMovementTable,
    /// The host's status kinds in declaration order: bit `i` of an entity's
    /// replicated status presence names entry `i`. A client maps presence to
    /// its own statuses by these names; empty means no statuses.
    #[serde(rename = "statusNames", default)]
    pub status_names: Vec<String>,
}

impl TuningPayload {
    /// Allocate an empty 64-slot wieldable row array directly on the heap so
    /// callers never place the array on the stack.
    pub fn empty_wieldables() -> SlotRows {
        let mut items = Vec::with_capacity(WIELDABLE_SLOT_CAPACITY);
        items.resize_with(WIELDABLE_SLOT_CAPACITY, || None);
        items
            .into_boxed_slice()
            .try_into()
            .unwrap_or_else(|_| unreachable!("exact WIELDABLE_SLOT_CAPACITY length"))
    }

    pub fn new(
        mut movement: Option<PlayerMovementDescriptor>,
        mut wieldables: SlotRows,
        environment: EnvironmentTuning,
    ) -> Self {
        if let Some(descriptor) = movement.as_mut() {
            descriptor.view_feel = None;
            descriptor.sounds = None;
        }
        for weapon in wieldables.iter_mut().flatten() {
            weapon.strip_local_presentation();
        }
        Self {
            epoch: TUNING_PAYLOAD_EPOCH,
            movement,
            wieldables,
            quick_melee: None,
            quick_weapons: Vec::new(),
            spawn_active_slot: 0,
            weapon_switch_speed: NEUTRAL_WEAPON_SPEED,
            weapon_attack_speed: NEUTRAL_WEAPON_SPEED,
            life_state_names: Vec::new(),
            life_state_profiles: Vec::new(),
            life_state_table_revision: 0,
            environment,
        }
    }

    /// Name the pawn's own quick-melee weapon and give every one it carries. See
    /// [`Self::quick_melee`] and [`Self::quick_weapons`].
    pub fn with_quick_melee(
        mut self,
        own: Option<String>,
        mut weapons: Vec<WieldableTuningPayload>,
    ) -> Self {
        for weapon in &mut weapons {
            weapon.strip_local_presentation();
        }
        self.quick_melee = own;
        self.quick_weapons = weapons;
        self
    }

    /// Every weapon the payload carries, the quick-melee ones last.
    fn weapons(&self) -> impl Iterator<Item = &WieldableTuningPayload> {
        self.wieldables.iter().flatten().chain(&self.quick_weapons)
    }

    /// Every weapon the payload carries, the quick-melee ones last.
    pub fn weapons_mut(&mut self) -> impl Iterator<Item = &mut WieldableTuningPayload> {
        self.wieldables
            .iter_mut()
            .flatten()
            .chain(&mut self.quick_weapons)
    }

    /// Name the slot the host composed this pawn active with. See
    /// [`Self::spawn_active_slot`].
    pub fn with_spawn_active_slot(mut self, slot: usize) -> Self {
        self.spawn_active_slot = slot;
        self
    }

    /// Name the speed this pawn switches at. See [`Self::weapon_switch_speed`].
    pub fn with_weapon_switch_speed(mut self, speed: f32) -> Self {
        self.weapon_switch_speed = speed;
        self
    }

    /// Name the speed this pawn swings at. See [`Self::weapon_attack_speed`].
    pub fn with_weapon_attack_speed(mut self, speed: f32) -> Self {
        self.weapon_attack_speed = speed;
        self
    }

    /// Whether `other` carries the same pawn-scoped tuning (movement,
    /// wieldables, quick melee and life-state names/profiles/revision),
    /// whatever its environment, spawn slot or weapon speeds. A client keeps
    /// its live descriptor-derived pawn state across an environment-only or
    /// speed-only change, and across a resend that moves only a slot's host instance or
    /// applied mode ([`WieldableTuningPayload::same_tuning`]).
    pub fn same_pawn_tuning(&self, other: &Self) -> bool {
        self.movement == other.movement
            && self
                .wieldables
                .iter()
                .zip(&other.wieldables)
                .all(|(row, other)| match (row, other) {
                    (None, None) => true,
                    (Some(row), Some(other)) => row.same_tuning(other),
                    _ => false,
                })
            && self.quick_melee == other.quick_melee
            && self.quick_weapons.len() == other.quick_weapons.len()
            && self
                .quick_weapons
                .iter()
                .zip(&other.quick_weapons)
                .all(|(row, other)| row.same_tuning(other))
            && self.life_state_names == other.life_state_names
            && self.life_state_profiles == other.life_state_profiles
            && self.life_state_table_revision == other.life_state_table_revision
    }

    /// Construct the only intentionally non-canonical payload shape used by
    /// engine codec tests. The codec must clear this input's local view feel.
    #[cfg(feature = "test-support")]
    #[doc(hidden)]
    pub fn new_for_test_preserving_view_feel(
        movement: Option<PlayerMovementDescriptor>,
        wieldables: Box<[Option<WieldableTuningPayload>; WIELDABLE_SLOT_CAPACITY]>,
        environment: EnvironmentTuning,
    ) -> Self {
        Self {
            epoch: TUNING_PAYLOAD_EPOCH,
            movement,
            wieldables,
            quick_melee: None,
            quick_weapons: Vec::new(),
            spawn_active_slot: 0,
            weapon_switch_speed: NEUTRAL_WEAPON_SPEED,
            weapon_attack_speed: NEUTRAL_WEAPON_SPEED,
            life_state_names: Vec::new(),
            life_state_profiles: Vec::new(),
            life_state_table_revision: 0,
            environment,
        }
    }

    pub fn placement_for_slot(&self, slot: usize) -> Option<&WeaponPlacementDescriptor> {
        self.wieldables
            .get(slot)?
            .as_ref()
            .map(|wieldable| &wieldable.placement)
    }

    pub fn placement_for_archetype(&self, archetype: &str) -> Option<&WeaponPlacementDescriptor> {
        self.weapons()
            .find(|wieldable| wieldable.canonical_name == archetype)
            .map(|wieldable| &wieldable.placement)
    }

    pub fn muzzle_for_slot(&self, slot: usize) -> Option<&[f32; 3]> {
        self.wieldables.get(slot)?.as_ref()?.muzzle_offset.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::FluidMovementTuning;

    fn payload_with(level_gravity: f32, fluids: &[(&str, f32)]) -> TuningPayload {
        let fluids = FluidMovementTable::new(
            fluids
                .iter()
                .map(|&(name, viscosity)| FluidMovementTuning {
                    name: name.to_string(),
                    viscosity,
                })
                .collect(),
        )
        .expect("valid fixture table");
        TuningPayload::new(
            None,
            TuningPayload::empty_wieldables(),
            EnvironmentTuning {
                level_gravity,
                fluids,
                status_names: Vec::new(),
            },
        )
    }

    // The host resends on whole-struct inequality, so a level-gravity or
    // fluid-table change alone must read as a new payload while leaving pawn
    // tuning untouched: the client applies it without rebuilding its pawn.
    #[test]
    fn environment_change_is_a_new_payload_with_the_same_pawn_tuning() {
        let water = [("water", 2.0)];
        let before = payload_with(-9.81, &water);
        for after in [
            payload_with(-3.0, &water),
            payload_with(-9.81, &[("water", 2.0), ("lava", 9.0)]),
            payload_with(-9.81, &[("water", 4.0)]),
            payload_with(-9.81, &[]),
        ] {
            assert_ne!(before, after, "host dedupe must resend the change");
            assert!(before.same_pawn_tuning(&after));
        }
        assert_eq!(before, payload_with(-9.81, &water));
    }

    // A speed-only change must reach the owner without costing it the switch,
    // charge or burst it is in the middle of.
    #[test]
    fn weapon_speed_change_is_a_new_payload_with_the_same_pawn_tuning() {
        let before = payload_with(-9.81, &[]);
        assert_eq!(before.weapon_switch_speed, 1.0);
        assert_eq!(before.weapon_attack_speed, 1.0);
        for after in [
            before.clone().with_weapon_switch_speed(1.25),
            before.clone().with_weapon_attack_speed(1.25),
        ] {
            assert_ne!(before, after, "host dedupe must resend the change");
            assert!(before.same_pawn_tuning(&after));
        }
    }

    #[test]
    fn each_life_state_payload_field_changes_pawn_tuning() {
        let before = payload_with(-9.81, &[]);
        let mut changed = before.clone();
        changed.life_state_names.push((0, "alive".into()));
        assert!(!before.same_pawn_tuning(&changed));
        let mut changed = before.clone();
        changed
            .life_state_profiles
            .push((0, LifeStateProfile::default()));
        assert!(!before.same_pawn_tuning(&changed));
        let mut changed = before.clone();
        changed.life_state_table_revision = 1;
        assert!(!before.same_pawn_tuning(&changed));
    }
}
