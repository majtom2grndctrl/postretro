// The vault row of `viewFeel.pose`: weighted by the climb's own progress, with
// an optional entry-referenced ledge focus.
// See: context/lib/movement.md §1

use glam::{Vec2, Vec3};
use postretro_foundation::{LedgeFocus, VaultPoseRow};
use postretro_physics::movement::vault_path_ms;

use super::PoseValues;
use crate::view_feel::presented_weight::{Cycle, CycleWeight, EaseShares, WeightFrame};

#[cfg(test)]
pub(super) use crate::view_feel::presented_weight::MIN_RELEASE_S;

/// Floor on the eye's horizontal distance to the landing spot, metres. As the
/// eye passes over the landing spot the distance goes to 0 and the ledge line
/// toward −90°; the floor bounds it (−71.6° at an eye 1.5 m above the spot).
/// With a nonzero `easeOut` the row is also easing out there; with 0 the floor
/// is the only bound short of `maxPitch`.
pub(super) const LEDGE_FOCUS_MIN_HORIZONTAL_M: f32 = 0.5;

/// The local pawn's vault this frame, as the camera presents it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct VaultViewInput {
    /// Presented share of the vault, 0..=1.
    pub(crate) progress: f32,
    /// How long the climb runs, seconds: `durationMs` rounded up to whole
    /// ticks, as the movement path runs it.
    pub(crate) path_s: f32,
    /// The landing spot in world space at this frame's interpolation share,
    /// through the carrying mover's presented pose. `None` when the mover has
    /// no presented pose; the row then holds the focus it last showed.
    pub(crate) landing: Option<Vec3>,
}

impl VaultViewInput {
    /// The presented progress of a vault whose latest tick left `elapsed_ms`
    /// with `durationMs` `duration_ms`: the camera shows the pose `alpha` of
    /// the way from the previous tick to that one, so the vault it shows is
    /// `(1 − alpha)` of a tick behind it. Progress is over the path's own
    /// length (`vault_path_ms`), so it reaches 1 as the pawn reaches the top.
    /// An `alpha` past 1 runs the vault on toward the next tick.
    pub(crate) fn presented(
        elapsed_ms: f32,
        duration_ms: f32,
        tick_s: f32,
        alpha: f32,
        landing: Option<Vec3>,
    ) -> Self {
        let step_ms = tick_s * 1000.0;
        let path_ms = vault_path_ms(duration_ms, step_ms);
        let presented_ms = elapsed_ms - (1.0 - alpha.clamp(0.0, 2.0)) * step_ms;
        let progress = if path_ms > 0.0 {
            (presented_ms / path_ms).clamp(0.0, 1.0)
        } else {
            1.0
        };
        Self {
            progress,
            path_s: path_ms / 1000.0,
            landing,
        }
    }
}

/// Render-side integrator for the vault row. Not tick state.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(super) struct VaultRowState {
    /// The row's timing, before the view-feel scale.
    weight: CycleWeight,
    /// Values presented last frame, unweighted and unscaled: a release fades
    /// these, since the vault's geometry is gone once it ends.
    values: PoseValues,
    /// The values a release started from.
    release_values: PoseValues,
    /// Ledge focus reference, degrees: the aim pitch the pose's first frame on
    /// this vault rendered, plus the row's literal pitch.
    pub(super) reference_deg: f32,
    /// Ledge focus this vault last presented, degrees, unweighted: held while
    /// its landing spot has no presented pose.
    pub(super) focus_deg: f32,
}

fn ease_shares(row: &VaultPoseRow) -> EaseShares {
    EaseShares {
        ease_in: row.ease_in,
        ease_out: row.ease_out,
    }
}

#[cfg(test)]
pub(super) fn envelope(row: &VaultPoseRow, progress: f32) -> f32 {
    ease_shares(row).envelope(progress)
}

