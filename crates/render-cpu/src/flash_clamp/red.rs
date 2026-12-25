// The red-flash rule: a color's redness weighted by the strength it shows at,
// counted as flashes and desaturated over budget. Screen channels, volumes,
// models, following lights and ghosts share it, each on its own flash window.
// See: context/lib/rendering_pipeline.md §7.8 (Photosensitivity limiter), §7.9

use super::value::{
    RED_SATURATED, RED_SUPPRESSION_DEADBAND, RED_TRANSITION_THRESHOLD, Tracker,
    desaturation_to_redness, luminance, redness,
};

/// The reddest a refused swing's end shows: just short of saturated red.
const REFUSED_REDNESS: f32 = RED_SATURATED - 0.01;

/// One value's redness × strength, and the red transitions it makes: swings of
/// at least 0.2 with a saturated red at either end.
///
/// An end is the color the swing has reached, or the one at the extremum it is
/// measured from, however many frames lie between. So a return counts though its
/// color leaves saturated red long before the swing completes.
///
/// A held red counts as the color asked, not the paler one shown: it can only
/// make a later return count that need not have. A paled one shows no saturated
/// red, and counts as none.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Redness {
    tracker: Tracker,
    /// Whether the color at the tracker's extremum was saturated red.
    ext_saturated: bool,
    /// Whether the color at its furthest reach since was: the extremum of the
    /// swing back.
    peak_saturated: bool,
    /// Whether the swing from the extremum has counted. Each counts once.
    counted: bool,
    /// A saturated red would end a swing the window has no room for, so the
    /// color shows no redder than [`REFUSED_REDNESS`]: until the window has
    /// room, or the color asked is no longer saturated.
    paled: bool,
}

/// The swing a move to some redness × strength makes or carries on.
struct Swing {
    /// How far it has gone, up positive.
    excursion: f32,
    from_saturated: bool,
    counted: bool,
}

impl Swing {
    fn is_whole(&self) -> bool {
        self.excursion.abs() >= RED_TRANSITION_THRESHOLD
    }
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

    /// The swing presenting `red` would leave the tracker in.
    fn swing(&self, red: f32) -> Swing {
        let tracker = &self.tracker;
        let turns = tracker.reverses(red, RED_TRANSITION_THRESHOLD);
        Swing {
            excursion: tracker.excursion(red, RED_TRANSITION_THRESHOLD).0,
            from_saturated: if turns {
                self.peak_saturated
            } else {
                self.ext_saturated
            },
            counted: self.counted && !turns,
        }
    }

    /// The color `rgb` presents as at presented `strength`: itself, or over
    /// budget desaturated toward its own luminance to the redness allowed,
    /// solved exactly, so luminance is unchanged. `fits` is whether the window
    /// has room for a red onset.
    ///
    /// Over budget an onset holds its level, and a return from saturated red
    /// passes. A swing from a paler color, up or down, becomes a flash only by
    /// ending saturated, so its color pales instead ([`Self::paled`]).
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
        if fits {
            self.tracker.suppressing = false;
        }
        if fits || !saturated {
            self.paled = false;
        }

        let swing = self.swing(target);
        let onset = swing.excursion > 0.0;
        let mut counted = None;
        if (saturated || swing.from_saturated) && !swing.counted {
            if swing.is_whole() && (fits || (!onset && swing.from_saturated)) {
                counted = Some(onset);
            } else if onset && !fits && swing.excursion >= RED_SUPPRESSION_DEADBAND {
                self.tracker.suppressing = true;
            }
        }
        let mut red = if self.tracker.suppressing {
            target.min(self.tracker.out)
        } else {
            target
        };
        if saturated && counted.is_none() {
            let shown = self.swing(red);
            self.paled |= shown.is_whole() && !shown.from_saturated && !shown.counted;
        }
        if self.paled {
            red = red.min(REFUSED_REDNESS * strength);
        }
        self.present(red, saturated && !self.paled);
        self.counted |= counted.is_some();

        if red < target {
            // `red < target` means `strength > 0`.
            let d = desaturation_to_redness(rgb, (red / strength).clamp(0.0, 1.0));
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
            self.counted = false;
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
    ///
    /// Returns the transition this counted: a color `held` paled can still show
    /// saturated, where nothing could present it any paler.
    pub(super) fn keep_hold(&mut self, held: &Self, strength: f32, rgb: [f32; 3]) -> Option<bool> {
        let color_red = redness(rgb);
        let saturated = color_red >= RED_SATURATED;
        let shown = strength * color_red;
        // Otherwise only one of the two counted a transition: this one stands.
        if self.counted == held.counted && self.tracker.dir == held.tracker.dir {
            *self = *held;
            if shown < held.tracker.out {
                self.present(shown, saturated);
                self.tracker.out = held.tracker.out;
            }
        }
        let swing = self.swing(shown);
        if held.paled && saturated && swing.is_whole() && !swing.counted {
            self.counted = true;
            return Some(swing.excursion > 0.0);
        }
        None
    }

    /// The redness × strength last presented, or held.
    pub(super) fn presented(&self) -> f32 {
        self.tracker.out
    }
}

#[cfg(test)]
#[path = "red_tests.rs"]
mod tests;
