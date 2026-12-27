// Which action a tick's input starts: the press or held trigger it carries, or
// a press on a melee action kept from an earlier tick. Host and client run this
// over the same client ticks.
// See: context/lib/entity_model.md §Components (Weapon activations)

use std::sync::Arc;

use postretro_entities::components::weapon::{KeptPress, WeaponComponent};
use postretro_entities::components::wieldable_state::WieldableState;
use postretro_foundation::{
    ACTIVATION_TICKS_PER_SECOND, ActivationAction, ActivationLane, ActivationRelease,
    ActivationToken, ActivationTrigger, CompiledActivation, LiveStrike, StrikeTiming,
};

use super::FireButtonState;
use super::execution::{ActivationCommand, action_program};
use super::melee::combo::{self, Start};

/// How long before its pawn is free a press on a melee action still starts.
const PRESS_BUFFER_MS: u32 = 150;
const PRESS_BUFFER_TICKS: u32 = (PRESS_BUFFER_MS * ACTIVATION_TICKS_PER_SECOND + 500) / 1000;

/// What everything outside a weapon says to a start on it this tick, from the
/// strictest answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum StartPermission {
    /// Not this tick, and the press is spent.
    Refused,
    /// Not this tick, but a press on a melee action may wait its turn.
    Wait,
    Open,
}

impl StartPermission {
    pub(crate) fn open_if(open: bool) -> Self {
        if open { Self::Open } else { Self::Refused }
    }
}

/// What the caller lets start this tick.
#[derive(Debug, Clone, Copy)]
pub(super) struct StartGate {
    pub permission: StartPermission,
    /// A start may cut a per-shell reload.
    pub shell_preemption: bool,
    /// Times a started strike in place of its own.
    pub timing: Option<StrikeTiming>,
    /// The ordinal of a started action's first shot.
    pub ordinal: u8,
}

pub(super) struct StartedAction {
    pub token: ActivationToken,
    pub program: Arc<CompiledActivation>,
    pub strike: Option<LiveStrike>,
    /// The release of a kept press whose trigger is up by now.
    pub release: Option<ActivationRelease>,
}

#[derive(Default)]
pub(super) struct StartDecision {
    pub start: Option<StartedAction>,
    pub rejected: Option<ActivationToken>,
}

/// Decide this tick's start, consuming its presses: one that cannot start is
/// kept when a melee action may still answer it, else spent.
pub(super) fn decide(
    weapon: &mut WeaponComponent,
    command: &ActivationCommand,
    gate: StartGate,
) -> StartDecision {
    let controller = command.controller_starts;
    let pressed = controller.then(|| melee_press(weapon, command)).flatten();
    let requested = command.input.initiation.or_else(|| {
        controller
            .then(|| controller_activation_request(weapon, command))
            .flatten()
    });
    // A trigger merely held restarts only where no press waits its turn.
    let (asked, held) = if command.input.initiation.is_some()
        || requested.is_some_and(|token| command.button(token.lane).pressed)
    {
        (requested, None)
    } else {
        (None, requested)
    };
    consume_presses(weapon, command);
    if gate.permission == StartPermission::Refused {
        weapon.kept_press = None;
    }

    let mut decision = StartDecision::default();
    if let Some(token) = asked {
        decision.start = open(weapon, command, gate, token);
        if decision.start.is_none() {
            decision.rejected = Some(token);
            // A controller's early press is only kept or consumed. A remote
            // start this machine refuses is one its client began, so the combo
            // it belonged to ends here as it will there.
            if !controller {
                weapon.end_refused_combo(token);
            }
        }
    }
    if decision.start.is_none() {
        if let Some(lane) = pressed {
            weapon.kept_press = waits_its_turn(weapon, gate, lane).then_some(KeptPress {
                lane,
                tick: command.tick,
            });
        } else {
            decision.start = open_kept(weapon, command, gate);
        }
    }
    if decision.start.is_none()
        && let Some(token) = held
    {
        decision.start = open(weapon, command, gate, token);
        if decision.start.is_none() {
            decision.rejected = Some(token);
        }
    }
    if decision.start.is_some() {
        weapon.kept_press = None;
    }
    decision
}

