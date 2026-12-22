// Per-frame read point over the local pawn's active weapon, for drawing it.
// See: context/lib/movement.md §1

use postretro_entities::components::inventory::Inventory;
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::components::wieldable_state::WieldableState;
use postretro_entities::{EntityId, EntityRegistry};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EquipPhase {
    Lowering,
    Raising,
}

/// A running equip transition's timer as the latest tick left it. The total is
/// the one the transition latched when it began, never the authored duration.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct EquipTimer {
    pub(crate) phase: EquipPhase,
    pub(crate) total_ms: u32,
    pub(crate) remaining_ms: u32,
    /// Fraction of a millisecond already elapsed.
    pub(crate) elapsed_sub_ms: f64,
}

impl EquipTimer {
    pub(crate) fn elapsed_ms(&self) -> f64 {
        f64::from(self.total_ms.saturating_sub(self.remaining_ms)) + self.elapsed_sub_ms
    }

    /// Share of the transition this frame shows. The timer keeps no
    /// previous-tick copy, so the frame shows it `(1 − alpha)` of a tick behind
    /// the latest tick. `None` for a transition with no duration.
    pub(crate) fn presented_progress(&self, tick_dt: f32, alpha: f32) -> Option<f32> {
        if self.total_ms == 0 {
            return None;
        }
        // Same conversion as the sim's countdown, so the end of one tick and
        // the start of the next show the same instant.
        let tick_ms = f64::from(tick_dt) * 1000.0;
        let behind_ms = (1.0 - f64::from(alpha.clamp(0.0, 1.0))) * tick_ms;
        let presented_ms = self.elapsed_ms() - behind_ms;
        Some((presented_ms / f64::from(self.total_ms)).clamp(0.0, 1.0) as f32)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct WeaponInHand {
    pub(crate) weapon: EntityId,
    /// The equip transition it is in, if any.
    pub(crate) equip: Option<EquipTimer>,
}

/// The pawn's active weapon. `None` when it holds none, and on a connected
/// client until its inventory exists.
pub(crate) fn weapon_in_hand(registry: &EntityRegistry, pawn: EntityId) -> Option<WeaponInHand> {
    let weapon = registry
        .get_component::<Inventory>(pawn)
        .ok()?
        .active_wieldable()?;
    let component = registry.get_component::<WeaponComponent>(weapon).ok()?;
    let phase = match component.state {
        WieldableState::Lowering => Some(EquipPhase::Lowering),
        WieldableState::Raising => Some(EquipPhase::Raising),
        WieldableState::Idle
        | WieldableState::Charging(_)
        | WieldableState::Executing(_)
        | WieldableState::Reloading
        | WieldableState::ShellLoading => None,
    };
    Some(WeaponInHand {
        weapon,
        equip: phase.map(|phase| EquipTimer {
            phase,
            total_ms: component.state_total_ms,
            remaining_ms: component.state_remaining_ms,
            elapsed_sub_ms: component.state_elapsed_sub_ms,
        }),
    })
}
