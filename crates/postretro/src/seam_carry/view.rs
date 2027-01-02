//! The local player's view past a seam: what it is part-way through belongs to
//! the pawn and weapons that stand in for the ones it watched, and the eye goes on
//! at the speed it went.

use glam::Vec3;
use postretro_foundation::SeamlessMapping;

use super::Heirs;
use crate::App;
use crate::frame_timing::InterpolableState;

impl App {
    /// How the level held beside this one lies past `seam`, by the landmark each
    /// has there.
    pub(crate) fn mapping_through(&self, seam: &str) -> Option<SeamlessMapping> {
        let here = &self.seam_stage;
        let here = here.landmark(here.index_by_name(seam)?)?;
        let there = &self.held_level()?.entry.seams;
        let there = there.landmark(there.index_by_name(seam)?)?;
        Some(SeamlessMapping::new(
            here.origin,
            here.yaw,
            there.origin,
            there.yaw,
        ))
    }

    /// Before the eye's last two ticks go: how far it went between them.
    pub(crate) fn put_eye_travel_by(&mut self, seam: &str) {
        let travel =
            self.frame_timing.current_state.position - self.frame_timing.previous_state.position;
        let mapping = self.mapping_through(seam);
        if let (Some(carry), Some(mapping)) = (self.swap_carry(), mapping) {
            carry.eye_travel = mapping.vector(travel);
        }
    }

    /// The camera stands where the player arrived by the seam. A frame that owes
    /// no whole tick draws the eye between its last two, so the one before lies
    /// `travel` behind, as it did.
    pub(crate) fn keep_eye_travelling(&mut self, travel: Vec3) {
        if travel.is_finite() && travel != Vec3::ZERO {
            let eye = self.frame_timing.current_state.position;
            self.frame_timing.previous_state = InterpolableState::new(eye - travel);
        }
    }

    /// Everything that names the pawn or a weapon it watches, by who stands in
    /// for them. With nobody, each starts over.
    pub(super) fn pass_view_to(&mut self, heirs: &Heirs) {
        self.view_feel_followed_pawn = heirs.passed(self.view_feel_followed_pawn);
        let presentation = &mut self.presentation;
        presentation.viewmodel_motion.pass_to(heirs);
        presentation.weapon_actions.pass_to(heirs);
        presentation.model_glow.pass_to(heirs);
        presentation.status_presentation.pass_to(heirs);
    }
}
