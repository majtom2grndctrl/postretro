// Attack-mode selection: a tick's selector inputs resolved in one fixed order,
// applied on the press before that tick's start decision.
// See: context/lib/entity_model.md §Components (Attack modes)

use super::FireButtonState;
use super::execution::ActivationCommand;
use postretro_entities::components::weapon::WeaponComponent;
use postretro_foundation::{ActivationLane, AttackModeRoute};

/// The selector commands one fixed tick carries. Alt-fire's route is read from
/// the tick's fresh secondary press instead.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AttackModeSelectorInput {
    /// The index command pressed last this tick, counted from 0.
    pub index: Option<u8>,
    /// Next presses this tick.
    pub next: u8,
    /// Previous presses this tick.
    pub previous: u8,
}

impl AttackModeSelectorInput {
    pub fn is_empty(self) -> bool {
        self.index.is_none() && self.next == 0 && self.previous == 0
    }
}

/// The selection route alt-fire takes on `weapon` in `mode`, in place of a
/// secondary activation.
pub fn alt_fire_route(weapon: &WeaponComponent, mode: Option<u8>) -> Option<&AttackModeRoute> {
    weapon.effective_in(mode).secondary_route
}

/// The mode `input` and a fresh alt-fire press leave `weapon` in, applied in one
/// fixed order: the index command, next presses, previous presses, then
/// alt-fire's route in the mode the earlier inputs reached. An index the weapon
/// does not list is skipped. `None` when the tick ends in the mode it began in,
/// which leaves every input inert.
pub fn resolve_attack_mode_selection(
    weapon: &WeaponComponent,
    input: AttackModeSelectorInput,
    alt_fire_pressed: bool,
) -> Option<u8> {
    let start = weapon.applied_mode?;
    let count = weapon.attack_mode_count();
    let mut current = usize::from(start);
    if let Some(index) = input.index.map(usize::from).filter(|index| *index < count) {
        current = index;
    }
    current = (current + usize::from(input.next)) % count;
    current = (current + count - usize::from(input.previous) % count) % count;
    let mut current = u8::try_from(current).ok()?;
    if alt_fire_pressed
        && let Some(target) = alt_fire_route(weapon, Some(current))
            .and_then(|route| route.target(weapon.attack_mode_names(), Some(current)))
    {
        current = target;
    }
    (current != start).then_some(current)
}

/// Apply one tick's selector inputs to the weapon that tick's fire input
/// reaches, before its start decision. `may_select` is whether the holder's
/// life state permits `Fire`; a refused selection is consumed unapplied.
///
/// Alt-fire on a route never starts the secondary lane. A change applies the
/// new mode, consumes the command's fresh primary and secondary starts, leaves
/// each consumed input inert until released, and holds new starts for
/// `mode_switch_ms` from the press's tick. A selection that ends where the tick
/// began changes nothing. Returns the applied mode on a change.
pub fn apply_attack_mode_selection(
    weapon: &mut WeaponComponent,
    activation: &mut ActivationCommand,
    input: AttackModeSelectorInput,
    may_select: bool,
    tick_dt: f32,
) -> Option<u8> {
    keep_held_selectors_inert(weapon, activation);
    let route_press =
        activation.secondary.pressed && alt_fire_route(weapon, weapon.applied_mode).is_some();
    if route_press
        && let Some(token) = activation.input.initiation.as_mut()
        && token.lane == ActivationLane::Secondary
    {
        if activation.primary.pressed {
            token.lane = ActivationLane::Primary;
        } else {
            activation.input.initiation = None;
        }
    }
    if !may_select {
        return None;
    }
    let target = resolve_attack_mode_selection(weapon, input, route_press)?;
    weapon.apply_attack_mode(target);
    activation.input.initiation = None;
    if activation.primary.pressed {
        weapon.primary_held_past_selection = true;
        activation.primary = RELEASED;
    }
    if activation.secondary.pressed {
        weapon.secondary_held_past_selection = true;
        activation.secondary = RELEASED;
    }
    if weapon.mode_switch_ms > 0 {
        let ticks = crate::sim::wieldable_equip_ticks(weapon.mode_switch_ms, tick_dt);
        weapon.mode_switch_hold_until = Some(activation.tick.wrapping_add(ticks));
    }
    Some(target)
}

const RELEASED: FireButtonState = FireButtonState {
    pressed: false,
    active: false,
};

/// A held input a selection consumed reads as released until it is released
/// or pressed again.
fn keep_held_selectors_inert(weapon: &mut WeaponComponent, activation: &mut ActivationCommand) {
    for (held, button) in [
        (
            &mut weapon.primary_held_past_selection,
            &mut activation.primary,
        ),
        (
            &mut weapon.secondary_held_past_selection,
            &mut activation.secondary,
        ),
    ] {
        if !*held {
            continue;
        }
        if button.pressed || !button.active {
            *held = false;
        } else {
            *button = RELEASED;
        }
    }
}
