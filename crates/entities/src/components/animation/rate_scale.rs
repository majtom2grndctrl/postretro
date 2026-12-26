// The scale an NPC's `wield` state plays at, over the state's own playback rate.
// See: context/lib/entity_model.md §Components (Weapon speed)

use postretro_foundation::WEAPON_SPEED_RANGE;
use postretro_foundation::defense::clamp_parameter;

use super::MeshAnimation;
use crate::components::weapon_speed::NEUTRAL_WEAPON_SPEED;

/// Hold a rate scale to the range a wielder's `weaponSpeed` accepts. A scale can
/// arrive off the wire, so a non-finite one plays the state at its own rate.
#[must_use]
pub fn clamp_rate_scale(scale: f32) -> f32 {
    clamp_parameter(scale, WEAPON_SPEED_RANGE).unwrap_or(NEUTRAL_WEAPON_SPEED)
}

impl MeshAnimation {
    /// The rate the current state's clip advances at: its own rate, stride rule
    /// included, times [`Self::rate_scale`]. The samplers and an enemy's clip
    /// clock all read this one product, so a drawn mark and the event it times
    /// fall together.
    pub fn drawn_rate(&self) -> f32 {
        self.rate * self.rate_scale
    }

    /// Whether [`Self::set_rate_scale`] would change anything, so a caller
    /// clones and writes the component only on a change.
    pub fn rate_scale_needs_update(&self, scale: f32) -> bool {
        clamp_rate_scale(scale) != self.rate_scale
    }

    /// Play the current state at `scale` times its own rate from `now` on, the
    /// animation clock its samplers use. Clip time stays continuous and the clip
    /// never restarts. Entering another state resets the scale to 1, so a caller
    /// sets it after the switch.
    pub fn set_rate_scale(&mut self, scale: f32, now: f64) {
        if self.rate_scale_needs_update(scale) {
            self.rebase_at(now);
            self.rate_scale = clamp_rate_scale(scale);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::components::animation::test_support::{spawn_animated, two_state_animation};
    use crate::components::animation::{
        PlaybackRateTarget, resolve_pending_animation_stamps, switch_animation_state,
    };
    use crate::components::mesh::MeshComponent;
    use crate::registry::EntityRegistry;

    const EPSILON: f64 = 1.0e-6;

    fn running() -> MeshAnimation {
        let mut animation = two_state_animation();
        animation.entered_at = Some(0.0);
        animation.rebase_time = Some(0.0);
        animation
    }

    #[test]
    fn rate_scale_multiplies_the_states_own_rate_without_a_phase_jump() {
        for (target, own) in [
            (PlaybackRateTarget::Fixed(2.5), 2.5),
            (
                PlaybackRateTarget::Stride {
                    raw_ratio: 9.0,
                    max_rate: 1.5,
                },
                1.5,
            ),
        ] {
            let mut animation = running();
            animation.apply_playback_rate_target(target, 0.0);
            animation.set_rate_scale(4.0, 1.0);
            assert!((animation.scaled_elapsed(1.0) - own).abs() < EPSILON);
            assert!((animation.scaled_elapsed(2.0) - own * 5.0).abs() < EPSILON);
            assert!(
                !animation.playback_rate_target_needs_update(target),
                "the state's own rate is not read as already scaled"
            );
            // A rate that changes under the scale stays continuous too.
            animation.apply_playback_rate_target(PlaybackRateTarget::Fixed(1.0), 2.0);
            assert!((animation.scaled_elapsed(3.0) - (own * 5.0 + 4.0)).abs() < EPSILON);
            animation.set_rate_scale(1.0, 3.0);
            assert!((animation.scaled_elapsed(4.0) - (own * 5.0 + 5.0)).abs() < EPSILON);
        }
    }

    #[test]
    fn a_state_switch_drops_the_rate_scale_and_fades_out_at_the_scaled_rate() {
        let mut registry = EntityRegistry::new();
        let id = spawn_animated(&mut registry);
        resolve_pending_animation_stamps(&mut registry, 0.0);
        let mut mesh = registry.get_component::<MeshComponent>(id).unwrap().clone();
        let animation = mesh.animation.as_mut().unwrap();
        animation.update_playback_rate(0.5, 0.0);
        animation.set_rate_scale(4.0, 1.0);
        registry.set_component(id, mesh).unwrap();

        switch_animation_state(&mut registry, id, "attack");

        let mesh = registry.get_component::<MeshComponent>(id).unwrap();
        let animation = mesh.animation.as_ref().unwrap();
        assert_eq!(animation.rate_scale, 1.0);
        assert!((animation.previous_scaled_elapsed(1.0) - 0.5).abs() < EPSILON);
        assert!((animation.previous_scaled_elapsed(2.0) - 2.5).abs() < EPSILON);
    }

    #[test]
    fn a_rate_scale_of_one_leaves_every_sampled_time_bit_equal() {
        let mut animation = running();
        animation.update_playback_rate(0.7, 0.3);
        let before = animation.clone();
        animation.set_rate_scale(1.0, 1.1);
        assert_eq!(animation, before, "an unchanged scale rebases nothing");
        assert_eq!(animation.drawn_rate().to_bits(), animation.rate.to_bits());
        let elapsed = 0.3 + (2.9 - 0.3) * f64::from(0.7_f32);
        assert_eq!(animation.scaled_elapsed(2.9).to_bits(), elapsed.to_bits());
    }

    #[test]
    fn a_rate_scale_is_held_to_the_weapon_speed_range() {
        let (min, max) = WEAPON_SPEED_RANGE;
        for (raw, held) in [
            (min, min),
            (max, max),
            (0.0, min),
            (-3.0, min),
            (1.0e9, max),
            (f32::NAN, 1.0),
            (f32::INFINITY, 1.0),
            (f32::NEG_INFINITY, 1.0),
        ] {
            assert_eq!(clamp_rate_scale(raw), held, "{raw}");
            let mut animation = running();
            animation.set_rate_scale(raw, 1.0);
            assert_eq!(animation.rate_scale, held, "{raw}");
            assert!(!animation.rate_scale_needs_update(raw), "{raw}");
        }
    }
}