/// Advance the row's timing by one frame and take a ledge-focus reference when
/// the pose starts following a vault.
///
/// While `vaulting` is set the live weight tracks the climb itself, not a
/// timer. Every other way out (an abort, death, a reconcile that ends the vault
/// with no edge) releases the presented weight and values. A vault the pose was
/// not following takes the reference from this frame's `aim_pitch_deg`, on a
/// zero-length frame too. A descriptor refresh clears the state instead
/// (`clear_state_effects`).
pub(super) fn advance(
    row: &VaultPoseRow,
    vaulting: Option<VaultViewInput>,
    aim_pitch_deg: f32,
    state: &mut VaultRowState,
    frame_dt: f32,
) -> WeightFrame {
    let climb = vaulting.map(|input| Cycle {
        progress: input.progress,
        length_s: input.path_s,
        shares: ease_shares(row),
    });
    let frame = state.weight.advance(climb, frame_dt);
    if frame.released {
        state.release_values = state.values;
    }
    if frame.joined {
        state.reference_deg = aim_pitch_deg + row.channels.pitch;
        state.focus_deg = 0.0;
    }
    frame.weight
}

/// The row's presented weight and values this frame, the values recorded for the
/// next.
///
/// A release and a live vault overlapping blend the two value sets by their
/// weights, so a re-vault at a different ledge or a rewind never steps; equal
/// value sets present exactly as one. `live_values` carries this frame's ledge
/// focus in its pitch.
pub(super) fn present(
    weights: WeightFrame,
    live_values: PoseValues,
    state: &mut VaultRowState,
) -> (f32, PoseValues) {
    if !weights.hold {
        state.values = blend(
            weights.release,
            state.release_values,
            weights.live,
            live_values,
        );
    }
    (weights.presented, state.values)
}

/// The row's weight and blended eye drop this frame, before the line is
/// measured: eye drop never depends on focus, so its blend is known early.
pub(super) fn eye_drop(
    weights: WeightFrame,
    live_eye_drop: f32,
    state: &VaultRowState,
) -> (f32, f32) {
    let drop = if weights.hold {
        state.values.eye_drop
    } else {
        blend_channel(
            weights.release,
            state.release_values.eye_drop,
            weights.live,
            live_eye_drop,
        )
    };
    (weights.presented, drop)
}

fn blend(w_a: f32, a: PoseValues, w_b: f32, b: PoseValues) -> PoseValues {
    PoseValues {
        pitch: blend_channel(w_a, a.pitch, w_b, b.pitch),
        roll: blend_channel(w_a, a.roll, w_b, b.roll),
        eye_drop: blend_channel(w_a, a.eye_drop, w_b, b.eye_drop),
        fov: blend_channel(w_a, a.fov, w_b, b.fov),
    }
}

fn blend_channel(w_a: f32, a: f32, w_b: f32, b: f32) -> f32 {
    if w_a <= 0.0 {
        b
    } else if w_b <= 0.0 {
        a
    } else {
        (w_a * a + w_b * b) / (w_a + w_b)
    }
}

/// Ledge focus, degrees (≤ 0): `strength` of the gap from `reference_deg` down
/// to the line from `eye` to `landing`, capped at `max_pitch`. Nothing while
/// the reference is at or below the line, and nothing when the landing spot is
/// at or above the eye, so the pull is never upward. Pitch only: the bearing
/// to the landing spot never enters it.
pub(super) fn ledge_focus(focus: &LedgeFocus, eye: Vec3, landing: Vec3, reference_deg: f32) -> f32 {
    let rise = landing.y - eye.y;
    if rise.is_nan() || rise >= 0.0 {
        return 0.0;
    }
    let horizontal = Vec2::new(landing.x - eye.x, landing.z - eye.z)
        .length()
        .max(LEDGE_FOCUS_MIN_HORIZONTAL_M);
    let line_deg = rise.atan2(horizontal).to_degrees();
    let offset = (focus.strength * (line_deg - reference_deg).min(0.0)).max(-focus.max_pitch);
    if offset.is_finite() { offset } else { 0.0 }
}
