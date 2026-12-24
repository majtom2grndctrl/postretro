// The red-flash rule: a color's redness weighted by the strength it shows at,
// counted as flashes and desaturated over budget. Screen channels, volumes,
// models, following lights and ghosts share it, each on its own flash window.
// See: context/lib/rendering_pipeline.md §7.8 (Photosensitivity limiter), §7.9

use super::value::{
    RED_SATURATED, RED_SUPPRESSION_DEADBAND, RED_TRANSITION_THRESHOLD, Tracker, decide,
    desaturation_to_redness, luminance, redness,
};

/// The reddest an onset refused partway shows: just short of saturated red.
const REFUSED_REDNESS: f32 = RED_SATURATED - 0.01;

/// One value's redness × strength, and the red transitions it makes: swings of
/// at least 0.2 with a saturated red at either end.
///
/// An end is the color the swing has reached, or the one at the extremum it is
/// measured from, however many frames lie between. So a return counts though its
/// color leaves saturated red long before the swing completes.
///
/// A held red counts as the color asked, not the paler one shown: it can only
/// make a later return count that need not have. One refused partway shows no
/// saturated red, and counts as none.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Redness {
    tracker: Tracker,
    /// Whether the color at the tracker's extremum was saturated red.
    ext_saturated: bool,
    /// Whether the color at its furthest reach since was: the extremum of the
    /// swing back.
    peak_saturated: bool,
}

impl Redness {
    /// Redness starting fresh against `rgb` shown at `strength`.
    pub(super) fn fresh(strength: f32, rgb: [f32; 3]) -> Self {
        let color_red = redness(rgb);
        let saturated = color_red >= RED_SATURATED;
        let mut red = Self {
            ext_saturated: saturated,
            peak_saturated: saturated,
            ..Self::default()
        };
        red.tracker.restart(strength * color_red);
        red
    }

    /// The color `rgb` presents as at presented `strength`: itself, or over
    /// budget desaturated toward its own luminance to the held redness, solved
    /// exactly, so luminance is unchanged. Returns always pass. `fits` is
    /// whether the window has room for a red onset.
    ///
    /// Also returns the transition this counted, for the caller's window:
    /// `true` for an onset, `false` for a return.
    pub(super) fn limit(
        &mut self,
        strength: f32,
        rgb: [f32; 3],
        fits: bool,
    ) -> ([f32; 3], Option<bool>) {
        let color_red = redness(rgb);
        let target = strength * color_red;
        let saturated = color_red >= RED_SATURATED;
        let from_saturated = if self.tracker.reverses(target, RED_TRANSITION_THRESHOLD) {
            self.peak_saturated
        } else {
            self.ext_saturated
        };
        let (red, counted) = decide(
            &mut self.tracker,
            fits,
            target,
            RED_TRANSITION_THRESHOLD,
            RED_SUPPRESSION_DEADBAND,
            saturated || from_saturated,
        );
        let holds = red < target;
        // An onset held partway, reached by colors short of saturated red. A
        // dimmer strength would show that level as a purer red, completing it.
        let (excursion, _) = self.tracker.excursion(red, RED_TRANSITION_THRESHOLD);
        let partway = holds && excursion >= RED_TRANSITION_THRESHOLD;
        self.present(red, saturated && !partway);
        if holds {
            // `red < target` means `strength > 0`.
            let most = if partway { REFUSED_REDNESS } else { 1.0 };
            let held = (red / strength).clamp(0.0, most);
            let d = desaturation_to_redness(rgb, held);
            let gray = luminance(rgb);
            (rgb.map(|channel| channel + (gray - channel) * d), counted)
        } else {
            (rgb, counted)
        }
    }

    /// Move the tracker to `red`, and the saturation of its ends with it.
    fn present(&mut self, red: f32, saturated: bool) {
        let tracker = &mut self.tracker;
        let beyond = (red - tracker.peak) * tracker.dir;
        if tracker.reverses(red, RED_TRANSITION_THRESHOLD) {
            self.ext_saturated = self.peak_saturated;
            self.peak_saturated = saturated;
            // A return with neither end saturated does not count. The onset
            // after it still must, though the last one counted was an onset too.
            if f32::from(tracker.last_sign) == tracker.dir {
                tracker.last_sign = 0;
            }
        } else if red == tracker.peak {
            // Two colors at one level: either makes it a saturated end.
            self.peak_saturated |= saturated;
            if tracker.dir == 0.0 {
                self.ext_saturated = self.peak_saturated;
            }
        } else if beyond > 0.0 || tracker.dir == 0.0 {
            self.peak_saturated = saturated;
        }
        tracker.present(red, RED_TRANSITION_THRESHOLD);
    }

    /// Hold at `held`'s level again, after this judged the same frame at a
    /// dimmer strength; see `ValueClamp::keep_red_hold`. `rgb` shows at
    /// `strength`.
    pub(super) fn keep_hold(&mut self, held: &Self, strength: f32, rgb: [f32; 3]) {
        if self.tracker.last_sign != held.tracker.last_sign {
            return;
        }
        *self = *held;
        let color_red = redness(rgb);
        let shown = strength * color_red;
        if shown < held.tracker.out {
            self.present(shown, color_red >= RED_SATURATED);
            self.tracker.out = held.tracker.out;
        }
    }

    /// The redness × strength last presented, or held.
    pub(super) fn presented(&self) -> f32 {
        self.tracker.out
    }
}

#[cfg(test)]
#[path = "red_tests.rs"]
mod tests;
