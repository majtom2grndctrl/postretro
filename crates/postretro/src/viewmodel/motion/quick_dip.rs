// How far the weapon in hand is into its pose for a quick melee, 0..=1.
// See: context/lib/movement.md §1

use postretro_entities::EntityId;
use postretro_foundation::{ViewmodelMotionGroup, ViewmodelQuickMelee};

use super::vault_lower::floored;
use super::{FrameClock, QuickInView};
use crate::seam_carry::Heirs;
use crate::view_feel::presented_weight::{
    EaseShares, MIN_RELEASE_S, PresentedWeight, RESTART_PROGRESS_DROP, smoothstep,
};

/// The shares of a swing the weapon in hand goes down and comes back over. `None` where
/// its group is off.
pub(crate) fn quick_shares(group: ViewmodelMotionGroup<ViewmodelQuickMelee>) -> Option<EaseShares> {
    let ViewmodelMotionGroup::On(dip) = group else {
        return None;
    };
    Some(EaseShares {
        ease_in: dip.ease_in.unwrap_or(ViewmodelQuickMelee::DEFAULT_EASE_IN),
        ease_out: (dip.ease_out).unwrap_or(ViewmodelQuickMelee::DEFAULT_EASE_OUT),
    })
}

/// The swing or charge being followed, as last frame read it.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Followed {
    weapon: EntityId,
    charges: bool,
    progress: f32,
    length_s: f32,
    shares: Option<EaseShares>,
    /// The weight it began at: a strike that follows a charge or another strike finds the
    /// weapon down already.
    from: f32,
}

impl Followed {
    fn goes_on_as(&self, quick: &QuickInView) -> bool {
        self.weapon == quick.weapon
            && self.charges == quick.charges
            && self.length_s == quick.length_s
            && quick.progress > self.progress - RESTART_PROGRESS_DROP
    }

    /// Whether the ticks run since were enough to end a swing.
    fn ran_out_over(&self, clock: FrameClock) -> bool {
        let left_s = (1.0 - self.progress) * self.length_s;
        !self.charges && left_s < (clock.ticks as f32 + 0.5) * clock.tick_dt
    }

    /// Down over the first share, and for a swing back up over the last, so that the
    /// weapon is up as it ends. A charge holds it down for as long as it is held.
    fn target(&self) -> f32 {
        let Some(shares) = self.shares else {
            return 0.0;
        };
        let shares = floored(shares, self.length_s);
        let down = self.from + (1.0 - self.from) * smoothstep(self.progress / shares.ease_in);
        if self.charges {
            down
        } else {
            down.min(smoothstep((1.0 - self.progress) / shares.ease_out))
        }
    }
}

/// Render-side integrator for the dip. Not tick state.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(crate) struct QuickDip {
    weight: PresentedWeight,
    followed: Option<Followed>,
}

impl QuickDip {
    /// The heir of the weapon followed swings on for it.
    pub(super) fn pass_to(&mut self, heirs: &Heirs) {
        if let Some(followed) = self.followed.as_mut() {
            followed.weapon = heirs.of(followed.weapon).unwrap_or(followed.weapon);
        }
    }

    /// Advance by one frame and return the weight the quick weapon asks for.
    ///
    /// A swing cut short, or a charge let go, releases: the weapon in hand can already
    /// fire. So does a change to a weapon whose group differs.
    pub(crate) fn advance(
        &mut self,
        quick: Option<QuickInView>,
        shares: Option<EaseShares>,
        clock: FrameClock,
    ) -> f32 {
        let last = self.followed.take();
        let Some(quick) = quick else {
            if let Some(last) = last {
                if last.ran_out_over(clock) {
                    self.weight.rest();
                } else {
                    self.weight.begin_handover(MIN_RELEASE_S);
                }
            }
            return self.weight.follow_handover(0.0, clock.frame_dt);
        };
        let from = match last.filter(|last| last.goes_on_as(&quick)) {
            Some(last) => {
                if last.shares != shares {
                    self.weight.begin_handover(MIN_RELEASE_S);
                }
                last.from
            }
            None => {
                // It rises from what shows, so no release has to ease onto it.
                self.weight.begin_handover(0.0);
                self.weight.presented()
            }
        };
        let now = Followed {
            weapon: quick.weapon,
            charges: quick.charges,
            progress: quick.progress,
            length_s: quick.length_s,
            shares,
            from,
        };
        self.followed = Some(now);
        self.weight.follow_handover(now.target(), clock.frame_dt)
    }
}

#[cfg(test)]
#[path = "quick_dip_tests.rs"]
mod tests;
