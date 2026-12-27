// The rules between a pawn's two weapons: when quick melee may start over the
// weapon in hand, what its start ends there, and what that weapon may do while
// the swing is live. The host, single player and a client's prediction all run
// them, the quick weapon first and then the one in hand.
// See: context/lib/entity_model.md §Components (Weapon activations)

use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::components::wieldable_state::WieldableState;
use postretro_foundation::ActivationToken;

use super::execution::{
    ActivationCommand, WeaponActivationAdvance, action_descriptor,
    advance_weapon_activation_with_shell_preemption,
};
use super::pawn_gate::{hold_release_over_gate, vault_spares_activation};
use super::starts::StartPermission;

/// The pawn's side of one tick, read before either of its weapons advances.
#[derive(Debug, Clone, Copy)]
pub struct QuickMeleeTick {
    /// The pawn's life state lets it fire.
    pub alive: bool,
    /// A vault that blocks fire runs.
    pub vaulting: bool,
    /// The shot's origin and aim are usable.
    pub aimed: bool,
    /// The mod's `blockDuringReload`, for a weapon that authors none.
    pub block_during_reload: bool,
    /// Whether the timer the weapon in hand runs, a raise or a magazine reload,
    /// ends on this tick. A client has already advanced it, so passes `false`.
    pub hand_timer_ends: bool,
    /// A switch begins to lower the weapon in hand on this tick.
    pub hand_lowers: bool,
}

/// What quick melee leaves of the hand's tick.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HandTick {
    /// A quick swing is live, its last tick and its first included: the weapon
    /// in hand starts nothing.
    pub held: bool,
    pub cut: Option<HandCut>,
}

/// What a quick start ended on the weapon in hand.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HandCut {
    /// A charge, with no shot and no debit.
    Charge(ActivationToken),
    /// A reload that had loaded this many shells.
    Reload { transferred: u32 },
}

impl HandTick {
    /// What the weapon in hand may start: a melee press waits for the swing.
    pub fn permission(self) -> StartPermission {
        if self.held {
            StartPermission::Wait
        } else {
            StartPermission::Open
        }
    }
}

#[derive(Debug, Default)]
pub struct QuickMeleeAdvance {
    pub activation: WeaponActivationAdvance,
    pub hand: HandTick,
}

/// Whether the weapon in hand lets quick melee start. `None`: an empty hand.
pub fn hand_permission(hand: Option<&WeaponComponent>, tick: QuickMeleeTick) -> StartPermission {
    if tick.hand_lowers {
        return StartPermission::Refused;
    }
    let Some(hand) = hand else {
        return StartPermission::Open;
    };
    match hand.state {
        WieldableState::Idle | WieldableState::Chained(_) => StartPermission::Open,
        WieldableState::Executing(_) => StartPermission::Wait,
        WieldableState::Charging(cursor) => {
            let refuses = action_descriptor(hand, cursor.mode, cursor.token.lane)
                .and_then(|action| action.charge.as_ref())
                .is_some_and(|charge| !charge.interrupted_by_quick_melee());
            StartPermission::open_if(!refuses)
        }
        WieldableState::Reloading | WieldableState::ShellLoading => {
            let blocks = hand.block_during_reload.unwrap_or(tick.block_during_reload);
            StartPermission::open_if(!blocks || reload_completes(hand, tick))
        }
        WieldableState::Raising if tick.hand_timer_ends => StartPermission::Open,
        WieldableState::Raising => StartPermission::Wait,
        WieldableState::Lowering => StartPermission::Refused,
    }
}

/// A magazine reload due this tick completes, as it does under a switch.
fn reload_completes(hand: &WeaponComponent, tick: QuickMeleeTick) -> bool {
    hand.state == WieldableState::Reloading && tick.hand_timer_ends
}

/// Advance the quick weapon by the quick part of its pawn's command, and end
/// what a start interrupts on the weapon in hand. Runs every tick: the quick
/// weapon is never holstered, so its recovery always counts down. `command`
/// keeps the release a vault held back or let go, which a client sends.
pub fn advance_quick_melee(
    quick: &mut WeaponComponent,
    hand: Option<&mut WeaponComponent>,
    permission: StartPermission,
    command: &mut ActivationCommand,
    tick: QuickMeleeTick,
    dt_ms: f32,
    predicted: bool,
) -> QuickMeleeAdvance {
    if !tick.alive || (tick.vaulting && !vault_spares_activation(quick)) {
        quick.cancel_activation();
    }
    hold_release_over_gate(quick, command, tick.vaulting);
    let was_live = quick.state.activation_cursor().is_some();
    let can_fire = tick.alive && !tick.vaulting && tick.aimed;
    let activation = advance_weapon_activation_with_shell_preemption(
        quick,
        *command,
        dt_ms,
        predicted,
        if can_fire {
            permission
        } else {
            StartPermission::Refused
        },
        can_fire,
        false,
        |_| {},
    );
    let started = activation.initiated.is_some();
    let cut = hand
        .filter(|_| started)
        .and_then(|hand| cut_hand(hand, tick));
    QuickMeleeAdvance {
        activation,
        hand: HandTick {
            held: was_live || started,
            cut,
        },
    }
}

fn cut_hand(hand: &mut WeaponComponent, tick: QuickMeleeTick) -> Option<HandCut> {
    if let WieldableState::Charging(_) = hand.state {
        return hand.cancel_activation().map(HandCut::Charge);
    }
    if reload_completes(hand, tick) {
        return None;
    }
    crate::sim::weapon_stage::interrupt_reload(hand)
        .map(|transferred| HandCut::Reload { transferred })
}
