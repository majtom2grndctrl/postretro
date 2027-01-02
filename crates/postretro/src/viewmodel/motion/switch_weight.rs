// How far a weapon switch lowers the weapon in hand, 0..=1.
// See: context/lib/movement.md §1

use postretro_entities::EntityId;

use super::FrameClock;
use super::signals::{Equip, EquipPhase, StateTimer, WeaponInHand};
use crate::seam_carry::Heirs;
use crate::view_feel::presented_weight::{LiveWeight, MIN_RELEASE_S, PresentedWeight, smoothstep};

/// The equip transition being followed, as last frame read it.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Followed {
    weapon: EntityId,
    equip: Equip,
    /// Where a lower rises from. A raise always starts fully lowered.
    from: f32,
}

/// Render-side integrator for the switch weight. Not tick state.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(crate) struct SwitchWeight {
    weight: PresentedWeight,
    followed: Option<Followed>,
    /// The weapon in hand last frame.
    weapon: Option<EntityId>,
}

impl SwitchWeight {
    /// Advance by one frame and return the weight this switch asks for.
    /// `presented` is the weight the weapon showed last frame, whatever put it
    /// there: a lower rises from it.
    ///
    /// A transition that stops early (a refusal, a snap to idle, a drop that
    /// puts another weapon in hand) releases over [`MIN_RELEASE_S`]: the weapon
    /// in hand can already fire, so it returns fast. One that ran out stops at
    /// 0 with no release.
    pub(crate) fn advance(
        &mut self,
        hand: Option<WeaponInHand>,
        presented: f32,
        clock: FrameClock,
    ) -> f32 {
        let last = self.followed.take();
        let last_weapon = std::mem::replace(&mut self.weapon, hand.map(|hand| hand.weapon));
        let equip = hand.and_then(|hand| hand.equip.map(|equip| (hand.weapon, equip)));
        let live = match equip {
            Some((weapon, Equip { phase, timer })) => {
                // A timer that ran backwards is a new transition: a refusal and
                // a press can land between two frames.
                let running = last.filter(|last| {
                    last.weapon == weapon
                        && last.equip.phase == phase
                        && timer.elapsed_ms() >= last.equip.timer.elapsed_ms()
                });
                Some(match phase {
                    EquipPhase::Lowering => self.lower(weapon, timer, running, presented, clock),
                    EquipPhase::Raising => self.raise(weapon, timer, running, clock),
                })
            }
            None => {
                if finished_unseen(hand, last_weapon, last, clock) {
                    self.weight.rest();
                } else if last.is_some() {
                    // Also a raise cut by a lower that the weapon's own clip shows. The
                    // clip starts from the held pose and knows nothing of this weight, so
                    // dropping what is left of it would step the weapon.
                    self.weight.begin_release();
                }
                None
            }
        };
        let live = live.map(|weight| LiveWeight {
            weight,
            release_s: MIN_RELEASE_S,
        });
        self.weight.follow(live, clock.frame_dt).presented
    }

    /// A weapon no heir stands in for is followed no further.
    pub(super) fn pass_to(&mut self, heirs: &Heirs) {
        self.weapon = heirs.passed(self.weapon);
        if let Some(followed) = self.followed.as_mut() {
            followed.weapon = heirs.of(followed.weapon).unwrap_or(followed.weapon);
        }
    }

    /// Rises to 1 from the weight presented when the lower began.
    fn lower(
        &mut self,
        weapon: EntityId,
        timer: StateTimer,
        running: Option<Followed>,
        presented: f32,
        clock: FrameClock,
    ) -> f32 {
        let from = running.map_or_else(
            || {
                self.weight.take_over();
                presented
            },
            |running| running.from,
        );
        self.followed = Some(Followed {
            weapon,
            equip: Equip {
                phase: EquipPhase::Lowering,
                timer,
            },
            from,
        });
        let progress = timer.presented_progress(clock).unwrap_or(1.0);
        // A lower only rises. A restart hides when the new lower's first tick
        // reads the same as the old one's, and its alpha starts over.
        (from + (1.0 - from) * smoothstep(progress)).max(self.weight.presented())
    }

    /// Falls to 0 from fully lowered. The model changes on the frame a raise
    /// appears, so the incoming weapon starts down whatever the outgoing one
    /// reached. A raise with no duration is already over.
    fn raise(
        &mut self,
        weapon: EntityId,
        timer: StateTimer,
        running: Option<Followed>,
        clock: FrameClock,
    ) -> f32 {
        self.followed = Some(Followed {
            weapon,
            equip: Equip {
                phase: EquipPhase::Raising,
                timer,
            },
            from: 1.0,
        });
        let progress = timer.presented_progress(clock).unwrap_or(1.0);
        let weight = 1.0 - smoothstep(progress);
        if running.is_some() {
            // Rounding between one tick's end and the next one's start never
            // nudges it back down.
            weight.min(self.weight.presented())
        } else {
            self.weight.take_over();
            weight
        }
    }
}

/// Whether the switch ran to its end since last frame, with no equip running
/// now: the followed raise expired, or another weapon came up and finished
/// raising before a frame could show it.
fn finished_unseen(
    hand: Option<WeaponInHand>,
    last_weapon: Option<EntityId>,
    last: Option<Followed>,
    clock: FrameClock,
) -> bool {
    let Some(hand) = hand else {
        return false;
    };
    if last_weapon.is_some_and(|last_weapon| last_weapon != hand.weapon) {
        return hand.switched_from == last_weapon;
    }
    last.is_some_and(|last| {
        last.equip.phase == EquipPhase::Raising && last.equip.timer.ran_out_over(clock)
    })
}

#[cfg(test)]
#[path = "switch_weight_tests.rs"]
mod tests;
