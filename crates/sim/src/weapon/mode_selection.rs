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
    /// The highest index pressed this tick, counted from 0.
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

/// One owner selection press: the client tick it was pressed on and the
/// game-wide interned number of the mode it left the owner's weapon in. The
/// owner sends its result, not its step, so the host converges on the owner's
/// choice even where its own mode differs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AttackModePress {
    pub tick: u32,
    pub mode: u32,
}

/// Apply an owner's selection press on the host, to the instance the owner
/// wielded at the press's client tick, whatever the holder's life state by
/// now. A mode that instance no longer lists, or already applies, changes
/// nothing. A change holds new starts for `mode_switch_ms` counted from the
/// press's client tick, the clock the owner's starts carry. Returns the
/// applied index on a change.
pub fn apply_remote_attack_mode_press(
    weapon: &mut WeaponComponent,
    press: AttackModePress,
    tick_dt: f32,
) -> Option<u8> {
    let index = listed_attack_mode(weapon, press.mode)?;
    if !weapon.apply_attack_mode(index) {
        return None;
    }
    hold_starts_after_selection(weapon, press.tick, tick_dt);
    Some(index)
}

/// Hold new starts for `mode_switch_ms` counted from the selecting press's
/// client tick.
fn hold_starts_after_selection(weapon: &mut WeaponComponent, press_tick: u32, tick_dt: f32) {
    if weapon.mode_switch_ms > 0 {
        let ticks = crate::sim::wieldable_equip_ticks(weapon.mode_switch_ms, tick_dt);
        weapon.mode_switch_hold_until = Some(press_tick.wrapping_add(ticks));
    }
}

/// Index of the mode `weapon` lists under the interned `number`; `None` for no
/// mode or one it does not list.
pub fn listed_attack_mode(weapon: &WeaponComponent, number: u32) -> Option<u8> {
    if number == postretro_foundation::NO_ATTACK_MODE {
        return None;
    }
    weapon
        .attack_modes
        .iter()
        .position(|mode| mode.number == number)
        .and_then(|index| u8::try_from(index).ok())
}

/// The press a connected owner's applied selection sends: the client tick and
/// the applied mode's interned number on `weapon`. Marks `weapon` as awaiting
/// the host's answer (`WeaponComponent::selection_unanswered`).
pub fn attack_mode_press(weapon: &mut WeaponComponent, tick: u32) -> Option<AttackModePress> {
    let (_, mode) = weapon.attack_mode(weapon.applied_mode)?;
    let press = AttackModePress {
        tick,
        mode: mode.number,
    };
    weapon.selection_unanswered = true;
    Some(press)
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
/// Alt-fire on the starting mode's route never starts the secondary lane. A
/// change applies the new mode, consumes the command's fresh primary and
/// secondary starts, leaves each consumed input inert until released, and holds
/// new starts for `mode_switch_ms` from the press's tick. A selection that ends
/// where the tick began changes nothing, so alt-fire acts as it does in that
/// mode even when a mode the commands reached routed it. Returns the applied
/// mode on a change.
pub fn apply_attack_mode_selection(
    weapon: &mut WeaponComponent,
    activation: &mut ActivationCommand,
    input: AttackModeSelectorInput,
    may_select: bool,
    tick_dt: f32,
) -> Option<u8> {
    keep_held_selectors_inert(weapon, activation);
    // The resolver reads alt-fire's route in the mode the commands reached. A
    // route there either changes the mode, which consumes alt-fire below, or
    // ends where the tick began, which leaves that mode's alt-fire; only a
    // route in the starting mode, which has no secondary, strips the start.
    let alt_fire_pressed = activation.secondary.pressed;
    let route_press = alt_fire_pressed && alt_fire_route(weapon, weapon.applied_mode).is_some();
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
    let target = resolve_attack_mode_selection(weapon, input, alt_fire_pressed)?;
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
    hold_starts_after_selection(weapon, activation.tick, tick_dt);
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

#[cfg(test)]
#[path = "mode_selection_remote_tests.rs"]
mod remote_tests;