/// The start `token` asks for, if nothing refuses it now.
fn open(
    weapon: &WeaponComponent,
    command: &ActivationCommand,
    gate: StartGate,
    token: ActivationToken,
) -> Option<StartedAction> {
    let state_allows = weapon.state.allows_fire()
        || (weapon.state == WieldableState::ShellLoading && gate.shell_preemption);
    // The hold counts client ticks; a start carries its own, which locally is
    // this command's tick and on the host the owner's.
    if gate.permission != StartPermission::Open
        || !state_allows
        || weapon.mode_switch_holds(token.start_tick)
    {
        return None;
    }
    let mode = weapon.applied_mode;
    let program = action_program(weapon, mode, token.lane)?;
    let Start { strike, continues } = combo::start_of(
        weapon,
        program,
        mode,
        token,
        command.input.strike,
        command.controller_starts,
        gate.timing,
    )?;
    (continues || weapon.cooldown_remaining_ms <= 0.0).then(|| StartedAction {
        token,
        program: Arc::clone(program),
        strike,
        release: None,
    })
}

/// The start of the press kept from an earlier tick, stamped with this one.
/// It runs what its button does now, and a press kept too long is spent.
fn open_kept(
    weapon: &mut WeaponComponent,
    command: &ActivationCommand,
    gate: StartGate,
) -> Option<StartedAction> {
    let kept = weapon.kept_press?;
    if command.tick.wrapping_sub(kept.tick) > PRESS_BUFFER_TICKS {
        weapon.kept_press = None;
        return None;
    }
    let token = ActivationToken {
        start_tick: command.tick,
        lane: kept.lane,
    };
    let mut start = open(weapon, command, gate, token)?;
    if start.program.timing.charge.is_some() && !command.button(kept.lane).active {
        start.release = Some(ActivationRelease {
            token,
            release_tick: command.tick,
        });
    }
    Some(start)
}

/// Whether a refused press on `lane` waits for a swing, recovery, a raise or
/// the hold after a mode change. A charge, a reload and a lower spend it.
fn waits_its_turn(weapon: &WeaponComponent, gate: StartGate, lane: ActivationLane) -> bool {
    gate.permission != StartPermission::Refused
        && match weapon.state {
            WieldableState::Idle
            | WieldableState::Chained(_)
            | WieldableState::Executing(_)
            | WieldableState::Raising => true,
            WieldableState::ShellLoading => {
                gate.shell_preemption
                    && action_program(weapon, weapon.applied_mode, lane)
                        .is_some_and(|program| program.timing.charge.is_none())
            }
            WieldableState::Charging(_) | WieldableState::Reloading | WieldableState::Lowering => {
                false
            }
        }
}

/// Which lane's press a tick takes, first to last: quick melee, then alt-fire.
pub const PRESS_ORDER: [ActivationLane; ActivationLane::COUNT] = [
    ActivationLane::Quick,
    ActivationLane::Secondary,
    ActivationLane::Primary,
];

/// Whether `lane`'s press was taken by an earlier tick. The quick weapon's only
/// button starts its main action, so it shares that action's flag.
fn press_consumed(weapon: &WeaponComponent, lane: ActivationLane) -> bool {
    match lane.action() {
        ActivationAction::Primary => weapon.shoot_press_consumed,
        ActivationAction::Secondary => weapon.secondary_press_consumed,
    }
}

/// The melee action freshly pressed this tick.
fn melee_press(weapon: &WeaponComponent, command: &ActivationCommand) -> Option<ActivationLane> {
    PRESS_ORDER.into_iter().find(|&lane| {
        let fresh = command
            .input
            .initiation
            .map_or(!press_consumed(weapon, lane), |token| token.lane == lane);
        command.button(lane).pressed
            && fresh
            && action_program(weapon, weapon.applied_mode, lane)
                .is_some_and(|program| !program.strikes.is_empty())
    })
}

/// Fresh presses are consumed whatever is decided about them.
fn consume_presses(weapon: &mut WeaponComponent, command: &ActivationCommand) {
    let main = FireButtonState {
        pressed: command.primary.pressed || command.quick.pressed,
        active: command.primary.active || command.quick.active,
    };
    for (consumed, button) in [
        (&mut weapon.shoot_press_consumed, main),
        (&mut weapon.secondary_press_consumed, command.secondary),
    ] {
        *consumed = button.pressed || (*consumed && button.active);
    }
}

/// The controller chooses a request; remote authority never manufactures held restarts.
fn controller_activation_request(
    weapon: &WeaponComponent,
    command: &ActivationCommand,
) -> Option<ActivationToken> {
    let tick = command.tick;
    let eligible = |lane: &ActivationLane| {
        let lane = *lane;
        let button = command.button(lane);
        action_program(weapon, weapon.applied_mode, lane).is_some_and(|program| {
            match program.trigger {
                ActivationTrigger::Press => button.pressed && !press_consumed(weapon, lane),
                ActivationTrigger::Hold => {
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
    let lane = PRESS_ORDER.into_iter().find(eligible)?;
    Some(ActivationToken {
        start_tick: tick,
        lane,
    })
}
