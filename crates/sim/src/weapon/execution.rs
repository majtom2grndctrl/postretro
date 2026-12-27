// See: context/lib/entity_model.md §4, §5 · context/lib/networking.md
//! Central activation transitions and per-shot resource authority.
use super::melee::combo;
use super::{FireButtonState, WeaponFireAuthorization};
use postretro_combat_model::activation::{
    ActivationTermination, DueActivationShot, advance_activation, start_activation,
};
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::components::wieldable_state::WieldableState;
use postretro_foundation::{
    ActivationCursor, ActivationInput, ActivationLane, ActivationPhase, ActivationToken,
    CompiledActivation, CompiledStrike, DeclaredStrike, LiveStrike, ProjectileBodyVisual,
    ScaledShotValues, ShotId, ShotResourceCost, ShotScaleInputs, WeaponActivationDescriptor,
    composed_recovery_ms,
};
use std::sync::Arc;

#[derive(Debug, Clone, Copy)]
pub struct ActivationCommand {
    pub tick: u32,
    pub pawn: u32,
    pub real_command: bool,
    pub input: ActivationInput,
    /// Only the local/AI controller may synthesize explicit requests from held input.
    pub controller_starts: bool,
    pub primary: FireButtonState,
    pub secondary: FireButtonState,
}

#[derive(Debug, Clone)]
pub struct ResolvedActivationShot {
    pub shot_id: ShotId,
    pub charge: f32,
    /// Reserved in fixed-tick order before this shot grows bloom.
    pub shell_counter: u32,
    pub bloom_degrees: f32,
    pub program: Arc<CompiledActivation>,
    pub base: ShotScaleInputs,
    pub values: ScaledShotValues,
    pub action: Arc<WeaponActivationDescriptor>,
    pub recovery_ms: f32,
    /// The attack mode the execution started in, which every reader of this
    /// shot resolves through (`WeaponComponent::effective_in`).
    pub mode: Option<u8>,
    /// The strike this shot is, on a melee weapon.
    pub strike: Option<LiveStrike>,
}
#[derive(Debug, Clone, Default)]
pub struct WeaponActivationAdvance {
    /// Installed program bound before any later descriptor replacement.
    pub program: Option<Arc<CompiledActivation>>,
    pub initiated: Option<ActivationToken>,
    /// What the start that began this tick says of its strike.
    pub declared: DeclaredStrike,
    pub rejected: Option<ActivationToken>,
    pub execution_charge: Option<f32>,
    /// Retained even when this attempt is refused before debit.
    pub attempted: Option<ShotId>,
    pub shot: Option<ResolvedActivationShot>,
    /// The strike whose hit window is open this tick, for the host to sweep.
    /// It counts the machine's own ticks, so for a remote pawn, whose client
    /// declares its contacts, it means nothing.
    pub open_strike: Option<ResolvedActivationShot>,
    pub authorization: Option<WeaponFireAuthorization>,
    pub terminal: Option<(ActivationToken, ActivationTermination)>,
    pub overheat: bool,
}

impl PartialEq for ResolvedActivationShot {
    fn eq(&self, other: &Self) -> bool {
        self.shot_id == other.shot_id
            && self.charge == other.charge
            && self.shell_counter == other.shell_counter
            && self.bloom_degrees == other.bloom_degrees
            && self.base == other.base
            && self.values == other.values
            && self.action == other.action
            && self.recovery_ms == other.recovery_ms
            && self.mode == other.mode
            && self.strike == other.strike
    }
}
impl ResolvedActivationShot {
    /// The installed strike this shot is, on a melee weapon.
    pub fn compiled_strike(&self) -> Option<&CompiledStrike> {
        self.program.strikes.get(usize::from(self.strike?.index))
    }
    pub fn with_authoritative_charge(
        &self,
        charge: f32,
    ) -> Result<Self, postretro_foundation::ActivationScaleError> {
        let charge = if self.program.timing.charge.is_some() {
            charge
        } else {
            1.0
        };
        let values = self
            .program
            .resolve_scales(scale_row(self.shot_id, self.strike), charge)?
            .apply(self.base)?;
        let mut corrected = self.clone();
        corrected.charge = charge;
        corrected.values = values;
        Ok(corrected)
    }
}
impl PartialEq for WeaponActivationAdvance {
    fn eq(&self, other: &Self) -> bool {
        self.initiated == other.initiated
            && self.declared == other.declared
            && self.rejected == other.rejected
            && self.execution_charge == other.execution_charge
            && self.attempted == other.attempted
            && self.shot == other.shot
            && self.open_strike == other.open_strike
            && self.authorization == other.authorization
            && self.terminal == other.terminal
            && self.overheat == other.overheat
    }
}

