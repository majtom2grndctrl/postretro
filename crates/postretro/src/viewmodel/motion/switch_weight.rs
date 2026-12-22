// How far a weapon switch lowers the weapon in hand, 0..=1.
// See: context/lib/movement.md §1

use postretro_entities::EntityId;

use super::FrameClock;
use super::signals::{EquipPhase, EquipTimer, WeaponInHand};
use crate::view_feel::presented_weight::{LiveWeight, MIN_RELEASE_S, PresentedWeight, smoothstep};

#[cfg(test)]
#[path = "switch_weight_tests.rs"]
mod tests;

/// The lower being followed.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Lower {
    weapon: EntityId,
    /// The weight presented when it began.
    from: f32,
    /// Its timer at the latest tick last frame, milliseconds.
    elapsed_ms: f64,
}

/// Render-side integrator for the switch weight. Not tick state.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(crate) struct SwitchWeight {
    weight: PresentedWeight,
    lower: Option<Lower>,
    /// An equip transition drove the weight last frame.
    switching: bool,
}

impl SwitchWeight {
    /// Advance by one frame and return the presented weight.
    ///
    /// A transition that stops with weight left (a refusal, a snap to idle, a
    /// drop that puts another weapon in hand) releases over
    /// [`MIN_RELEASE_S`]: the weapon in hand can already fire, so it returns
    /// fast.
    pub(crate) fn advance(&mut self, hand: Option<WeaponInHand>, clock: FrameClock) -> f32 {
        let equip = hand.and_then(|hand| hand.equip.map(|timer| (hand.weapon, timer)));
        let live = equip.map(|(weapon, timer)| match timer.phase {
            EquipPhase::Lowering => self.follow_lower(weapon, timer, clock),
            // The model changes on the frame a raise appears, so the incoming
            // weapon starts fully lowered whatever the outgoing one reached.
            EquipPhase::Raising => {
                self.lower = None;
                1.0
            }
        });
        if live.is_none() {
            self.lower = None;
            if self.switching {
                self.weight.begin_release();
            }
        }
        self.switching = live.is_some();
        let live = live.map(|weight| LiveWeight {
            weight,
            release_s: MIN_RELEASE_S,
        });
        self.weight.follow(live, clock.frame_dt).presented
    }

    /// A lower rises to 1 from the weight presented when it began, whatever
    /// left it there.
    fn follow_lower(&mut self, weapon: EntityId, timer: EquipTimer, clock: FrameClock) -> f32 {
        let elapsed_ms = timer.elapsed_ms();
        let from = match self.lower {
            // A timer that ran backwards is a new lower: a refusal and a press
            // can land between two frames.
            Some(lower) if lower.weapon == weapon && elapsed_ms >= lower.elapsed_ms => lower.from,
            _ => self.weight.take_over(),
        };
        self.lower = Some(Lower {
            weapon,
            from,
            elapsed_ms,
        });
        let progress = timer
            .presented_progress(clock.tick_dt, clock.alpha)
            .unwrap_or(1.0);
        // A lower only rises. A restart hides when the new lower's first tick
        // reads the same as the old one's, and its alpha starts over.
        (from + (1.0 - from) * smoothstep(progress)).max(self.weight.presented())
    }
}
