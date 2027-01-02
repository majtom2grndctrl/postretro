// Weapon descriptor tuning plus live resource, cooldown, reload, and input-edge state.
// See: context/lib/entity_model.md §4, §5

use glam::Vec3;
use serde::{Deserialize, Serialize};
#[cfg(debug_assertions)]
use std::sync::Once;

use crate::components::weapon_resource::{
    EffectiveCellStats, EffectiveHeatStats, WeaponCell, WeaponHeat, fresh_heat_cell,
};
use crate::components::wieldable_state::WieldableState;
use crate::data_descriptors::{
    KnockbackDescriptor, ProjectileDescriptor, ReloadStyle, ResolutionMode, SplashDescriptor,
    WeaponDescriptor, WeaponResource,
};
pub use attack_modes::EffectiveMode;
#[cfg(test)]
use reload_feedback::RELOAD_FEEDBACK_STREAM_CAPACITY;
pub use reload_feedback::{
    ReloadFeedback, ReloadFeedbackConsumer, ReloadFeedbackObservation, ReloadFeedbackSample,
    ReloadFeedbackStream,
};

mod attack_modes;
mod carry;
mod early_end;
mod kept_press;
mod reload_feedback;
mod shown_swing;
mod struck;
pub use kept_press::KeptPress;
pub use shown_swing::ShownSwing;
pub use struck::{MAX_STRIKE_VICTIMS, StruckBodies};

pub const UNKNOWN_WEAPON_CREDIT_SOURCE: &str = "weapon.unknown";
/// Engine ceiling for the composed hitscan cone half-angle.
pub const MAX_EFFECTIVE_SPREAD_DEGREES: f32 = 45.0;

#[cfg(debug_assertions)]
static WARNED_UNKNOWN_CREDIT_SOURCE: Once = Once::new();