/// The compiled program `lane` runs in `mode`, an index into the instance's
/// installed modes: a live execution passes its cursor's mode, a start the
/// instance's applied mode.
pub fn action_program(
    weapon: &WeaponComponent,
    mode: Option<u8>,
    lane: ActivationLane,
) -> Option<&Arc<CompiledActivation>> {
    weapon.activation_programs.lane(mode, lane)
}
/// The authored action `lane` runs in `mode`, beside [`action_program`].
pub fn action_descriptor(
    weapon: &WeaponComponent,
    mode: Option<u8>,
    lane: ActivationLane,
) -> Option<&Arc<WeaponActivationDescriptor>> {
    // A mode's override, which for secondary may be no activation (a route).
    let overridden = weapon.attack_mode(mode).and_then(|(_, mode)| match lane {
        ActivationLane::Primary => mode.primary.as_ref().map(Some),
        ActivationLane::Secondary => mode.overrides_secondary.then_some(mode.secondary.as_ref()),
    });
    // stat-seam: the seam's own fallback to the weapon's lane.
    overridden.unwrap_or(match lane {
        ActivationLane::Primary => Some(&weapon.primary),
        ActivationLane::Secondary => weapon.secondary.as_ref(),
    })
}

/// The controller chooses a request; remote authority never manufactures held restarts.
pub fn controller_activation_request(
    weapon: &WeaponComponent,
    primary: FireButtonState,
    secondary: FireButtonState,
    tick: u32,
) -> Option<ActivationToken> {
    let eligible = |lane, button: FireButtonState, consumed: bool| {
        action_program(weapon, weapon.applied_mode, lane).is_some_and(|program| {
            match program.trigger {
                postretro_foundation::ActivationTrigger::Press => button.pressed && !consumed,
                postretro_foundation::ActivationTrigger::Hold => {
                    button.active
                        && (weapon.state.allows_fire()
                            || weapon.state == WieldableState::ShellLoading)
                        && (weapon.cooldown_remaining_ms <= 0.0
                            || weapon
                                .continued_chain(lane, weapon.applied_mode, tick)
                                .is_some())
                        && !weapon.mode_switch_holds(tick)
                }
            }
        })
    };
    let lane = if eligible(
        ActivationLane::Secondary,
        secondary,
        weapon.secondary_press_consumed,
    ) {
        ActivationLane::Secondary
    } else if eligible(
        ActivationLane::Primary,
        primary,
        weapon.shoot_press_consumed,
    ) {
        ActivationLane::Primary
    } else {
        return None;
    };
    Some(ActivationToken {
        start_tick: tick,
        lane,
    })
}

/// The scale row a shot resolves: its ordinal, or its strike's index.
fn scale_row(shot: ShotId, strike: Option<LiveStrike>) -> u8 {
    strike.map_or(shot.ordinal, |strike| strike.index)
}

/// Scale bases for a shot of an execution started in `mode`. A strike's own
/// values stand; what it omits is the weapon's in that mode.
pub fn shot_scale_inputs(
    weapon: &WeaponComponent,
    mode: Option<u8>,
    strike: Option<&CompiledStrike>,
) -> ShotScaleInputs {
    let stats = weapon.effective_in(mode);
    let knockback = strike.and_then(|s| s.knockback).or(stats.knockback);
    ShotScaleInputs {
        damage: strike.and_then(|s| s.damage).unwrap_or(stats.damage),
        range: strike.and_then(|s| s.reach).unwrap_or(stats.range),
        projectile_speed: stats.projectile.map(|p| p.speed),
        projectile_radius: stats.projectile.map(|p| p.radius),
        projectile_size: stats.projectile.map(|p| match p.visual.body {
            ProjectileBodyVisual::Sprite { size, .. } => size,
            ProjectileBodyVisual::Model { .. } => 1.0,
        }),
        knockback_speed: knockback.map(|k| k.speed),
        splash_knockback_speed: stats.splash.and_then(|s| s.knockback.map(|k| k.speed)),
        resource_cost: if let Some(ammo) = stats.ammo {
            ShotResourceCost::Ammo(ammo.cost_per_shot)
        } else if let Some(heat) = stats.heat {
            ShotResourceCost::Heat(heat.heat_per_shot)
        } else if let Some(cell) = stats.cell {
            ShotResourceCost::Cell(cell.cost_per_shot)
        } else {
            ShotResourceCost::None
        },
    }
}

