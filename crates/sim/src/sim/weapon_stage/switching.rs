// Identity-based switch admission and the shared incoming-weapon deploy clamp.
// See: context/lib/entity_model.md §2 (Weapon state, Equipment sets)

use postretro_entities::components::weapon::WeaponComponent;

/// The hand and target captured by an accepted request. Each new request owns
/// its own origin, including a retarget while the outgoing weapon is lowering.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WieldableSwitchRequest<T> {
    pub origin: T,
    pub target: T,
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

/// Begin the incoming weapon's full raise, preserving any longer recovery it
/// already owes. The swap never advances the incoming timer on the same tick.
pub fn begin_wieldable_raise(component: &mut WeaponComponent) {
    component.cooldown_remaining_ms = component
        .cooldown_remaining_ms
        .max(component.raise_ms as f32);
    super::state::begin_raising(component);
}
