// The promote, hold and demote lifecycle of a baked light that casts a live shadow.
// See: context/lib/rendering_pipeline.md §4

use super::promotion_pick::PromotionCandidateLookup;
use super::renderer_types::{PromotedBakedLightState, PromotedShadowPoolKind};

/// Duration of the promoted baked-light fade-in. Kept public so the game-side
/// bridge can open an animated candidate's lookahead gate exactly one ramp
/// window before its next bright interval.
pub const PROMOTE_SECONDS: f32 = 0.3;
pub(super) const STICKY_SECONDS: f32 = 0.5;
pub(super) const DEMOTE_SECONDS: f32 = 0.3;

/// Drop incumbents that cannot contribute after this frame's lifecycle step.
/// Ranking must see the released slot immediately; clearing its assignment only
/// after ranking would leave a one-frame hole that no challenger can fill.
pub(super) fn release_promoted_baked_incumbents_before_ranking(
    selected_static_states: &mut [PromotedBakedLightState],
    animated_baked_states: &mut [PromotedBakedLightState],
    promotion_candidate_lookup: &PromotionCandidateLookup,
    visible_lights: &[bool],
    promoted_baked_has_shadow_receiver: &[bool],
    frame_dt: f32,
) {
    for (selection_index, state) in selected_static_states.iter_mut().enumerate() {
        let Some(candidate_index) = promotion_candidate_lookup
            .selected_static
            .get(selection_index)
            .copied()
            .flatten()
        else {
            continue;
        };
        let gate_passed = visible_lights.get(candidate_index).copied().unwrap_or(true);
        if promoted_incumbent_reaches_zero(state, gate_passed, frame_dt) {
            *state = PromotedBakedLightState::default();
        }
    }

    for (animated_index, state) in animated_baked_states.iter_mut().enumerate() {
        let candidate_index = promotion_candidate_lookup
            .animated_baked
            .get(animated_index)
            .copied()
            .flatten();
        let has_shadow_receiver = candidate_index
            .and_then(|candidate_index| {
                promoted_baked_has_shadow_receiver
                    .get(candidate_index)
                    .copied()
            })
            .unwrap_or(false);
        if reset_animated_promotion_without_receiver(state, has_shadow_receiver) {
            continue;
        }
        let gate_passed = candidate_index
            .and_then(|candidate_index| visible_lights.get(candidate_index).copied())
            .unwrap_or(false);
        if promoted_incumbent_reaches_zero(state, gate_passed, frame_dt) {
            *state = PromotedBakedLightState::default();
        }
    }
}

fn promoted_incumbent_reaches_zero(
    state: &PromotedBakedLightState,
    gate_passed: bool,
    frame_dt: f32,
) -> bool {
    state.pool_kind.is_some()
        && !gate_passed
        && state.sticky_remaining <= 0.0
        && step_toward(state.weight, 0.0, frame_dt / DEMOTE_SECONDS) <= 0.0
}

pub(super) fn step_toward(value: f32, target: f32, step: f32) -> f32 {
    if step <= 0.0 {
        return value.clamp(0.0, 1.0);
    }
    if value < target {
        (value + step).min(target)
    } else {
        (value - step).max(target)
    }
    .clamp(0.0, 1.0)
}

/// The step the promote/demote lifecycle advances by this frame. A level's
/// first drawn frame steps a whole promotion, so a light promoted on it starts
/// at full weight; later promotions crossfade over [`PROMOTE_SECONDS`].
pub(super) fn promotion_frame_dt(elapsed: Option<f32>, start_whole: bool) -> f32 {
    let frame_dt = elapsed.unwrap_or(1.0 / 60.0);
    if start_whole {
        frame_dt.max(PROMOTE_SECONDS)
    } else {
        frame_dt
    }
}

/// Advance the sticky promote/demote lifecycle while the candidate
/// retains its assignment. The wrapper below handles resource loss first.
pub(super) fn advance_promoted_baked_state(
    state: &mut PromotedBakedLightState,
    assigned: Option<(PromotedShadowPoolKind, u32, f32, bool)>,
    frame_dt: f32,
) {
    if let Some((pool_kind, slot, score, gate_passed)) = assigned {
        state.pool_kind = Some(pool_kind);
        state.slot = slot;
        state.last_score = score;
        if gate_passed {
            state.sticky_remaining = STICKY_SECONDS;
            state.weight = step_toward(state.weight, 1.0, frame_dt / PROMOTE_SECONDS);
        } else if state.sticky_remaining > 0.0 {
            state.sticky_remaining = (state.sticky_remaining - frame_dt).max(0.0);
        } else {
            state.weight = step_toward(state.weight, 0.0, frame_dt / DEMOTE_SECONDS);
        }
    } else {
        state.pool_kind = None;
        state.sticky_remaining = 0.0;
        state.weight = step_toward(state.weight, 0.0, frame_dt / DEMOTE_SECONDS);
    }
}

/// A selected-static fade is valid only while the pool assignment keeps its
/// forward replacement record alive. Ordinary visibility loss retains the
/// incumbent slot and can demote smoothly; eviction by a shared challenger
/// restores the full baked delta atomically.
pub(super) fn advance_selected_static_promoted_baked_state(
    state: &mut PromotedBakedLightState,
    assigned: Option<(PromotedShadowPoolKind, u32, f32, bool)>,
    frame_dt: f32,
) {
    if assigned.is_none() {
        *state = PromotedBakedLightState::default();
        return;
    }
    advance_promoted_baked_state(state, assigned, frame_dt);
}

/// Animated promotion can fade only while it still owns a shadow slot. A pool
/// eviction has no runtime resource to support a partial forward arm, so it
/// falls back atomically to the full baked delta.
pub(super) fn advance_animated_promoted_baked_state(
    state: &mut PromotedBakedLightState,
    assigned: Option<(PromotedShadowPoolKind, u32, f32, bool)>,
    frame_dt: f32,
) {
    if assigned.is_none() {
        *state = PromotedBakedLightState::default();
        return;
    }
    advance_promoted_baked_state(state, assigned, frame_dt);
}

/// Advance a baked light of a level no frame draws yet: play's lifecycle in
/// whole steps, with no fade and no seat. `picked` says whether its gate
/// passed; `None` is a light the pick left out. A light is promoted exactly
/// while sticky time is left, so a later drawn frame never meets one it would
/// fade at once.
pub(super) fn advance_unseated_state(
    state: &mut PromotedBakedLightState,
    picked: Option<bool>,
    frame_dt: f32,
) {
    let sticky_remaining = match picked {
        Some(true) => STICKY_SECONDS,
        Some(false) if state.weight > 0.0 => (state.sticky_remaining - frame_dt).max(0.0),
        _ => 0.0,
    };
    *state = PromotedBakedLightState {
        weight: if sticky_remaining > 0.0 { 1.0 } else { 0.0 },
        sticky_remaining,
        ..PromotedBakedLightState::default()
    };
}

/// Unlike a normal eligibility or brightness miss (which participates in the
/// sticky crossfade), no receiver means no
/// runtime shadow term exists to cover a partially reduced baked delta. Clear
/// the raw AnimatedBakedLights state in one step; the caller then drops its
/// cache record and slot assignment in the same frame.
pub(super) fn reset_animated_promotion_without_receiver(
    state: &mut PromotedBakedLightState,
    has_shadow_receiver: bool,
) -> bool {
    if has_shadow_receiver {
        return false;
    }
    *state = PromotedBakedLightState::default();
    true
}