pub fn shot_resource_verdict(
    weapon: &WeaponComponent,
    cost: ShotResourceCost,
) -> WeaponFireAuthorization {
    if weapon.heat.is_some_and(|heat| heat.overheated) {
        return WeaponFireAuthorization::Rejected;
    }
    match cost {
        ShotResourceCost::Ammo(cost) if weapon.magazine < cost => WeaponFireAuthorization::Empty,
        ShotResourceCost::Cell(cost) if weapon.cell.is_none_or(|cell| cell.charge < cost) => {
            WeaponFireAuthorization::Empty
        }
        _ => WeaponFireAuthorization::Accepted,
    }
}
fn debit(weapon: &mut WeaponComponent, cost: ShotResourceCost) -> bool {
    match cost {
        ShotResourceCost::Ammo(cost) => weapon.magazine -= cost,
        ShotResourceCost::Heat(cost) => {
            if let Some(heat) = weapon.heat.as_mut() {
                heat.heat += cost;
                heat.idle_ms = 0.0;
                if heat.heat >= heat.tuning.overheat_at {
                    heat.heat = heat.tuning.overheat_at;
                    heat.overheated = true;
                    return true;
                }
            }
        }
        ShotResourceCost::Cell(cost) => {
            if let Some(cell) = weapon.cell.as_mut() {
                cell.charge = (cell.charge - cost).max(0.0);
                cell.idle_ms = 0.0;
            }
        }
        ShotResourceCost::None => {}
    }
    false
}

/// Advance once per fixed tick. Prediction runs identical timing and validation,
/// while resources remain authoritative; stale projections choose cosmetics only.
pub fn advance_weapon_activation(
    weapon: &mut WeaponComponent,
    command: ActivationCommand,
    dt_ms: f32,
    predicted: bool,
    allow_start: bool,
) -> WeaponActivationAdvance {
    advance_weapon_activation_with_shell_preemption(
        weapon,
        command,
        dt_ms,
        predicted,
        allow_start,
        true,
        false,
        |_| {},
    )
}

/// Base and scaled values for one due shot.
fn resolve_shot_values(
    weapon: &WeaponComponent,
    program: &CompiledActivation,
    cursor: &ActivationCursor,
    due: DueActivationShot,
) -> (
    Result<ScaledShotValues, postretro_foundation::ActivationScaleError>,
    ShotScaleInputs,
) {
    let strike = cursor
        .strike
        .and_then(|strike| program.strikes.get(usize::from(strike.index)));
    let base = shot_scale_inputs(weapon, cursor.mode, strike);
    let values = program
        .resolve_scales(scale_row(due.shot_id, cursor.strike), due.charge)
        .and_then(|scales| scales.apply(base));
    (values, base)
}

