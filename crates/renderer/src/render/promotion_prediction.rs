// The baked lights an unpublished level will promote on its first drawn frame, chosen ahead by that frame's own pick.
// See: context/lib/rendering_pipeline.md §4 (Cluster SH residency, Held compose)

use glam::Vec3;
use postretro_render_data::cone_frustum::Aabb;

use super::level_resource_set::{LevelResourceSet, LevelSetId, LevelSetMiss};
use super::promotion_lifecycle::{advance_unseated_state, promotion_frame_dt};
use super::promotion_pick::{PromotionFacts, PromotionPick, ShadowCandidates, pick_promotions};
use super::renderer_types::{
    MAX_ANIMATED_BAKED_LIGHTS, MAX_PROMOTED_CUBE, MAX_PROMOTED_SPOT, PromotedBakedLightState,
};
use super::{Renderer, renderer_light_slots::upload_promoted_static_weights};
use crate::lighting::cube_shadow::CUBE_COUNT;
use crate::lighting::spot_shadow::SHADOW_NEAR_CLIP;

/// What the first frame to draw an unpublished level would see, as well as it
/// is known now: that frame's light-slot inputs.
#[derive(Clone, Copy, Debug)]
pub struct HeldPromotionFacts<'a> {
    pub eye: Vec3,
    /// Bounds of every cell that frame's view may reach. Empty means every
    /// cell.
    pub reachable_cell_aabbs: &'a [(Vec3, Vec3)],
    /// World bounds of all that frame lights: players, movers, and what the
    /// level spawns.
    pub receivers: &'a [Aabb],
    /// By `AnimatedBakedLights` index, the brightest each light gets within a
    /// promotion of now. A missing entry reads dark.
    pub animated_window_brightness: &'a [f32],
    pub now_seconds: f64,
}

impl Renderer {
    /// Promote the baked lights of the unpublished `set` that its first drawn
    /// frame would, so its held frames compose the rows they reach. A light so
    /// promoted holds no slot and fills no depth layer: those are the running
    /// level's until `set` is published, and that frame seats it. Dynamic
    /// lights are left out, so that frame may still refuse one it needs the
    /// slot for. The published set ignores this.
    ///
    /// Runs beside a level in play: it allocates nothing once warm.
    pub fn predict_held_promotions(
        &mut self,
        set: LevelSetId,
        facts: &HeldPromotionFacts<'_>,
    ) -> Result<(), LevelSetMiss> {
        if self.active_level_set() == Some(set) {
            return Ok(());
        }
        let cube_capacity = match &self.full().cube_shadow_pool {
            Some(_) => CUBE_COUNT,
            None => 0,
        };
        let mut pick = std::mem::take(&mut self.full_mut().promotion_pick);
        let predicted = self.level_set_mut(set).map(|level| {
            level.predict_promotions(facts, cube_capacity, &mut pick);
        });
        self.full_mut().promotion_pick = pick;
        predicted?;
        let Self { queue, full, .. } = self;
        let levels = full.iter_mut().flat_map(|full| &mut full.resident_levels);
        if let Some(level) = levels.into_iter().find(|level| level.id == set)
            && level.follow_predicted_weights()
        {
            upload_promoted_static_weights(queue, level);
        }
        Ok(())
    }

    /// Whether the first frame to draw the unpublished `set` would be an
    /// ordinary one, as far as its promoted lights go: the rows their weights
    /// leave stale fit the share one frame composes. A set that streams no SH,
    /// or is gone, leaves none.
    pub fn held_promotions_composed(&self, set: LevelSetId) -> bool {
        self.level_set(set).ok().is_none_or(|level| {
            let streaming = level.sh_streaming.as_ref();
            streaming.is_none_or(|streaming| streaming.reweighed_rows_fit_a_swap())
        })
    }

    /// The selected static lights of `set` that are promoted at all, each by
    /// its place in the selection, with its weight and whether it holds a slot.
    #[cfg(feature = "test-seams")]
    pub fn promoted_static_lights(&self, set: LevelSetId) -> Vec<(usize, f32, bool)> {
        let states = self
            .level_set(set)
            .map_or(&[][..], |level| &level.promoted_static_states);
        let states = states.iter().enumerate();
        states
            .filter(|(_, state)| state.weight > 0.0)
            .map(|(at, state)| (at, state.weight, state.pool_kind.is_some()))
            .collect()
    }