#[derive(Debug, Clone, PartialEq)]
pub struct EffectiveAmmoStats<'a> {
    pub ammo_type: &'a str,
    pub capacity: u32,
    pub cost_per_shot: u32,
    pub reload_ms: u32,
    pub reload_style: ReloadStyle,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EffectiveStats<'a> {
    pub damage: f32,
    pub knockback: Option<KnockbackDescriptor>,
    pub pellet_count: u32,
    pub spread_degrees: f32,
    pub range: f32,
    pub primary: &'a postretro_foundation::WeaponActivationDescriptor,
    pub secondary: Option<&'a postretro_foundation::WeaponActivationDescriptor>,
    /// The alt-fire selection route the resolved mode, else the weapon, sets.
    pub secondary_route: Option<&'a postretro_foundation::AttackModeRoute>,
    /// The attack mode these stats resolve, `None` on a weapon without modes.
    pub mode: Option<EffectiveMode<'a>>,
    pub resolution: ResolutionMode,
    pub projectile: Option<&'a ProjectileDescriptor>,
    pub splash: Option<&'a SplashDescriptor>,
    /// Model-local projectile origin authored on this weapon.
    pub muzzle_offset: Option<Vec3>,
    pub lower_ms: u32,
    pub raise_ms: u32,
    /// Per-weapon override of the mod-global reload-interrupt policy. This is
    /// deliberately unresolved: only the App-owned commit gates know the mod
    /// default.
    pub block_during_reload: Option<bool>,
    pub credit_source: &'a str,
    pub damage_type: Option<&'a str>,
    pub ammo: Option<EffectiveAmmoStats<'a>>,
    pub heat: Option<EffectiveHeatStats>,
    pub cell: Option<EffectiveCellStats>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WeaponAmmoTuning {
    pub ammo_type: String,
    pub capacity: u32,
    pub cost_per_shot: u32,
    pub reload_ms: u32,
    #[serde(default = "default_reload_style")]
    pub reload_style: ReloadStyle,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WeaponComponent {
    /// Canonical installed descriptor identity, distinct from authored damage credit.
    #[serde(default)]
    pub descriptor_identity: std::sync::Arc<str>,
    /// Controller clock for the active instance, independent of movement command progress.
    #[serde(default)]
    pub activation_clock: u32,
    #[serde(default)]
    pub last_activation_tick: Option<u32>,
    #[serde(default)]
    pub secondary_press_consumed: bool,
    /// Installed presentation data is shared by tick-time component clones.
    #[serde(default)]
    pub sounds: Option<std::sync::Arc<postretro_foundation::WeaponSounds>>,
    pub primary: std::sync::Arc<postretro_foundation::WeaponActivationDescriptor>,
    pub secondary: Option<std::sync::Arc<postretro_foundation::WeaponActivationDescriptor>>,
    /// An alt-fire selection route in place of `secondary`.
    #[serde(default)]
    pub secondary_route: Option<postretro_foundation::AttackModeRoute>,
    #[serde(skip)]
    pub activation_programs: postretro_foundation::WeaponActivationPrograms,
    /// The attack modes this weapon lists, in index order; empty lists none.
    #[serde(default)]
    pub attack_modes: std::sync::Arc<[postretro_foundation::InstalledAttackMode]>,
    /// This instance's applied mode, an index into `attack_modes`; `None` exactly
    /// when the weapon lists no modes.
    #[serde(default)]
    pub applied_mode: Option<u8>,
    #[serde(default)]
    pub mode_switch_ms: u32,
    /// The client tick from which starts may begin again after an applied mode
    /// change with a positive `mode_switch_ms`; cleared when the instance leaves
    /// its holder's inventory.
    #[serde(default)]
    pub mode_switch_hold_until: Option<u32>,
    /// A held primary or secondary input that a mode selection consumed or made:
    /// inert until released or pressed again. It follows its holder's switch to
    /// the incoming weapon.
    #[serde(default)]
    pub primary_held_past_selection: bool,
    #[serde(default)]
    pub secondary_held_past_selection: bool,
    /// On a connected client, the host instance (its tuning row's `instance`)
    /// this local instance last took its mode from; a row naming another
    /// instance hands it the host's mode. `None` elsewhere. Never persisted.
    #[serde(skip)]
    pub host_instance: Option<u32>,
    /// On a connected client, the owner pressed a selection on this instance
    /// that the host has not answered yet. A row naming a new host instance
    /// then records it but leaves the mode to the answer, which the host gives
    /// after applying the press to that instance. Never persisted.
    #[serde(skip)]
    pub selection_unanswered: bool,
    pub damage: f32,
    #[serde(default)]
    pub knockback: Option<KnockbackDescriptor>,
    #[serde(default)]
    pub pellet_count: u32,
    #[serde(default)]
    pub spread_degrees: f32,
    #[serde(default)]
    pub bloom_per_shot_degrees: f32,
    #[serde(default)]
    pub bloom_max_degrees: f32,
    #[serde(default)]
    pub bloom_decay_degrees_per_second: f32,
    #[serde(default)]
    pub bloom_decay_delay_ms: f32,
    #[serde(default)]
    pub movement_spread_degrees: f32,
    #[serde(default)]
    pub spread_vertical_bias: f32,
    pub range: f32,
    pub resolution: ResolutionMode,
    #[serde(default)]
    pub projectile: Option<ProjectileDescriptor>,
    #[serde(default)]
    pub splash: Option<SplashDescriptor>,
    /// Model-local projectile origin authored on this weapon.
    #[serde(default)]
    pub muzzle_offset: Option<Vec3>,
    #[serde(default)]
    pub lower_ms: u32,
    #[serde(default)]
    pub raise_ms: u32,
    #[serde(default)]
    pub block_during_reload: Option<bool>,
    /// Recovery this weapon still owes from its own shot. A raise is never part
    /// of it: `Raising` refuses fire by itself, so the raise's share ends with
    /// the state whichever way that state is left. Readers that show a cooldown
    /// take [`Self::shown_cooldown_ms`].
    pub cooldown_remaining_ms: f32,
    #[serde(default)]
    pub shoot_press_consumed: bool,
    #[serde(default)]
    pub reload_press_consumed: bool,
    /// A primary or secondary press made while a pawn-state gate (a vault)
    /// refused starts, with the button still held: replayed as a press on the
    /// first tick the gate opens, so a held press trigger fires without a
    /// re-press.
    #[serde(default)]
    pub primary_press_held_over_gate: bool,
    #[serde(default)]
    pub secondary_press_held_over_gate: bool,
    /// A release of a charge that a vault spares (`interruptedBy.vault:
    /// false`), made while the vault refused fire: held for the first open
    /// tick, where it releases if the trigger is still up.
    #[serde(default)]
    pub release_held_over_gate: Option<postretro_foundation::ActivationToken>,
    /// A press a melee action could not start yet. A mode change leaves it, so
    /// it starts what its button runs by then; whatever cuts a swing drops it.
    #[serde(skip)]
    pub kept_press: Option<KeptPress>,
    /// The latest swing, for what draws it. Read it through
    /// [`Self::swing_shown`]; whatever cuts a swing clears it.
    #[serde(skip)]
    pub swing: Option<ShownSwing>,
    /// The last strike that ran to its end or that its owner cancelled, until
    /// something else cuts the weapon's work. A strike neither live nor named here
    /// was cut.
    #[serde(skip)]
    pub finished_strike: Option<postretro_foundation::ActivationToken>,
    #[serde(default = "default_credit_source")]
    pub credit_source: String,
    /// The registered damage type this weapon's hits deal, by name. `None`
    /// deals the mod's default type, or stays untyped without one.
    #[serde(default)]
    pub damage_type: Option<std::sync::Arc<str>>,
    #[serde(default)]
    pub ammo: Option<WeaponAmmoTuning>,
    #[serde(default)]
    pub magazine: u32,
    /// Heat tuning and live state; exclusive with `ammo` and `cell`.
    #[serde(default)]
    pub heat: Option<WeaponHeat>,
    /// Cell tuning and live charge; exclusive with `ammo` and `heat`.
    #[serde(default)]
    pub cell: Option<WeaponCell>,
    #[serde(default)]
    pub state: WieldableState,
    #[serde(default)]
    pub state_remaining_ms: u32,
    #[serde(default)]
    pub state_total_ms: u32,
    /// Fractional elapsed milliseconds carried between fixed ticks. Public HUD
    /// and replication fields remain integer milliseconds; this remainder keeps
    /// their countdown from accumulating per-tick rounding bias.
    #[serde(default)]
    pub state_elapsed_sub_ms: f64,
    /// Rounds credited during the active reload. This is reset on every state
    /// transition into or out of reload activity, never inferred from magazine.
    #[serde(default)]
    pub reload_credited: u32,
    /// Monotonic per-instance shell counter used to seed deterministic pellet spread.
    #[serde(default)]
    pub shells_fired: u32,
    /// Sustained-fire bloom accumulated by resolved shots in neutral degrees.
    #[serde(default)]
    pub bloom_accumulator_degrees: f32,
    /// Idle time since the last resolved shot in milliseconds.
    #[serde(default)]
    pub bloom_idle_ms: f32,
    /// What this instance's live strike has hit; a strike cut or replaced takes
    /// its bodies with it.
    #[serde(skip)]
    pub struck: StruckBodies,
    /// Bounded endpoint stream with independent HUD and owner-projection cursors.
    #[serde(skip)]
    pub reload_feedback: ReloadFeedbackStream,
}

impl WeaponComponent {
    /// Cancel only future activation work, preserving resources and recovery. A
    /// combo ends with it, whether its strike is live or has finished, and so
    /// do a press kept to start next and the swing still being shown.
    pub fn cancel_activation(&mut self) -> Option<postretro_foundation::ActivationToken> {
        self.drop_strike_leftovers();
        if let WieldableState::Chained(_) = self.state {
            self.state = WieldableState::Idle;
        }
        let cursor = self.state.activation_cursor()?;
        self.state = WieldableState::Idle;
        Some(cursor.token)
    }

    /// The chain a start of `lane` in `mode` at client tick `start_tick`
    /// continues, which waits for no recovery.
    pub fn continued_chain(
        &self,
        lane: postretro_foundation::ActivationLane,
        mode: Option<u8>,
        start_tick: u32,
    ) -> Option<postretro_foundation::StrikeChain> {
        match self.state {
            WieldableState::Chained(chain) => Some(chain),
            _ => None,
        }
        .filter(|chain| chain.continues(lane, mode, start_tick))
    }

    /// A start the host refused ends the combo it belonged to, and never swung.
    pub fn end_refused_combo(&mut self, refused: postretro_foundation::ActivationToken) {
        self.swing.take_if(|swing| swing.token == refused);
        let combo_start = match self.state {
            WieldableState::Chained(chain) => Some(chain.combo_start),
            _ => self
                .state
                .activation_cursor()
                .and_then(|cursor| cursor.strike)
                .map(|strike| strike.combo_start),
        };
        if combo_start.is_some_and(|start| {
            postretro_foundation::refusal_ends_combo(refused.start_tick, start)
        }) {
            self.end_combo();
        }
    }

    /// Nothing continues the current combo. A strike already under way runs on.
    pub(super) fn end_combo(&mut self) {
        match &mut self.state {
            WieldableState::Chained(_) => self.state = WieldableState::Idle,
            WieldableState::Charging(cursor) | WieldableState::Executing(cursor) => {
                if let Some(strike) = cursor.strike.as_mut() {
                    strike.ticks.chain = None;
                }
            }
            _ => {}
        }
    }

    /// The generic attachment boundary reinstalls the serde-skipped activation
    /// programs after a component restore. Normal tick-time component clones
    /// already share them. A restore keeps the applied mode, whose index the
    /// serialized mode table names, and never resumes a serialized execution.
    /// The modes' interned numbers are not reachable from here: the restorer
    /// re-stamps them from the data registry's table
    /// ([`Self::stamp_attack_mode_numbers`]).
    pub fn ensure_activation_programs(&mut self) {
        if !self.activation_programs.is_installed() {
            self.cancel_activation();
            self.activation_programs =
                postretro_foundation::WeaponActivationPrograms::install_with_modes(
                    &self.primary,
                    self.secondary.as_deref(),
                    &self.attack_modes,
                );
        }
    }

    /// Time this weapon's strikes by `table`, the host's resolved timing. A
    /// changed strike cuts a running swing, as any tuning change does.
    pub fn time_strikes(&mut self, table: &std::sync::Arc<postretro_foundation::StrikeTimings>) {
        let modes = self.attack_modes.iter().map(|mode| &*mode.name);
        if self
            .activation_programs
            .time_strikes(table, &self.descriptor_identity, modes)
        {
            self.cancel_activation();
        }
    }

    pub fn from_descriptor(desc: &WeaponDescriptor) -> Self {
        Self::from_descriptor_with_canonical(desc, None)
    }

    pub fn from_descriptor_with_canonical(
        desc: &WeaponDescriptor,
        canonical_name: Option<&str>,
    ) -> Self {
        let ammo = ammo_tuning(desc);
        let magazine = ammo.as_ref().map_or(0, |ammo| ammo.capacity);
        let (heat, cell) = fresh_heat_cell(desc);
        let attack_modes = postretro_foundation::InstalledAttackMode::table(desc);
        Self {
            mode_switch_hold_until: None,
            primary_held_past_selection: false,
            secondary_held_past_selection: false,
            host_instance: None,
            selection_unanswered: false,
            descriptor_identity: canonical_name.unwrap_or("weapon.unknown").into(),
            activation_clock: 0,
            last_activation_tick: None,
            secondary_press_consumed: false,
            sounds: desc.sounds.clone().map(std::sync::Arc::new),
            primary: std::sync::Arc::new(desc.primary.clone()),
            secondary: desc.secondary.clone().map(std::sync::Arc::new),
            secondary_route: desc.secondary_route.clone(),
            activation_programs: postretro_foundation::WeaponActivationPrograms::install_with_modes(
                &desc.primary,
                desc.secondary.as_ref(),
                &attack_modes,
            ),
            attack_modes,
            applied_mode: desc.default_mode_index(),
            mode_switch_ms: desc.mode_switch_ms,
            damage: desc.damage,
            pellet_count: desc.pellet_count,
            spread_degrees: desc.spread_degrees,
            bloom_per_shot_degrees: desc.bloom_per_shot_degrees,
            bloom_max_degrees: desc.bloom_max_degrees,
            bloom_decay_degrees_per_second: desc.bloom_decay_degrees_per_second,
            bloom_decay_delay_ms: desc.bloom_decay_delay_ms,
            movement_spread_degrees: desc.movement_spread_degrees,
            spread_vertical_bias: desc.spread_vertical_bias,
            range: desc.range,
            resolution: desc.resolution,
            projectile: desc.projectile.clone(),
            splash: desc.splash.clone(),
            knockback: desc.knockback,
            muzzle_offset: desc.muzzle_offset.map(Vec3::from_array),
            lower_ms: desc.lower_ms,
            raise_ms: desc.raise_ms,
            block_during_reload: desc.block_during_reload,
            cooldown_remaining_ms: 0.0,
            shoot_press_consumed: false,
            reload_press_consumed: false,
            primary_press_held_over_gate: false,
            secondary_press_held_over_gate: false,
            release_held_over_gate: None,
            kept_press: None,
            swing: None,
            finished_strike: None,
            credit_source: resolve_credit_source(desc, canonical_name),
            damage_type: weapon_damage_type(desc),
            ammo,
            magazine,
            heat,
            cell,
            state: WieldableState::Idle,
            state_remaining_ms: 0,
            state_total_ms: 0,
            state_elapsed_sub_ms: 0.0,
            reload_credited: 0,
            shells_fired: 0,
            bloom_accumulator_degrees: 0.0,
            bloom_idle_ms: 0.0,
            struck: StruckBodies::default(),
            reload_feedback: ReloadFeedbackStream::default(),
        }
    }

    /// Milliseconds until this weapon is ready to fire, as `player.weaponCooldownMs`
    /// shows it: its own recovery, or what is left of its running raise when that
    /// is longer.
    pub fn shown_cooldown_ms(&self) -> f32 {
        let owed = self.cooldown_remaining_ms;
        // `max` would hide a broken recovery behind the raise.
        if self.state != WieldableState::Raising || !owed.is_finite() {
            return owed;
        }
        let raise_ms = f64::from(self.state_remaining_ms) - self.state_elapsed_sub_ms;
        owed.max(raise_ms as f32)
    }

    /// Stats resolved in this instance's applied mode.
    pub fn effective(&self) -> EffectiveStats<'_> {
        self.effective_in(self.applied_mode)
    }

    /// Stats resolved in `mode`, an index into `attack_modes`: the mode's lane
    /// actions, reach scale, damage type and projectile over the weapon's own.
    /// Augments, when built, compose on these mode-resolved stats.
    pub fn effective_in(&self, mode: Option<u8>) -> EffectiveStats<'_> {
        let installed = self.attack_mode(mode);
        let resolved = attack_modes::resolve(self, installed);
        EffectiveStats {
            damage: self.damage,
            pellet_count: self.pellet_count,
            spread_degrees: self.spread_degrees,
            range: self.range * resolved.range_scale,
            primary: resolved.primary,
            secondary: resolved.secondary,
            secondary_route: resolved.secondary_route,
            mode: installed.map(|(index, mode)| EffectiveMode {
                index,
                name: &mode.name,
                label: &mode.label,
            }),
            resolution: resolved.resolution,
            projectile: resolved.projectile,
            splash: resolved.splash,
            knockback: self.knockback,
            muzzle_offset: self.muzzle_offset,
            lower_ms: self.lower_ms,
            raise_ms: self.raise_ms,
            block_during_reload: self.block_during_reload,
            credit_source: &self.credit_source,
            damage_type: resolved.damage_type,
            ammo: self.ammo.as_ref().map(|ammo| EffectiveAmmoStats {
                ammo_type: &ammo.ammo_type,
                capacity: ammo.capacity,
                cost_per_shot: ammo.cost_per_shot,
                reload_ms: ammo.reload_ms,
                reload_style: ammo.reload_style,
            }),
            heat: self.heat.as_ref().map(WeaponHeat::effective),
            cell: self.cell.as_ref().map(WeaponCell::effective),
        }
    }

    /// Advance sustained-fire bloom recovery by one simulation or prediction step.
    pub fn tick_bloom(&mut self, dt_ms: f32) {
        let dt_ms = dt_ms.max(0.0);
        self.bloom_idle_ms += dt_ms;
        if self.bloom_idle_ms >= self.bloom_decay_delay_ms {
            self.bloom_accumulator_degrees = (self.bloom_accumulator_degrees
                - self.bloom_decay_degrees_per_second * (dt_ms / 1000.0))
                .max(0.0);
        }
    }

    /// Compose the current hitscan cone half-angle from authored and live state.
    pub fn effective_spread_degrees(&self, horizontal_speed: f32, run_speed: f32) -> f32 {
        let movement_term = if run_speed > 0.0 {
            self.movement_spread_degrees * (horizontal_speed / run_speed).clamp(0.0, 1.0)
        } else {
            0.0
        };
        (self.spread_degrees + self.bloom_accumulator_degrees + movement_term)
            .clamp(0.0, MAX_EFFECTIVE_SPREAD_DEGREES)
    }

    /// Record one resolved hitscan shell after it has sampled the current cone.
    pub fn apply_bloom_shot(&mut self) {
        self.bloom_accumulator_degrees = (self.bloom_accumulator_degrees
            + self.bloom_per_shot_degrees)
            .min(self.bloom_max_degrees);
        self.bloom_idle_ms = 0.0;
    }

    pub fn refresh_from_descriptor(&mut self, desc: &WeaponDescriptor) {
        self.cancel_activation();
        self.damage = desc.damage;
        self.pellet_count = desc.pellet_count;
        self.spread_degrees = desc.spread_degrees;
        self.bloom_per_shot_degrees = desc.bloom_per_shot_degrees;
        self.bloom_max_degrees = desc.bloom_max_degrees;
        self.bloom_decay_degrees_per_second = desc.bloom_decay_degrees_per_second;
        self.bloom_decay_delay_ms = desc.bloom_decay_delay_ms;
        self.movement_spread_degrees = desc.movement_spread_degrees;
        self.spread_vertical_bias = desc.spread_vertical_bias;
        self.range = desc.range;
        self.sounds = desc.sounds.clone().map(std::sync::Arc::new);
        self.primary = std::sync::Arc::new(desc.primary.clone());
        self.secondary = desc.secondary.clone().map(std::sync::Arc::new);
        self.secondary_route = desc.secondary_route.clone();
        let previous_mode = self
            .attack_mode(self.applied_mode)
            .map(|(_, mode)| mode.name.clone());
        self.attack_modes = postretro_foundation::InstalledAttackMode::table(desc);
        self.applied_mode =
            attack_modes::keep_listed_mode(desc, &self.attack_modes, previous_mode.as_deref());
        self.mode_switch_ms = desc.mode_switch_ms;
        self.damage_type = weapon_damage_type(desc);
        self.activation_programs =
            postretro_foundation::WeaponActivationPrograms::install_with_modes(
                &desc.primary,
                desc.secondary.as_ref(),
                &self.attack_modes,
            );
        self.resolution = desc.resolution;
        self.projectile = desc.projectile.clone();
        self.splash = desc.splash.clone();
        self.knockback = desc.knockback;
        self.muzzle_offset = desc.muzzle_offset.map(Vec3::from_array);
        self.lower_ms = desc.lower_ms;
        self.raise_ms = desc.raise_ms;
        self.block_during_reload = desc.block_during_reload;
        if let Some(credit_source) = desc.credit_source.as_ref() {
            self.credit_source = credit_source.clone();
        }
        self.refresh_resource(desc);
        // Hot reload preserves resources, recovery, equip/reload timing, input edges,
        // shell counter and bloom; charge/execution was cancelled before installing tuning. An
        // absent `creditSource` also keeps the already-resolved spawn-time default so
        // canonical defaults do not regress to `weapon.unknown` on reload.
    }
}