/// Shell interruption and its first due shot share one evaluation and resource gate.
#[allow(clippy::too_many_arguments)]
pub(crate) fn advance_weapon_activation_with_shell_preemption(
    weapon: &mut WeaponComponent,
    mut command: ActivationCommand,
    dt_ms: f32,
    predicted: bool,
    allow_start: bool,
    allow_due_shot: bool,
    allow_shell_preemption: bool,
    mut preempt: impl FnMut(&mut WeaponComponent),
) -> WeaponActivationAdvance {
    let mut result = WeaponActivationAdvance::default();
    let mut prepared = None;
    if weapon.last_activation_tick == Some(command.tick) {
        return result;
    }
    weapon.last_activation_tick = Some(command.tick);
    weapon.activation_clock = command.tick.wrapping_add(1);
    weapon.tick_bloom(dt_ms.max(0.0));
    weapon.cooldown_remaining_ms = (weapon.cooldown_remaining_ms - dt_ms.max(0.0)).max(0.0);
    if command.controller_starts && command.input.initiation.is_none() {
        command.input.initiation =
            controller_activation_request(weapon, command.primary, command.secondary, command.tick);
    }
    // Fresh blocked presses are consumed before any gate decision.
    if command.primary.pressed {
        weapon.shoot_press_consumed = true;
    } else if !command.primary.active {
        weapon.shoot_press_consumed = false;
    }
    if command.secondary.pressed {
        weapon.secondary_press_consumed = true;
    } else if !command.secondary.active {
        weapon.secondary_press_consumed = false;
    }
    if let Some(token) = command.input.initiation {
        let start_mode = weapon.applied_mode;
        let program = action_program(weapon, start_mode, token.lane).cloned();
        let shell = weapon.state == WieldableState::ShellLoading && allow_shell_preemption;
        let start = program.as_deref().and_then(|program| {
            combo::start_of(
                weapon,
                program,
                start_mode,
                token,
                command.input.strike,
                command.controller_starts,
            )
        });
        let can_start = command.real_command
            && allow_start
            && start.is_some_and(|start| start.continues || weapon.cooldown_remaining_ms <= 0.0)
            // The hold counts client ticks; a start carries its own, which
            // locally is this command's tick and on the host the owner's.
            && !weapon.mode_switch_holds(token.start_tick)
            && (weapon.state.allows_fire() || shell);
        if let Some((program, start)) = program.zip(start).filter(|_| can_start) {
            let mut cursor = start_activation(token, command.pawn, command.tick, &program.timing);
            cursor.mode = start_mode;
            cursor.strike = start.strike;
            let mut accepted = true;
            if shell {
                // Charged actions cannot interrupt the existing per-shell loop.
                accepted = program.timing.charge.is_none();
                if accepted {
                    let advanced = advance_activation(
                        &mut cursor,
                        &program.timing,
                        command.tick,
                        command.real_command,
                        command.input,
                    );
                    if let Some(due) = advanced.shot {
                        let (values, base) = resolve_shot_values(weapon, &program, &cursor, due);
                        accepted = values.as_ref().is_ok_and(|values| {
                            predicted
                                || shot_resource_verdict(weapon, values.resource_cost)
                                    == WeaponFireAuthorization::Accepted
                        });
                        if accepted {
                            prepared = Some((advanced, values, base));
                        } else if let Err(error) = values {
                            warn_invalid_scale(weapon, error.field);
                        }
                    } else {
                        accepted = false;
                    }
                }
            }
            if accepted {
                if shell {
                    preempt(weapon);
                }
                weapon.state = if cursor.phase == ActivationPhase::Charging {
                    WieldableState::Charging(cursor)
                } else {
                    WieldableState::Executing(cursor)
                };
                result.program = Some(program.clone());
                result.initiated = Some(token);
                result.declared = start.declared();
                if cursor.phase != ActivationPhase::Charging {
                    result.execution_charge = Some(1.0);
                }
            } else {
                result.rejected = Some(token);
            }
        } else {
            result.rejected = Some(token);
            // A controller's early press is only consumed. A remote start this
            // machine refuses is one its client began, so the combo it belonged
            // to ends here as it will there.
            if !command.controller_starts {
                weapon.end_refused_combo(token);
            }
        }
    }
    let Some(mut cursor) = weapon.state.activation_cursor() else {
        return result;
    };
    let Some(program) = action_program(weapon, cursor.mode, cursor.token.lane).cloned() else {
        weapon.cancel_activation();
        result.terminal = Some((cursor.token, ActivationTermination::Cancelled));
        return result;
    };
    result.program = Some(program.clone());
    let (advanced, prepared_values) = match prepared {
        Some((advanced, values, base)) => (advanced, Some((values, base))),
        None => (
            advance_activation(
                &mut cursor,
                &program.timing,
                command.tick,
                command.real_command,
                command.input,
            ),
            None,
        ),
    };
    result.execution_charge = advanced.execution_charge.or(result.execution_charge);
    if let Some(due) = advanced.shot {
        result.attempted = Some(due.shot_id);
        if !allow_due_shot {
            weapon.cancel_activation();
            result.authorization = Some(WeaponFireAuthorization::Rejected);
            result.terminal = Some((cursor.token, ActivationTermination::Cancelled));
            return result;
        }
        let (values, base) =
            prepared_values.unwrap_or_else(|| resolve_shot_values(weapon, &program, &cursor, due));
        match values {
            Ok(values) => {
                let verdict = if predicted {
                    WeaponFireAuthorization::Accepted
                } else {
                    shot_resource_verdict(weapon, values.resource_cost)
                };
                result.authorization = Some(verdict);
                let recovery_ms = cursor.strike.map_or(program.recovery_ms, |strike| {
                    composed_recovery_ms(program.recovery_ms, strike.speed_thousandths)
                });
                if verdict != WeaponFireAuthorization::Rejected {
                    weapon.cooldown_remaining_ms = recovery_ms;
                }
                if verdict == WeaponFireAuthorization::Accepted {
                    let shell_counter = weapon.shells_fired;
                    let bloom_degrees = weapon.bloom_accumulator_degrees;
                    weapon.shells_fired = weapon.shells_fired.wrapping_add(1);
                    // Bloom grows from hitscan shots of the started mode only.
                    if weapon.effective_in(cursor.mode).resolution
                        == postretro_foundation::ResolutionMode::Hitscan
                    {
                        weapon.apply_bloom_shot();
                    }
                    result.overheat = !predicted && debit(weapon, values.resource_cost);
                    result.shot = Some(ResolvedActivationShot {
                        shot_id: due.shot_id,
                        charge: due.charge,
                        shell_counter,
                        bloom_degrees,
                        values,
                        base,
                        program: program.clone(),
                        action: action_descriptor(weapon, cursor.mode, cursor.token.lane)
                            .unwrap()
                            .clone(),
                        recovery_ms,
                        mode: cursor.mode,
                        strike: cursor.strike,
                    });
                }
                // An overheat stops the shots still to come; a strike has none,
                // and its swing is already out.
                if verdict != WeaponFireAuthorization::Accepted
                    || (result.overheat && cursor.strike.is_none())
                {
                    cursor.phase = ActivationPhase::Terminal;
                    result.terminal = Some((cursor.token, ActivationTermination::Cancelled));
                }
            }
            Err(error) => {
                warn_invalid_scale(weapon, error.field);
                cursor.phase = ActivationPhase::Terminal;
                result.authorization = Some(WeaponFireAuthorization::Rejected);
                result.terminal = Some((cursor.token, ActivationTermination::Cancelled));
            }
        }
    }
    if result.terminal.is_none() {
        result.terminal = advanced.terminal.map(|reason| (cursor.token, reason));
    }
    // The window may close on the swing's last tick, which completes it.
    if matches!(
        result.terminal,
        None | Some((_, ActivationTermination::Completed))
    ) {
        result.open_strike = open_strike(weapon, &program, &cursor, command.tick, &result.shot);
    }
    weapon.state = WieldableState::after_advance(
        cursor,
        matches!(result.terminal, Some((_, ActivationTermination::Completed))),
    );
    result
}

