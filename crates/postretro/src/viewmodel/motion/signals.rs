// Per-frame read point over the local pawn's active weapon, for drawing it.
// See: context/lib/movement.md §1

use postretro_entities::components::inventory::Inventory;
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::components::wieldable_state::WieldableState;
use postretro_entities::{EntityId, EntityRegistry};
use postretro_foundation::PlayerMovementComponent;

use super::FrameClock;
use crate::view_feel::pose::VaultViewInput;

/// How far a countdown may miss a whole millisecond and still have reached it:
/// the sim rounds its last step to the boundary.
const COUNTDOWN_TOLERANCE_MS: f64 = 0.01;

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

    /// Whether the ticks run since this reading were enough to finish it. The
    /// sim zeroes a timer that expires and one that is cut short alike, so
    /// only the last reading tells them apart.
    pub(crate) fn ran_out_over(&self, clock: FrameClock) -> bool {
        let remaining_ms = f64::from(self.remaining_ms) - self.elapsed_sub_ms;
        remaining_ms
            <= f64::from(clock.ticks) * f64::from(clock.tick_dt) * 1000.0 + COUNTDOWN_TOLERANCE_MS
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct WeaponInHand {
    pub(crate) weapon: EntityId,
    /// The equip transition it is in, if any.
    pub(crate) equip: Option<EquipTimer>,
    /// The weapon the latest switch left, while that switch stands: a refusal
    /// or a drop clears it, a raise that finishes does not.
    pub(crate) switched_from: Option<EntityId>,
}

/// The pawn's active weapon. `None` when it holds none, and on a connected
/// client until its inventory exists.
pub(crate) fn weapon_in_hand(registry: &EntityRegistry, pawn: EntityId) -> Option<WeaponInHand> {
    let inventory = registry.get_component::<Inventory>(pawn).ok()?;
    let weapon = inventory.active_wieldable()?;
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
        switched_from: inventory
            .switch_origin
            .and_then(|slot| inventory.wieldables.get(slot).copied().flatten()),
    })
}

/// The pawn's vault as this frame presents it, while that vault blocks fire.
///
/// It lasts to the end of the path. The fire gate itself can open a tick
/// earlier, and an activation the vault spares changes nothing here: fire is
/// blocked either way.
pub(crate) fn fire_blocking_vault(
    registry: &EntityRegistry,
    pawn: EntityId,
    clock: FrameClock,
) -> Option<VaultViewInput> {
    let movement = registry
        .get_component::<PlayerMovementComponent>(pawn)
        .ok()?;
    if movement.vault.as_ref()?.allow_fire {
        return None;
    }
    crate::frame_eye::presented_vault(registry, movement, clock.tick_dt, clock.alpha)
}