    /// From here on, whether `set`'s lights leave more rows stale than a swap
    /// takes, whatever they do leave.
    #[cfg(feature = "test-seams")]
    pub fn set_held_lights_too_stale(&mut self, set: LevelSetId, too_stale: bool) {
        let level = self.level_set_mut(set).expect("a resident set");
        let streaming = level.sh_streaming.as_mut().expect("the set streams SH");
        streaming.set_too_stale_for_a_swap(too_stale);
    }

    /// `set` as if nothing had been predicted for it.
    #[cfg(feature = "test-seams")]
    pub fn forget_predicted_promotions(&mut self, set: LevelSetId) {
        if let Ok(level) = self.level_set_mut(set) {
            level.promoted_static_states.fill(Default::default());
            level.promoted_animated_states.fill(Default::default());
        }
    }
}

impl LevelResourceSet {
    fn predict_promotions(
        &mut self,
        facts: &HeldPromotionFacts<'_>,
        cube_capacity: usize,
        pick: &mut PromotionPick,
    ) {
        // A set that ran before keeps the slots it held then. They are gone.
        for state in self
            .promoted_static_states
            .iter_mut()
            .chain(&mut self.promoted_animated_states)
        {
            state.pool_kind = None;
        }
        let frame_dt = promotion_frame_dt(self.promotion_elapsed(facts.now_seconds), false);
        pick_promotions(
            &ShadowCandidates::of(self),
            &PromotionFacts {
                camera_position: facts.eye,
                camera_near_clip: SHADOW_NEAR_CLIP,
                reachable_cell_aabbs: facts.reachable_cell_aabbs,
                mirror_reach: &[],
                receivers: facts.receivers,
                dynamic_lights: false,
                effective_brightness: &[],
                animated_window_brightness: facts.animated_window_brightness,
                static_states: &self.promoted_static_states,
                animated_states: &self.promoted_animated_states,
                frame_dt,
                spot_capacity: self.shadow.tier.spot.slots,
                spot_promoted_cap: MAX_PROMOTED_SPOT,
                cube_capacity,
                cube_promoted_cap: MAX_PROMOTED_CUBE,
                held_mirror_only: &[],
                prior_spot: &[],
                prior_cube: &[],
            },
            pick,
        );
        advance_predicted_states(
            pick,
            &mut self.promoted_static_states,
            &mut self.promoted_animated_states,
            frame_dt,
        );
    }

    /// Bring what composes up to the predicted states. Whether a selected
    /// static light's weight moved.
    fn follow_predicted_weights(&mut self) -> bool {
        let mut moved = false;
        let states = self.promoted_static_states.iter();
        for (weight, state) in self.promoted_static_weights.iter_mut().zip(states) {
            moved |= *weight != state.weight;
            *weight = state.weight;
        }
        if let Some(streaming) = self.sh_streaming.as_mut() {
            streaming.observe_light_weights(
                &self.promoted_static_weights,
                &self.promoted_animated_states,
            );
        }
        moved
    }
}

/// Step every promotion by what `pick` chose. An animated light with nothing
/// to light resets at once, as in play.
pub(super) fn advance_predicted_states(
    pick: &PromotionPick,
    static_states: &mut [PromotedBakedLightState],
    animated_states: &mut [PromotedBakedLightState],
    frame_dt: f32,
) {
    let chosen = |candidate: usize| {
        let seated = |slots: &[u32]| {
            let slot = slots.get(candidate);
            slot.is_some_and(|&slot| slot != postretro_lighting::NO_SHADOW_SLOT)
        };
        (seated(&pick.spot) || seated(&pick.cube)).then(|| pick.eligible[candidate])
    };
    for (state, candidate) in static_states.iter_mut().zip(&pick.lookup.selected_static) {
        advance_unseated_state(state, candidate.and_then(chosen), frame_dt);
    }
    let animated = animated_states.iter_mut().zip(&pick.lookup.animated_baked);
    for (at, (state, candidate)) in animated.enumerate() {
        let lit =
            |&candidate: &usize| at < MAX_ANIMATED_BAKED_LIGHTS && pick.has_receiver[candidate];
        let chosen = candidate.filter(lit).and_then(chosen);
        advance_unseated_state(state, chosen, frame_dt);
    }
}

#[cfg(test)]
#[path = "promotion_prediction_tests.rs"]
mod tests;