/// The strike `cursor` runs, as its shot resolved, while its window holds `tick`.
fn open_strike(
    weapon: &WeaponComponent,
    program: &Arc<CompiledActivation>,
    cursor: &ActivationCursor,
    tick: u32,
    shot: &Option<ResolvedActivationShot>,
) -> Option<ResolvedActivationShot> {
    let strike = cursor.strike?;
    let ordinal = cursor.ordinal.checked_sub(1)?;
    // `due_tick` is the swing's last, `live_last` ticks after its shot.
    let since_shot = tick
        .wrapping_sub(cursor.due_tick)
        .wrapping_add(strike.ticks.live_last);
    if !(strike.ticks.window_first..=strike.ticks.window_last).contains(&since_shot) {
        return None;
    }
    if shot.is_some() {
        return shot.clone();
    }
    let due = DueActivationShot {
        shot_id: ShotId::from_parts(
            cursor.pawn,
            cursor.token.start_tick,
            cursor.token.lane,
            ordinal,
        ),
        charge: cursor.charge,
    };
    let (values, base) = resolve_shot_values(weapon, program, cursor, due);
    let recovery_ms = composed_recovery_ms(program.recovery_ms, strike.speed_thousandths);
    Some(ResolvedActivationShot {
        shot_id: due.shot_id,
        charge: due.charge,
        shell_counter: weapon.shells_fired,
        bloom_degrees: weapon.bloom_accumulator_degrees,
        // It scaled when it started, by the same inputs.
        values: values.ok()?,
        base,
        program: program.clone(),
        action: action_descriptor(weapon, cursor.mode, cursor.token.lane)?.clone(),
        recovery_ms,
        mode: cursor.mode,
        strike: Some(strike),
    })
}

