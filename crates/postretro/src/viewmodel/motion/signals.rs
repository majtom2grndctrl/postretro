// Per-frame read point over the local pawn's active weapon, for drawing it.
// See: context/lib/movement.md §1

use postretro_entities::components::inventory::Inventory;
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::components::wieldable_state::WieldableState;
use postretro_entities::{Emitter, EntityId, EntityRegistry, MovementEmission, WeaponEmission};
use postretro_foundation::PlayerMovementComponent;

use super::FrameClock;
use super::host_reload_clock::HostReloadClock;
use crate::sound_events::ReloadReading;
use crate::view_feel::pose::VaultViewInput;

/// How far a countdown may miss a whole millisecond and still have reached it:
/// the sim rounds its last step to the boundary.
const COUNTDOWN_TOLERANCE_MS: f64 = 0.01;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EquipPhase {
    Lowering,
    Raising,
}

/// A timed weapon state's timer as the latest tick left it. The total is the one
/// the state latched when it began, never the authored duration.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct StateTimer {
    pub(crate) total_ms: u32,
    pub(crate) remaining_ms: u32,
    /// Fraction of a millisecond already elapsed.
    pub(crate) elapsed_sub_ms: f64,
}

impl StateTimer {
    pub(crate) fn elapsed_ms(&self) -> f64 {
        f64::from(self.total_ms.saturating_sub(self.remaining_ms)) + self.elapsed_sub_ms
    }

    /// Share of the state's time this frame shows. The timer keeps no
    /// previous-tick copy, so the frame shows it `(1 − alpha)` of a tick behind
    /// the latest tick. `None` for a state with no duration.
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

    /// Whether the state began in the ticks since the last frame. The tick that
    /// begins one already counts toward it.
    fn began_within(&self, clock: FrameClock) -> bool {
        clock.ticks > 0
            && self.elapsed_ms()
                <= f64::from(clock.ticks) * f64::from(clock.tick_dt) * 1000.0
                    + COUNTDOWN_TOLERANCE_MS
    }
}

/// A running equip transition.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Equip {
    pub(crate) phase: EquipPhase,
    pub(crate) timer: StateTimer,
}

/// A reload as this frame presents it. Each shell of a per-shell reload is a
/// cycle of its own.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ReloadCycle {
    /// 0..=1.
    pub(crate) progress: f32,
    pub(crate) length_s: f32,
    /// Whether it began since the last frame. Progress alone can hide that
    /// when a shell is short beside the frame or the host's samples.
    pub(crate) begins: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct WeaponInHand {
    pub(crate) weapon: EntityId,
    /// Whether this peer's own weapon machine has it idle. A connected
    /// client's stays idle through a reload; see [`reload_cycle`].
    pub(crate) idle: bool,
    /// The equip transition it is in, if any.
    pub(crate) equip: Option<Equip>,
    /// The reload this peer's own weapon machine runs, if any. A connected
    /// client's runs none; see [`reload_cycle`].
    pub(crate) reload: Option<StateTimer>,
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
    let timer = StateTimer {
        total_ms: component.state_total_ms,
        remaining_ms: component.state_remaining_ms,
        elapsed_sub_ms: component.state_elapsed_sub_ms,
    };
    let equip = |phase| Some(Equip { phase, timer });
    let (equip, reload) = match component.state {
        WieldableState::Lowering => (equip(EquipPhase::Lowering), None),
        WieldableState::Raising => (equip(EquipPhase::Raising), None),
        WieldableState::Reloading | WieldableState::ShellLoading => (None, Some(timer)),
        WieldableState::Idle | WieldableState::Charging(_) | WieldableState::Executing(_) => {
            (None, None)
        }
    };
    Some(WeaponInHand {
        weapon,
        idle: component.state == WieldableState::Idle,
        equip,
        reload,
        switched_from: inventory
            .switch_origin
            .and_then(|slot| inventory.wieldables.get(slot).copied().flatten()),
    })
}

/// The reload the weapon in hand is running: this peer's own where it runs one,
/// else the one the host replicated, on `host_clock`, about a round trip late.
pub(crate) fn reload_cycle(
    hand: Option<WeaponInHand>,
    host: ReloadReading,
    host_clock: &mut HostReloadClock,
    clock: FrameClock,
) -> Option<ReloadCycle> {
    let replicated = host_clock.advance(hand, host, clock.frame_dt);
    let Some(timer) = hand.and_then(|hand| hand.reload) else {
        return replicated;
    };
    Some(ReloadCycle {
        progress: timer.presented_progress(clock.tick_dt, clock.alpha)?,
        length_s: timer.total_ms as f32 / 1000.0,
        begins: timer.began_within(clock),
    })
}

/// The shots `pawn` fired this frame, over the emissions the fire sound reads:
/// one per shot, however many pellets it threw. On a host they include every
/// shooter's. On a client they are its own predicted shots alone, without the
/// pulls it presents as dry or silent.
pub(crate) fn shots_by(pawn: EntityId, emissions: &[WeaponEmission]) -> u32 {
    emissions
        .iter()
        .filter(|emission| emission.address == "activate" && is_from(pawn, &emission.emitter))
        .count() as u32
}

/// The landings `pawn` made this frame, over the emissions the landing sound
/// reads. A client's come from forward prediction, never from a replay.
pub(crate) fn landings_of(pawn: EntityId, emissions: &[MovementEmission]) -> u32 {
    emissions
        .iter()
        .filter(|emission| emission.address == "landed" && is_from(pawn, &emission.emitter))
        .count() as u32
}

fn is_from(pawn: EntityId, emitter: &Emitter) -> bool {
    matches!(emitter, Emitter::Entity { id, .. } if *id == pawn)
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
