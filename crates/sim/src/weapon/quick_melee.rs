// The rules between a pawn's two weapons: when quick melee may start over the
// weapon in hand, what its start ends there, and what that weapon may do while
// the swing is live. The host, single player and a client's prediction all run
// them, the quick weapon first and then the one in hand.
// See: context/lib/entity_model.md §Components (Weapon activations)

use postretro_entities::components::inventory::{FIRING_SLOT_CAPACITY, Inventory};
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::components::wieldable_state::WieldableState;
use postretro_entities::{ComponentKind, ComponentValue, EntityId, EntityRegistry};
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
    /// The weapon in hand is put away on this tick: a switch is accepted, or its
    /// lower ends. Ends a live quick swing and refuses a start.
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
            StartPermission::open_if(!blocks || reload_completes(hand, tick.hand_timer_ends))
        }
        WieldableState::Raising if tick.hand_timer_ends => StartPermission::Open,
        WieldableState::Raising => StartPermission::Wait,
        WieldableState::Lowering => StartPermission::Refused,
    }
}

/// A magazine reload due this tick completes, as it does under a switch.
fn reload_completes(hand: &WeaponComponent, hand_timer_ends: bool) -> bool {
    hand.state == WieldableState::Reloading && hand_timer_ends
}

/// Advance the quick weapon by the quick part of its pawn's command. Runs every
/// tick: the quick weapon is never holstered, so its recovery always counts down.
/// `command` keeps the release a vault held back or let go, which a client sends.
///
/// A start ends what the weapon in hand was doing: the caller asks [`cut_hand`] on
/// that weapon and fills in [`HandTick::cut`].
pub fn advance_quick_melee(
    quick: &mut WeaponComponent,
    permission: StartPermission,
    command: &mut ActivationCommand,
    tick: QuickMeleeTick,
    dt_ms: f32,
    predicted: bool,
) -> QuickMeleeAdvance {
    if !tick.alive || tick.hand_lowers || (tick.vaulting && !vault_spares_activation(quick)) {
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
    QuickMeleeAdvance {
        hand: HandTick {
            held: was_live || activation.initiated.is_some(),
            cut: None,
        },
        activation,
    }
}

/// End what a quick start interrupts on `hand`, the weapon in hand.
/// `hand_timer_ends`: [`QuickMeleeTick::hand_timer_ends`].
pub fn cut_hand(hand: &mut WeaponComponent, hand_timer_ends: bool) -> Option<HandCut> {
    if let WieldableState::Charging(_) = hand.state {
        return hand.cancel_activation().map(HandCut::Charge);
    }
    if reload_completes(hand, hand_timer_ends) {
        return None;
    }
    crate::sim::weapon_stage::interrupt_reload(hand)
        .map(|transferred| HandCut::Reload { transferred })
}

/// Cut whatever `pawn`'s quick-melee weapon runs, as the weapon in its hand is
/// dropped outside a weapon tick.
pub fn cut_quick_melee(registry: &mut EntityRegistry, pawn: EntityId) {
    let inventory = registry.get_component::<Inventory>(pawn).ok();
    if let Some(quick) = inventory.and_then(|inventory| inventory.quick_melee) {
        cancel(registry, quick);
    }
}

/// Cut whatever a remote `pawn` runs, as its client did by switching weapons. The
/// weapon that client held may be in another slot than its host's hand.
pub fn cut_all_weapons(registry: &mut EntityRegistry, pawn: EntityId) {
    for slot in 0..FIRING_SLOT_CAPACITY {
        let inventory = registry.get_component::<Inventory>(pawn).ok();
        if let Some(weapon) = inventory.and_then(|inventory| inventory.weapon_at(slot)) {
            cancel(registry, weapon);
        }
    }
}

fn cancel(registry: &mut EntityRegistry, weapon: EntityId) {
    if let Ok(ComponentValue::Weapon(component)) =
        registry.get_component_value_mut(weapon, ComponentKind::Weapon)
    {
        component.cancel_activation();
    }
}