fn warn_invalid_scale(weapon: &WeaponComponent, field: &'static str) {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    static WARNED: OnceLock<Mutex<HashMap<Arc<str>, u16>>> = OnceLock::new();
    let bit = match field {
        "damage" => 1,
        "range" => 2,
        "projectileSpeed" => 4,
        "projectileRadius" => 8,
        "projectileSize" => 16,
        "knockbackSpeed" => 32,
        "splashKnockbackSpeed" => 64,
        "resourceCost" => 128,
        _ => 256,
    };
    let mut warned = WARNED
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    if warned
        .get(weapon.descriptor_identity.as_ref())
        .is_some_and(|bits| bits & bit != 0)
    {
        return;
    }
    *warned
        .entry(weapon.descriptor_identity.clone())
        .or_default() |= bit;
    log::warn!(
        "[Weapon] invalid activation value for {}.{field}; cancelling execution",
        weapon.descriptor_identity
    );
}

/// Authoritative passive update shared by carried and private AI weapon instances.
pub fn advance_authoritative_weapon_resource(weapon: &mut WeaponComponent, dt_ms: f32) {
    crate::sim::weapon_stage::resource::advance_weapon_resource(weapon, dt_ms.max(0.0));
}

/// Mutable state checkpoint for an effect that can fail to materialize. Installed
/// tuning is shared and unchanged; passive updates precede this transaction.
#[derive(Debug, Clone, Copy)]
pub struct WeaponActivationCheckpoint {
    state: WieldableState,
    activation_clock: u32,
    last_activation_tick: Option<u32>,
    shoot_press_consumed: bool,
    secondary_press_consumed: bool,
    reload_press_consumed: bool,
    cooldown_remaining_ms: f32,
    magazine: u32,
    heat: Option<postretro_entities::components::weapon_resource::WeaponHeat>,
    cell: Option<postretro_entities::components::weapon_resource::WeaponCell>,
    shells_fired: u32,
    bloom_accumulator_degrees: f32,
    bloom_idle_ms: f32,
}
impl WeaponActivationCheckpoint {
    pub fn capture(weapon: &WeaponComponent) -> Self {
        Self {
            state: weapon.state,
            activation_clock: weapon.activation_clock,
            last_activation_tick: weapon.last_activation_tick,
            shoot_press_consumed: weapon.shoot_press_consumed,
            secondary_press_consumed: weapon.secondary_press_consumed,
            reload_press_consumed: weapon.reload_press_consumed,
            cooldown_remaining_ms: weapon.cooldown_remaining_ms,
            magazine: weapon.magazine,
            heat: weapon.heat,
            cell: weapon.cell,
            shells_fired: weapon.shells_fired,
            bloom_accumulator_degrees: weapon.bloom_accumulator_degrees,
            bloom_idle_ms: weapon.bloom_idle_ms,
        }
    }
    pub fn restore(self, weapon: &mut WeaponComponent) {
        weapon.state = self.state;
        weapon.activation_clock = self.activation_clock;
        weapon.last_activation_tick = self.last_activation_tick;
        weapon.shoot_press_consumed = self.shoot_press_consumed;
        weapon.secondary_press_consumed = self.secondary_press_consumed;
        weapon.reload_press_consumed = self.reload_press_consumed;
        weapon.cooldown_remaining_ms = self.cooldown_remaining_ms;
        weapon.magazine = self.magazine;
        weapon.heat = self.heat;
        weapon.cell = self.cell;
        weapon.shells_fired = self.shells_fired;
        weapon.bloom_accumulator_degrees = self.bloom_accumulator_degrees;
        weapon.bloom_idle_ms = self.bloom_idle_ms;
    }
}

/// Level teardown and platform suspension stop pending work on retained instances.
/// Paid resource and recovery state remain owed; ordinary reloads are unaffected.
pub fn cancel_weapon_activations(registry: &mut postretro_entities::EntityRegistry) {
    registry.for_each_with_kind_mut(postretro_entities::ComponentKind::Weapon, |_, value| {
        if let postretro_entities::ComponentValue::Weapon(weapon) = value {
            weapon.cancel_activation();
        }
    });
}