pub(super) fn ammo_tuning(desc: &WeaponDescriptor) -> Option<WeaponAmmoTuning> {
    match desc.resource.as_ref()? {
        WeaponResource::Ammo(ammo) => Some(WeaponAmmoTuning {
            ammo_type: ammo.ammo_type.clone(),
            capacity: ammo.magazine,
            cost_per_shot: ammo.cost_per_shot,
            reload_ms: ammo.reload_ms,
            reload_style: ammo.reload_style,
        }),
        WeaponResource::Heat(_) | WeaponResource::Cell(_) => None,
    }
}

fn weapon_damage_type(desc: &WeaponDescriptor) -> Option<std::sync::Arc<str>> {
    desc.damage_type
        .as_ref()
        .and_then(|handle| handle.handle("weapon.damageType").ok())
        .map(|handle| std::sync::Arc::from(handle.name()))
}

fn resolve_credit_source(desc: &WeaponDescriptor, canonical_name: Option<&str>) -> String {
    if let Some(credit_source) = desc.credit_source.as_ref() {
        return credit_source.clone();
    }
    if let Some(canonical_name) = canonical_name {
        return canonical_name.to_string();
    }
    warn_unknown_credit_source_once();
    UNKNOWN_WEAPON_CREDIT_SOURCE.to_string()
}

