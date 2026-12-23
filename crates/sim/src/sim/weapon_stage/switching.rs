// Identity-based switch admission and the durations a switch latches at its press.
// See: context/lib/entity_model.md §2 (Weapon state, Equipment sets)

use postretro_entities::components::weapon::WeaponComponent;

/// The hand and target captured by an accepted request. Each new request owns
/// its own origin, including a retarget while the outgoing weapon is lowering.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WieldableSwitchRequest<T> {
    pub origin: T,
    pub target: T,
}

/// The whole milliseconds a switch latches at its press: the lower of the
/// weapon in hand and the raise it owes the incoming one.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EquipDurations {
    pub lower_ms: u32,
    pub raise_ms: u32,
}

impl EquipDurations {
    /// The weapons' own durations at the wielder's `switch_speed`, both read at
    /// the press. A weapon that is gone contributes 0.
    pub fn at_speed(
        outgoing: Option<&WeaponComponent>,
        incoming: Option<&WeaponComponent>,
        switch_speed: f32,
    ) -> Self {
        crate::sim::composed_durations::composed_equip(
            outgoing.map_or(0, |weapon| weapon.effective().lower_ms),
            incoming.map_or(0, |weapon| weapon.effective().raise_ms),
            switch_speed,
        )
    }
}

/// A switch the local equip pass began or re-targeted this tick, with what it
/// latched. `durations.lower_ms` is the whole running lower: a re-target
/// reports the one it kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AcceptedSwitch {
    pub origin: usize,
    pub target: usize,
    pub durations: EquipDurations,
}

/// Admit a request by identity, independent of Inventory or actor kind. The
/// caller first filters out unavailable items and applies its life/reload gates.
/// Requests for the weapon in hand or the running target leave that switch alone.
pub fn wieldable_switch_request<T: Copy + Eq>(
    wielded: T,
    switch_target: Option<T>,
    requested: Option<T>,
) -> Option<WieldableSwitchRequest<T>> {
    let target = requested?;
    (target != wielded && switch_target != Some(target)).then_some(WieldableSwitchRequest {
        origin: wielded,
        target,
    })
}

/// Begin the incoming weapon's full raise, for the milliseconds its press
/// latched. Recovery it already owes keeps counting beside the raise, and the
/// swap never advances the incoming timer on the same tick.
pub fn begin_wieldable_raise(component: &mut WeaponComponent, raise_ms: u32) {
    super::state::begin_raising(component, raise_ms);
}

/// Advance the shared equip countdown and dispatch its expiry through the
/// canonical machine. A completed lower stays parked until the caller swaps
/// the hand and explicitly finishes it; a completed raise becomes ready.
/// Returns true when a lower has expired (it stays parked, so it keeps
/// returning true until the caller finishes it). It advances any `Raising` it
/// is given: a caller must not call it on the tick it began the raise.
pub fn advance_wieldable_switch(component: &mut WeaponComponent, tick_dt: f32) -> bool {
    use super::state::{StateTransition, WieldableStateEvent, transition_wieldable_state};
    use postretro_entities::components::wieldable_state::WieldableState;

    if !matches!(
        component.state,
        WieldableState::Lowering | WieldableState::Raising
    ) || super::super::reload::advance_timer(component, tick_dt).is_none()
    {
        return false;
    }
    // Equip rows consume no reload context or feedback. The state predicate
    // above keeps a reload from reaching this registry-free entry.
    transition_wieldable_state(
        component,
        WieldableStateEvent::Expired {
            pawn_present: false,
            feedback_tick: 0,
        },
        None,
    ) == StateTransition::Lowered
}

/// Cancel only equip state, retaining resources and every millisecond of owed
/// recovery. The machine's general Cancel row intentionally parks equip states.
pub fn cancel_wieldable_switch(component: &mut WeaponComponent) {
    use postretro_entities::components::wieldable_state::WieldableState;
    if matches!(
        component.state,
        WieldableState::Lowering | WieldableState::Raising
    ) {
        super::state::transition_to_idle(component);
    }
}
