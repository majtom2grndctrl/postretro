// How far a vault that blocks fire lowers the weapon in hand, 0..=1.
// See: context/lib/movement.md §1, §4 (Vault)

use postretro_foundation::{VaultPoseRow, ViewmodelMotionGroup, ViewmodelVaultShares};

use super::FrameClock;
use crate::view_feel::pose::VaultViewInput;
use crate::view_feel::presented_weight::{EaseShares, MIN_RELEASE_S, PresentedWeight};

/// Shortest ramp down or up, seconds, unless half the time there is is shorter.
const MIN_RAMP_S: f32 = 0.1;

/// The shares of the climb this weapon ramps over. A share its `vault` group
/// omits takes half the camera pose row's, so the weapon is away before the
/// pose reaches full swing and back up as the pawn tops out. `None` where the
/// group is off.
pub(crate) fn vault_shares(
    group: ViewmodelMotionGroup<ViewmodelVaultShares>,
    pose_row: Option<&VaultPoseRow>,
) -> Option<EaseShares> {
    let ViewmodelMotionGroup::On(authored) = group else {
        return None;
    };
    let (pose_in, pose_out) = pose_row.map_or(
        (
            VaultPoseRow::DEFAULT_EASE_IN,
            VaultPoseRow::DEFAULT_EASE_OUT,
        ),
        |row| (row.ease_in, row.ease_out),
    );
    Some(EaseShares {
        ease_in: authored.ease_in.unwrap_or(pose_in / 2.0),
        ease_out: authored.ease_out.unwrap_or(pose_out / 2.0),
    })
}

/// Both ramps held to at least [`MIN_RAMP_S`] and at most half of what lowers the
/// weapon, `length_s` long. The camera pose lets a share of 0 snap; the weapon may
/// not, because fire returns at the end and it has to be up by then.
pub(super) fn floored(shares: EaseShares, length_s: f32) -> EaseShares {
    let floor = MIN_RAMP_S / length_s;
    EaseShares {
        ease_in: shares.ease_in.max(floor).min(0.5),
        ease_out: shares.ease_out.max(floor).min(0.5),
    }
}

/// The vault being followed, as last frame read it.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Followed {
    path_s: f32,
    /// Climb time the latest tick had run, seconds.
    elapsed_s: f32,
    shares: Option<EaseShares>,
}

impl Followed {
    /// Whether the climb ended by reaching its end. The tick after the path's
    /// last one is the exit, and the clock sits on whole ticks, so half a tick
    /// separates the exit from a vault that ended any sooner.
    fn ran_out_over(&self, clock: FrameClock) -> bool {
        self.path_s - self.elapsed_s < (clock.ticks as f32 - 0.5) * clock.tick_dt
    }

    /// Whether `next` is this same climb, `clock.ticks` later.
    fn runs_on_to(&self, next: &Followed, clock: FrameClock) -> bool {
        let ran_s = clock.ticks as f32 * clock.tick_dt;
        self.shares == next.shares
            && self.path_s == next.path_s
            && (next.elapsed_s - self.elapsed_s - ran_s).abs() < 0.5 * clock.tick_dt
    }
}

/// Render-side integrator for the vault weight. Not tick state.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(crate) struct VaultLower {
    weight: PresentedWeight,
    followed: Option<Followed>,
}

impl VaultLower {
    /// Advance by one frame and return the weight this vault asks for.
    ///
    /// The weight is the climb's own envelope, so it reaches 0 as the pawn
    /// reaches the top, and a climb that runs out stops there with no release.
    /// Anything that moves the envelope under the weight eases onto it from
    /// what was presented: a vault first seen part-way, one that a reconcile
    /// rewinds, skips ahead or ends early, and a repoint to a weapon with other
    /// shares or none.
    pub(crate) fn advance(
        &mut self,
        vault: Option<VaultViewInput>,
        shares: Option<EaseShares>,
        clock: FrameClock,
    ) -> f32 {
        let last = self.followed.take();
        let Some(vault) = vault else {
            if let Some(last) = last {
                if last.ran_out_over(clock) {
                    self.weight.rest();
                } else {
                    self.weight.begin_handover(MIN_RELEASE_S);
                }
            }
            return self.weight.follow_handover(0.0, clock.frame_dt);
        };

        let presented_s = vault.progress * vault.path_s;
        let now = Followed {
            path_s: vault.path_s,
            elapsed_s: presented_s + clock.behind_s(),
            shares,
        };
        let on_course = match last {
            Some(last) => last.runs_on_to(&now, clock),
            // It began within the ticks this frame ran.
            None => now.elapsed_s < (clock.ticks as f32 + 0.5) * clock.tick_dt,
        };
        if !on_course {
            // The weapon has to be up as the climb ends.
            self.weight
                .begin_handover(MIN_RELEASE_S.min(vault.path_s - presented_s));
        }
        self.followed = Some(now);
        let target = shares.map_or(0.0, |shares| {
            floored(shares, vault.path_s).envelope(vault.progress)
        });
        self.weight.follow_handover(target, clock.frame_dt)
    }
}

#[cfg(test)]
#[path = "vault_lower_tests.rs"]
mod tests;