fn default_credit_source() -> String {
    UNKNOWN_WEAPON_CREDIT_SOURCE.to_string()
}

const fn default_reload_style() -> ReloadStyle {
    ReloadStyle::Magazine
}

#[cfg(debug_assertions)]
fn warn_unknown_credit_source_once() {
    WARNED_UNKNOWN_CREDIT_SOURCE.call_once(|| {
        log::warn!(
            "weapon descriptor materialized without authored creditSource or canonical name; using {UNKNOWN_WEAPON_CREDIT_SOURCE}"
        );
    });
}

#[cfg(not(debug_assertions))]
fn warn_unknown_credit_source_once() {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data_descriptors::AmmoResource;

    fn descriptor(damage: f32, range: f32, cooldown_ms: f32) -> WeaponDescriptor {
        WeaponDescriptor {
            secondary_route: None,
            sounds: None,
            knockback: None,
            damage,
            pellet_count: 1,
            spread_degrees: 0.0,
            bloom_per_shot_degrees: 0.0,
            bloom_max_degrees: 0.0,
            bloom_decay_degrees_per_second: 0.0,
            bloom_decay_delay_ms: 0.0,
            movement_spread_degrees: 0.0,
            spread_vertical_bias: 0.0,
            range,
            primary: postretro_foundation::WeaponActivationDescriptor::single(
                postretro_foundation::ActivationTrigger::Press,
                cooldown_ms,
            ),
            secondary: None,
            resolution: ResolutionMode::Hitscan,
            projectile: None,
            splash: None,
            credit_source: None,
            viewmodel: None,
            placement: None,
            viewmodel_motion: None,
            quick_melee: Default::default(),
            clips: None,
            glow: None,
            impact: None,
            muzzle_offset: None,
            resource: None,
            lower_ms: 0,
            raise_ms: 0,
            block_during_reload: None,
            damage_type: None,
            modes: Vec::new(),
            default_mode: None,
            mode_switch_ms: 0,
        }
    }

    fn ammo_descriptor(
        ammo_type: &str,
        capacity: u32,
        cost_per_shot: u32,
        reload_ms: u32,
    ) -> WeaponDescriptor {
        let mut descriptor = descriptor(10.0, 20.0, 100.0);
        descriptor.resource = Some(WeaponResource::Ammo(AmmoResource {
            ammo_type: ammo_type.to_string(),
            magazine: capacity,
            cost_per_shot,
            reserve: 48,
            reload_ms,
            reload_style: ReloadStyle::Magazine,
        }));
        descriptor
    }

    #[test]
    fn from_descriptor_seeds_ammo_tuning_full_magazine_and_idle_reload() {
        let component =
            WeaponComponent::from_descriptor(&ammo_descriptor("bullets.light", 12, 2, 850));

        assert_eq!(
            component.ammo,
            Some(WeaponAmmoTuning {
                ammo_type: "bullets.light".to_string(),
                capacity: 12,
                cost_per_shot: 2,
                reload_ms: 850,
                reload_style: ReloadStyle::Magazine,
            })
        );
        assert_eq!(component.magazine, 12);
        assert_eq!(component.state, WieldableState::Idle);
        assert_eq!(component.state_remaining_ms, 0);
        assert_eq!(component.state_total_ms, 0);
        assert!((component.state_elapsed_sub_ms - 0.0).abs() < f64::EPSILON);
        assert_eq!(component.reload_credited, 0);
        assert_eq!(component.reload_feedback, ReloadFeedbackStream::default());
    }

    #[test]
    fn from_descriptor_without_resource_preserves_unlimited_fire_state() {
        let component = WeaponComponent::from_descriptor(&descriptor(10.0, 20.0, 100.0));

        assert_eq!(component.ammo, None);
        assert_eq!(component.magazine, 0);
        assert_eq!(component.state, WieldableState::Idle);
        assert_eq!(component.state_remaining_ms, 0);
        assert_eq!(component.state_total_ms, 0);
        assert_eq!(component.effective().ammo, None);
    }

    #[test]
    fn dynamic_accuracy_tuning_materializes_and_live_state_defaults_to_zero() {
        let mut descriptor = descriptor(10.0, 20.0, 100.0);
        descriptor.bloom_per_shot_degrees = 1.5;
        descriptor.bloom_max_degrees = 7.0;
        descriptor.bloom_decay_degrees_per_second = 3.0;
        descriptor.bloom_decay_delay_ms = 200.0;
        descriptor.movement_spread_degrees = 2.5;
        descriptor.spread_vertical_bias = 0.25;

        let component = WeaponComponent::from_descriptor(&descriptor);
        assert!((component.bloom_per_shot_degrees - 1.5).abs() < f32::EPSILON);
        assert!((component.bloom_max_degrees - 7.0).abs() < f32::EPSILON);
        assert!((component.bloom_decay_degrees_per_second - 3.0).abs() < f32::EPSILON);
        assert!((component.bloom_decay_delay_ms - 200.0).abs() < f32::EPSILON);
        assert!((component.movement_spread_degrees - 2.5).abs() < f32::EPSILON);
        assert!((component.spread_vertical_bias - 0.25).abs() < f32::EPSILON);
        assert!((component.bloom_accumulator_degrees - 0.0).abs() < f32::EPSILON);
        assert!((component.bloom_idle_ms - 0.0).abs() < f32::EPSILON);
    }

    #[test]
    fn bloom_shots_grow_to_cap_and_reset_idle_time() {
        let mut component = WeaponComponent::from_descriptor(&descriptor(10.0, 20.0, 100.0));
        component.spread_degrees = 2.0;
        component.bloom_per_shot_degrees = 2.0;
        component.bloom_max_degrees = 5.0;
        component.bloom_idle_ms = 120.0;

        assert!((component.effective_spread_degrees(0.0, 1.0) - 2.0).abs() < f32::EPSILON);
        component.apply_bloom_shot();
        assert!((component.bloom_accumulator_degrees - 2.0).abs() < f32::EPSILON);
        assert!((component.bloom_idle_ms - 0.0).abs() < f32::EPSILON);
        assert!((component.effective_spread_degrees(0.0, 1.0) - 4.0).abs() < f32::EPSILON);

        component.apply_bloom_shot();
        assert!((component.bloom_accumulator_degrees - 4.0).abs() < f32::EPSILON);
        component.apply_bloom_shot();
        assert!((component.bloom_accumulator_degrees - 5.0).abs() < f32::EPSILON);
    }

    #[test]
    fn bloom_holds_through_delay_then_decays_by_elapsed_tick_time() {
        let mut component = WeaponComponent::from_descriptor(&descriptor(10.0, 20.0, 100.0));
        component.bloom_accumulator_degrees = 4.0;
        component.bloom_decay_degrees_per_second = 2.0;
        component.bloom_decay_delay_ms = 250.0;

        component.tick_bloom(100.0);
        assert!((component.bloom_accumulator_degrees - 4.0).abs() < f32::EPSILON);
        assert!((component.bloom_idle_ms - 100.0).abs() < f32::EPSILON);

        component.tick_bloom(150.0);
        assert!((component.bloom_accumulator_degrees - 3.7).abs() <= f32::EPSILON);
        assert!((component.bloom_idle_ms - 250.0).abs() < f32::EPSILON);

        component.tick_bloom(2_000.0);
        assert!((component.bloom_accumulator_degrees - 0.0).abs() < f32::EPSILON);
    }

    #[test]
    fn effective_spread_composes_movement_and_clamps_to_engine_ceiling() {
        let mut component = WeaponComponent::from_descriptor(&descriptor(10.0, 20.0, 100.0));
        component.spread_degrees = 2.0;
        component.bloom_accumulator_degrees = 3.0;
        component.movement_spread_degrees = 5.0;

        assert!((component.effective_spread_degrees(0.0, 10.0) - 5.0).abs() < f32::EPSILON);
        assert!((component.effective_spread_degrees(5.0, 10.0) - 7.5).abs() < f32::EPSILON);
        assert!((component.effective_spread_degrees(20.0, 10.0) - 10.0).abs() < f32::EPSILON);
        assert!((component.effective_spread_degrees(-1.0, 10.0) - 5.0).abs() < f32::EPSILON);
        assert!((component.effective_spread_degrees(20.0, 0.0) - 5.0).abs() < f32::EPSILON);

        component.spread_degrees = 44.0;
        component.bloom_accumulator_degrees = 10.0;
        assert!(
            (component.effective_spread_degrees(10.0, 10.0) - MAX_EFFECTIVE_SPREAD_DEGREES).abs()
                < f32::EPSILON
        );
    }

    #[test]
    fn zero_dynamic_accuracy_preserves_base_spread_bits() {
        let mut component = WeaponComponent::from_descriptor(&descriptor(10.0, 20.0, 100.0));
        component.spread_degrees = 4.125;

        assert_eq!(
            component.effective_spread_degrees(8.0, 10.0).to_bits(),
            component.spread_degrees.to_bits()
        );
    }

    #[test]
    fn deserialized_weapon_component_defaults_omitted_bloom_live_state() {
        let component = WeaponComponent::from_descriptor(&descriptor(10.0, 20.0, 100.0));
        let mut persisted = serde_json::to_value(component).unwrap();
        let fields = persisted
            .as_object_mut()
            .expect("weapon component serializes as an object");
        fields.remove("bloom_accumulator_degrees");
        fields.remove("bloom_idle_ms");

        let restored: WeaponComponent = serde_json::from_value(persisted).unwrap();
        assert!((restored.bloom_accumulator_degrees - 0.0).abs() < f32::EPSILON);
        assert!((restored.bloom_idle_ms - 0.0).abs() < f32::EPSILON);
    }

    #[test]
    fn weapon_sounds_share_installed_data_and_refresh_preserves_retained_component() {
        let mut descriptor = descriptor(10.0, 20.0, 100.0);
        descriptor.sounds = Some(postretro_foundation::WeaponSounds {
            fire: Some("sfx/original_fire".into()),
            impact: Some("sfx/original_hit".into()),
            ..Default::default()
        });
        let mut component = WeaponComponent::from_descriptor(&descriptor);
        let retained = component.clone();
        assert!(std::sync::Arc::ptr_eq(
            component.sounds.as_ref().unwrap(),
            retained.sounds.as_ref().unwrap(),
        ));

        descriptor.sounds.as_mut().unwrap().impact = Some("sfx/replacement_hit".into());
        component.refresh_from_descriptor(&descriptor);
        assert_eq!(
            component.sounds.as_ref().unwrap().impact.as_deref(),
            Some("sfx/replacement_hit")
        );
        assert_eq!(
            retained.sounds.as_ref().unwrap().impact.as_deref(),
            Some("sfx/original_hit")
        );

        descriptor.sounds = None;
        component.refresh_from_descriptor(&descriptor);
        assert!(component.sounds.is_none());
        assert_eq!(
            retained.sounds.as_ref().unwrap().fire.as_deref(),
            Some("sfx/original_fire")
        );
    }

    #[test]
    fn weapon_sounds_persistence_preserves_descriptor_value_shape_and_optional_default() {
        let sounds = serde_json::json!({
            "fire": "sfx/fire",
            "dryFire": "sfx/empty",
            "impact": "sfx/hit",
            "reloadStart": "sfx/reload_start",
            "reloadShell": "sfx/reload_shell",
            "reloadComplete": "sfx/reload_complete",
            "overheat": "sfx/overheat",
        });
        let mut descriptor = descriptor(10.0, 20.0, 100.0);
        descriptor.sounds = Some(serde_json::from_value(sounds.clone()).unwrap());
        let component = WeaponComponent::from_descriptor(&descriptor);
        let mut persisted = serde_json::to_value(&component).unwrap();
        assert_eq!(persisted["sounds"], sounds);

        let restored: WeaponComponent = serde_json::from_value(persisted.clone()).unwrap();
        assert_eq!(restored.sounds.as_deref(), descriptor.sounds.as_ref());
        assert_eq!(serde_json::to_value(&restored).unwrap()["sounds"], sounds);

        persisted.as_object_mut().unwrap().remove("sounds");
        let restored: WeaponComponent = serde_json::from_value(persisted).unwrap();
        assert!(restored.sounds.is_none());
    }

    #[test]
    fn muzzle_offset_materializes_refreshes_and_surfaces_effectively() {
        let mut descriptor = descriptor(10.0, 20.0, 100.0);
        descriptor.muzzle_offset = Some([0.2, -0.1, -0.7]);
        let mut component = WeaponComponent::from_descriptor(&descriptor);
        assert_eq!(component.muzzle_offset, Some(Vec3::new(0.2, -0.1, -0.7)));
        assert_eq!(component.effective().muzzle_offset, component.muzzle_offset);

        descriptor.muzzle_offset = Some([-0.3, 0.4, -1.1]);
        component.refresh_from_descriptor(&descriptor);
        assert_eq!(component.muzzle_offset, Some(Vec3::new(-0.3, 0.4, -1.1)));
    }

    #[test]
    fn equip_timing_materializes_and_refreshes_with_descriptor_tuning() {
        let mut descriptor = descriptor(10.0, 20.0, 100.0);
        descriptor.lower_ms = 25;
        descriptor.raise_ms = 40;
        descriptor.block_during_reload = Some(true);
        let mut component = WeaponComponent::from_descriptor(&descriptor);

        assert_eq!(component.lower_ms, 25);
        assert_eq!(component.raise_ms, 40);
        assert_eq!(component.effective().lower_ms, 25);
        assert_eq!(component.effective().raise_ms, 40);
        assert_eq!(component.effective().block_during_reload, Some(true));

        descriptor.lower_ms = 60;
        descriptor.raise_ms = 75;
        descriptor.block_during_reload = Some(false);
        component.refresh_from_descriptor(&descriptor);

        assert_eq!(component.lower_ms, 60);
        assert_eq!(component.raise_ms, 75);
        assert_eq!(component.effective().lower_ms, 60);
        assert_eq!(component.effective().raise_ms, 75);
        assert_eq!(component.effective().block_during_reload, Some(false));
    }

    #[test]
    fn effective_projects_authored_ammo_stats() {
        let mut descriptor = ammo_descriptor("shells.heavy", 8, 1, 1200);
        let Some(WeaponResource::Ammo(ammo)) = descriptor.resource.as_mut() else {
            panic!("expected ammo resource");
        };
        ammo.reload_style = ReloadStyle::PerShell;
        let component = WeaponComponent::from_descriptor(&descriptor);

        assert_eq!(
            component.effective().ammo,
            Some(EffectiveAmmoStats {
                ammo_type: "shells.heavy",
                capacity: 8,
                cost_per_shot: 1,
                reload_ms: 1200,
                reload_style: ReloadStyle::PerShell,
            })
        );
    }

    #[test]
    fn refresh_updates_ammo_tuning_and_preserves_all_live_state() {
        let mut component =
            WeaponComponent::from_descriptor(&ammo_descriptor("bullets", 12, 1, 800));
        component.magazine = 3;
        component.state = WieldableState::Reloading;
        component.state_remaining_ms = 275;
        component.state_total_ms = 800;
        component.state_elapsed_sub_ms = 0.625;
        let feedback_tick = component.begin_reload_feedback_tick();
        component.publish_reload_feedback(ReloadFeedback::Started, feedback_tick);
        component.reload_credited = 2;
        component.cooldown_remaining_ms = 42.0;
        component.shoot_press_consumed = true;
        component.reload_press_consumed = true;

        component.refresh_from_descriptor(&ammo_descriptor("cells", 30, 3, 1400));

        assert_eq!(
            component.ammo,
            Some(WeaponAmmoTuning {
                ammo_type: "cells".to_string(),
                capacity: 30,
                cost_per_shot: 3,
                reload_ms: 1400,
                reload_style: ReloadStyle::Magazine,
            })
        );
        assert_eq!(component.effective().ammo.unwrap().reload_ms, 1400);
        assert_eq!(component.magazine, 3);
        assert_eq!(component.state, WieldableState::Reloading);
        assert_eq!(component.state_remaining_ms, 275);
        assert_eq!(component.state_total_ms, 800);
        assert!((component.state_elapsed_sub_ms - 0.625).abs() < f64::EPSILON);
        assert_eq!(
            component
                .reload_feedback_sample(ReloadFeedbackConsumer::Hud)
                .endpoint
                .map(|endpoint| endpoint.feedback),
            Some(ReloadFeedback::Started)
        );
        assert_eq!(component.reload_credited, 2);
        assert!((component.cooldown_remaining_ms - 42.0).abs() < f32::EPSILON);
        assert!(component.shoot_press_consumed);
        assert!(component.reload_press_consumed);
    }

    #[test]
    fn weapon_ammo_tuning_persistence_defaults_and_round_trips_reload_style() {
        let legacy: WeaponAmmoTuning = serde_json::from_value(serde_json::json!({
            "ammo_type": "shells.heavy",
            "capacity": 8,
            "cost_per_shot": 1,
            "reload_ms": 1200,
        }))
        .unwrap();
        assert_eq!(legacy.reload_style, ReloadStyle::Magazine);

        let per_shell = WeaponAmmoTuning {
            ammo_type: "shells.heavy".to_string(),
            capacity: 8,
            cost_per_shot: 1,
            reload_ms: 1200,
            reload_style: ReloadStyle::PerShell,
        };
        let persisted = serde_json::to_value(&per_shell).unwrap();
        assert_eq!(persisted["reload_style"], serde_json::json!("perShell"));
        assert_eq!(
            serde_json::from_value::<WeaponAmmoTuning>(persisted).unwrap(),
            per_shell
        );
    }

    #[test]
    fn refresh_can_remove_ammo_tuning_without_aborting_live_reload() {
        let mut component =
            WeaponComponent::from_descriptor(&ammo_descriptor("bullets", 12, 1, 800));
        component.magazine = 4;
        component.state = WieldableState::Reloading;
        component.state_remaining_ms = 300;
        component.state_total_ms = 800;

        component.refresh_from_descriptor(&descriptor(10.0, 20.0, 100.0));

        assert_eq!(component.ammo, None);
        assert_eq!(component.magazine, 4);
        assert_eq!(component.state_remaining_ms, 300);
        assert_eq!(component.state_total_ms, 800);
        let (progress, is_reloading) = component.reload_status();
        assert!((progress - 0.625).abs() < f32::EPSILON);
        assert!(is_reloading);
    }

    #[test]
    fn reload_status_exposes_lifecycle_endpoints_and_timer_without_ammo_tuning() {
        let mut component =
            WeaponComponent::from_descriptor(&ammo_descriptor("bullets", 12, 1, 800));
        component.state_remaining_ms = 600;
        component.state_total_ms = 800;
        component.state = WieldableState::Reloading;
        let (progress, is_reloading) = component.reload_status();
        assert!((progress - 0.25).abs() < f32::EPSILON);
        assert!(is_reloading);

        let feedback_tick = component.begin_reload_feedback_tick();
        component.publish_reload_feedback(ReloadFeedback::Started, feedback_tick);
        let (progress, is_reloading) = component.reload_status();
        assert!((progress - 0.0).abs() < f32::EPSILON);
        assert!(is_reloading);
        component.reload_feedback = ReloadFeedbackStream::default();
        let feedback_tick = component.begin_reload_feedback_tick();
        component.publish_reload_feedback(ReloadFeedback::Completed, feedback_tick);
        component.state_remaining_ms = 0;
        let (progress, is_reloading) = component.reload_status();
        assert!((progress - 1.0).abs() < f32::EPSILON);
        assert!(is_reloading);

        component.ammo = None;
        component.reload_feedback = ReloadFeedbackStream::default();
        component.state_remaining_ms = 400;
        let (progress, is_reloading) = component.reload_status();
        assert!((progress - 0.5).abs() < f32::EPSILON);
        assert!(is_reloading);
    }

    #[test]
    fn reload_feedback_consumers_advance_independently_in_endpoint_order() {
        let mut component = WeaponComponent::from_descriptor(&descriptor(10.0, 20.0, 100.0));
        let first_tick = component.begin_reload_feedback_tick();
        component.publish_reload_feedback(ReloadFeedback::Started, first_tick);
        let second_tick = component.begin_reload_feedback_tick();
        component.publish_reload_feedback(ReloadFeedback::Completed, second_tick);

        let (hud_progress, hud_active) = component.reload_status();
        let (owner_progress, owner_active) = component.owner_reload_status();
        assert!((hud_progress - 0.0).abs() < f32::EPSILON);
        assert!(hud_active);
        assert!((owner_progress - 0.0).abs() < f32::EPSILON);
        assert!(owner_active);

        component.acknowledge_reload_feedback(ReloadFeedbackConsumer::OwnerProjection);
        let (hud_progress, _) = component.reload_status();
        let (owner_progress, _) = component.owner_reload_status();
        assert!((hud_progress - 0.0).abs() < f32::EPSILON);
        assert!((owner_progress - 1.0).abs() < f32::EPSILON);

        component.acknowledge_reload_feedback(ReloadFeedbackConsumer::Hud);
        let (hud_progress, _) = component.reload_status();
        assert!((hud_progress - 1.0).abs() < f32::EPSILON);
    }

    // Regression: a newly produced endpoint bypassed an older identical endpoint
    // while that older endpoint still needed a live separator.
    #[test]
    fn reload_feedback_live_separator_does_not_invert_fifo() {
        let mut component = WeaponComponent::from_descriptor(&descriptor(10.0, 20.0, 100.0));
        let first_tick = component.begin_reload_feedback_tick();
        component.publish_reload_feedback(ReloadFeedback::Completed, first_tick);
        component.acknowledge_reload_feedback(ReloadFeedbackConsumer::Hud);

        let older_tick = component.begin_reload_feedback_tick();
        component.publish_reload_feedback(ReloadFeedback::Completed, older_tick);
        let newer_tick = component.begin_reload_feedback_tick();
        component.publish_reload_feedback(ReloadFeedback::Started, newer_tick);

        let separator = component.reload_feedback_sample(ReloadFeedbackConsumer::Hud);
        assert!(separator.endpoint.is_none());
        component.acknowledge_reload_feedback(ReloadFeedbackConsumer::Hud);

        let older = component
            .reload_feedback_sample(ReloadFeedbackConsumer::Hud)
            .endpoint
            .unwrap();
        assert_eq!(older.feedback, ReloadFeedback::Completed);
        assert_eq!(older.producer_tick, older_tick);
        component.acknowledge_reload_feedback(ReloadFeedbackConsumer::Hud);

        let newer = component
            .reload_feedback_sample(ReloadFeedbackConsumer::Hud)
            .endpoint
            .unwrap();
        assert_eq!(newer.feedback, ReloadFeedback::Started);
        assert_eq!(newer.producer_tick, newer_tick);
    }

    // Regression: cancellation retained stale completion endpoints from earlier
    // simulation ticks.
    #[test]
    fn cancellation_retains_only_same_tick_completed_endpoints() {
        let mut component = WeaponComponent::from_descriptor(&descriptor(10.0, 20.0, 100.0));
        let stale_tick = component.begin_reload_feedback_tick();
        component.publish_reload_feedback(ReloadFeedback::Started, stale_tick);
        component.publish_reload_feedback(ReloadFeedback::Completed, stale_tick);
        let cancel_tick = component.begin_reload_feedback_tick();
        component.publish_reload_feedback(ReloadFeedback::Started, cancel_tick);
        component.publish_reload_feedback(ReloadFeedback::Completed, cancel_tick);

        component.clear_cancelled_reload_feedback(cancel_tick);

        for consumer in [
            ReloadFeedbackConsumer::Hud,
            ReloadFeedbackConsumer::OwnerProjection,
        ] {
            let endpoint = component
                .reload_feedback_sample(consumer)
                .endpoint
                .expect("same-tick completion survives");
            assert_eq!(endpoint.feedback, ReloadFeedback::Completed);
            assert_eq!(endpoint.producer_tick, cancel_tick);
            assert_eq!(endpoint.occurrences, 1);
        }
    }

    #[test]
    fn feedback_stream_coalesces_same_tick_run_with_observable_count() {
        let mut component = WeaponComponent::from_descriptor(&descriptor(10.0, 20.0, 100.0));
        let tick = component.begin_reload_feedback_tick();
        for _ in 0..300 {
            component.publish_reload_feedback(ReloadFeedback::Completed, tick);
        }

        for consumer in [
            ReloadFeedbackConsumer::Hud,
            ReloadFeedbackConsumer::OwnerProjection,
        ] {
            let sample = component.reload_feedback_sample(consumer);
            let endpoint = sample.endpoint.unwrap();
            assert_eq!(endpoint.occurrences, 300);
            assert!(endpoint.coalesced);
            assert_eq!(sample.lost_endpoints, 0);
        }
    }

    // Regression: a full backlog silently overwrote the tail endpoint type.
    #[test]
    fn feedback_stream_overflow_drops_oldest_and_reports_loss_to_both_consumers() {
        let mut component = WeaponComponent::from_descriptor(&descriptor(10.0, 20.0, 100.0));
        for index in 0..(RELOAD_FEEDBACK_STREAM_CAPACITY + 5) {
            let tick = component.begin_reload_feedback_tick();
            let feedback = if index % 2 == 0 {
                ReloadFeedback::Started
            } else {
                ReloadFeedback::Completed
            };
            component.publish_reload_feedback(feedback, tick);
        }

        for consumer in [
            ReloadFeedbackConsumer::Hud,
            ReloadFeedbackConsumer::OwnerProjection,
        ] {
            let sample = component.reload_feedback_sample(consumer);
            assert_eq!(sample.lost_endpoints, 5);
            let endpoint = sample.endpoint.unwrap();
            assert_eq!(endpoint.producer_tick, 6);
            assert_eq!(endpoint.feedback, ReloadFeedback::Completed);
        }
    }

    #[test]
    fn refresh_from_descriptor_updates_stats_and_preserves_live_state() {
        let mut component = WeaponComponent::from_descriptor_with_canonical(
            &descriptor(10.0, 20.0, 100.0),
            Some("reference_pistol"),
        );
        component.cooldown_remaining_ms = 42.0;
        component.shoot_press_consumed = true;
        component.state = WieldableState::Reloading;
        component.state_remaining_ms = 600;
        component.state_total_ms = 800;
        component.state_elapsed_sub_ms = 0.5;
        component.reload_credited = 3;
        component.shells_fired = 7;
        component.bloom_accumulator_degrees = 6.5;
        component.bloom_idle_ms = 120.0;

        let mut reloaded = descriptor(25.0, 80.0, 250.0);
        reloaded.pellet_count = 8;
        reloaded.spread_degrees = 4.0;
        reloaded.bloom_per_shot_degrees = 1.5;
        reloaded.bloom_max_degrees = 7.0;
        reloaded.bloom_decay_degrees_per_second = 3.0;
        reloaded.bloom_decay_delay_ms = 200.0;
        reloaded.movement_spread_degrees = 2.5;
        reloaded.spread_vertical_bias = 0.25;
        component.refresh_from_descriptor(&reloaded);

        assert!((component.damage - 25.0).abs() < f32::EPSILON);
        assert_eq!(component.pellet_count, 8);
        assert!((component.spread_degrees - 4.0).abs() < f32::EPSILON);
        assert!((component.bloom_per_shot_degrees - 1.5).abs() < f32::EPSILON);
        assert!((component.bloom_max_degrees - 7.0).abs() < f32::EPSILON);
        assert!((component.bloom_decay_degrees_per_second - 3.0).abs() < f32::EPSILON);
        assert!((component.bloom_decay_delay_ms - 200.0).abs() < f32::EPSILON);
        assert!((component.movement_spread_degrees - 2.5).abs() < f32::EPSILON);
        assert!((component.spread_vertical_bias - 0.25).abs() < f32::EPSILON);
        assert!((component.range - 80.0).abs() < f32::EPSILON);
        assert!((component.primary.recovery_ms - 250.0).abs() < f32::EPSILON);
        assert!((component.cooldown_remaining_ms - 42.0).abs() < f32::EPSILON);
        assert!(component.shoot_press_consumed);
        assert_eq!(component.state, WieldableState::Reloading);
        assert_eq!(component.state_remaining_ms, 600);
        assert_eq!(component.state_total_ms, 800);
        assert!((component.state_elapsed_sub_ms - 0.5).abs() < f64::EPSILON);
        assert_eq!(component.reload_credited, 3);
        assert_eq!(component.shells_fired, 7);
        assert!((component.bloom_accumulator_degrees - 6.5).abs() < f32::EPSILON);
        assert!((component.bloom_idle_ms - 120.0).abs() < f32::EPSILON);
        assert_eq!(component.credit_source, "reference_pistol");
    }

    #[test]
    fn from_descriptor_prefers_authored_credit_source_over_canonical_name() {
        let mut descriptor = descriptor(10.0, 20.0, 100.0);
        descriptor.credit_source = Some("plasma.primary".to_string());

        let component =
            WeaponComponent::from_descriptor_with_canonical(&descriptor, Some("plasma_rifle"));

        assert_eq!(component.credit_source, "plasma.primary");
        assert_eq!(component.effective().credit_source, "plasma.primary");
    }

    #[test]
    fn from_descriptor_uses_canonical_name_when_credit_source_is_absent() {
        let component = WeaponComponent::from_descriptor_with_canonical(
            &descriptor(10.0, 20.0, 100.0),
            Some("reference_pistol"),
        );

        assert_eq!(component.credit_source, "reference_pistol");
        assert_eq!(component.effective().credit_source, "reference_pistol");
    }

    #[test]
    fn from_descriptor_uses_unknown_fallback_without_authored_or_canonical_source() {
        let component = WeaponComponent::from_descriptor(&descriptor(10.0, 20.0, 100.0));

        assert_eq!(component.credit_source, UNKNOWN_WEAPON_CREDIT_SOURCE);
    }

    #[test]
    fn descriptor_and_refresh_preserve_direct_knockback_independently_of_damage() {
        let mut descriptor = descriptor(0.0, 20.0, 100.0);
        descriptor.knockback = Some(KnockbackDescriptor {
            speed: 12.0,
            upward_bias: 0.25,
            direction: None,
        });
        let mut component = WeaponComponent::from_descriptor(&descriptor);
        assert!((component.effective().knockback.unwrap().speed - 12.0).abs() < f32::EPSILON);
        descriptor.knockback = None;
        component.refresh_from_descriptor(&descriptor);
        assert!(component.effective().knockback.is_none());
    }

    #[test]
    fn descriptor_and_refresh_preserve_splash_tuning_in_effective_stats() {
        let mut descriptor = descriptor(10.0, 20.0, 100.0);
        descriptor.splash = Some(SplashDescriptor {
            knockback: None,
            radius: 8.0,
            min_fraction: 0.25,
            self_damage: false,
        });
        let mut component = WeaponComponent::from_descriptor(&descriptor);
        assert_eq!(component.effective().splash, descriptor.splash.as_ref());

        descriptor.splash = Some(SplashDescriptor {
            knockback: None,
            radius: 16.0,
            min_fraction: 0.5,
            self_damage: true,
        });
        component.refresh_from_descriptor(&descriptor);
        assert_eq!(component.effective().splash, descriptor.splash.as_ref());
    }

    #[test]
    fn refresh_from_descriptor_updates_authored_credit_source_when_present() {
        let mut component = WeaponComponent::from_descriptor_with_canonical(
            &descriptor(10.0, 20.0, 100.0),
            Some("reference_pistol"),
        );
        let mut reloaded = descriptor(25.0, 80.0, 250.0);
        reloaded.credit_source = Some("pistol.alt".to_string());

        component.refresh_from_descriptor(&reloaded);

        assert_eq!(component.credit_source, "pistol.alt");
    }
    #[test]
    fn activation_cache_clones_share_programs_and_restore_binds_once_on_attachment() {
        use crate::registry::{ComponentValue, EntityRegistry, Transform};
        let component = WeaponComponent::from_descriptor(&descriptor(10.0, 20.0, 100.0));
        let cloned = component.clone();
        assert!(std::sync::Arc::ptr_eq(
            component.activation_programs.primary.as_ref().unwrap(),
            cloned.activation_programs.primary.as_ref().unwrap()
        ));
        let json = serde_json::to_string(&component).unwrap();
        let restored: WeaponComponent = serde_json::from_str(&json).unwrap();
        assert!(!restored.activation_programs.is_installed());
        let mut registry = EntityRegistry::new();
        let entity = registry.spawn(Transform::default());
        registry
            .set_component_value(entity, ComponentValue::Weapon(restored))
            .unwrap();
        let installed = registry
            .get_component::<WeaponComponent>(entity)
            .unwrap()
            .activation_programs
            .primary
            .as_ref()
            .unwrap()
            .clone();
        let attached = registry
            .get_component::<WeaponComponent>(entity)
            .unwrap()
            .clone();
        registry.set_component(entity, attached).unwrap();
        assert!(std::sync::Arc::ptr_eq(
            &installed,
            registry
                .get_component::<WeaponComponent>(entity)
                .unwrap()
                .activation_programs
                .primary
                .as_ref()
                .unwrap()
        ));
    }
}
