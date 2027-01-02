// Slider values: the step grid every device lands on, steps a focused slider
// captures from nav, and the value under a pointer.
// See: context/lib/ui.md §4

use crate::input::ui_nav::NavIntent;
use postretro_ui::tree::{FocusRect, FocusRectList, FocusRectOwner, NodeInteraction};

use super::UiFocusEngine;
use super::slider_drag::SliderSet;
use super::traversal::Dir;

/// A value change a tick produced for a slider's slot, for the app to route.
#[derive(Debug, Clone, PartialEq)]
pub enum SliderWrite {
    /// Signed steps from whatever the slot holds when they land.
    Step(SliderStep),
    /// The value a pointer drag put the slider at.
    Set(SliderSet),
}

impl SliderWrite {
    pub fn slot(&self) -> &str {
        match self {
            Self::Step(step) => &step.slot,
            Self::Set(set) => &set.slot,
        }
    }
}

/// Net signed steps for one slider, from a press or a held repeat. Relative, so
/// an external write on the same frame is never overwritten by a value computed
/// before it.
#[derive(Debug, Clone, PartialEq)]
pub struct SliderStep {
    /// The slider's own id, for diagnostics.
    pub id: String,
    pub slot: String,
    /// The tree that exported the slider.
    pub owner: Option<FocusRectOwner>,
    pub steps: i32,
    pub step: f32,
    pub min: f32,
    pub max: f32,
}

/// A nav press the focused slider captured. `held` is the direction that arms
/// hold-to-repeat; any other captured name is swallowed.
pub(super) struct CapturedNav {
    pub(super) held: Option<Dir>,
}

/// `value` on the slider's grid: `min` plus whole steps, with `max` reachable
/// when the range is not a whole number of steps. A non-positive `step` has no
/// grid, so the value only clamps.
pub fn snap_to_step(value: f64, step: f32, min: f32, max: f32) -> f32 {
    let (step, low, high) = (f64::from(step), f64::from(min), f64::from(max));
    // `max` then `min`, not `clamp`: an inverted range or a NaN never panics.
    let value = value.max(low).min(high);
    if step <= 0.0 {
        return value as f32;
    }
    let grid = low + ((value - low) / step).round() * step;
    // A last grid point one `f32` rounding short of `max` is `max`, or reaching it
    // would cost a press that shows no change.
    if grid > high - step.min(high - low) * 1e-4 || high - value < (value - grid).abs() {
        return max;
    }
    grid as f32
}

/// `current` moved by `steps` of `step`, on the slider's grid within
/// `[min, max]`.
pub fn slider_value(current: f32, steps: i32, step: f32, min: f32, max: f32) -> f32 {
    let moved = f64::from(current) + f64::from(step) * f64::from(steps);
    snap_to_step(moved, step, min, max)
}

/// The grid value under device-pixel `x` on `track` (`[x, y, w, h]`), which the
/// drawn thumb centres on. The track's first pixel is `min` and its last is
/// `max`; past either end the value stays there.
pub(super) fn track_value(track: [f32; 4], x: f64, min: f32, max: f32, step: f32) -> f32 {
    let span = f64::from(track[2] - 1.0).max(1.0);
    let fraction = ((x - f64::from(track[0])) / span).clamp(0.0, 1.0);
    let range = f64::from(max) - f64::from(min);
    snap_to_step(f64::from(min) + range * fraction, step, min, max)
}

impl UiFocusEngine {
    /// Offer `nav` to the focused node. A slider that lists it in `capturesNav`
    /// takes it: `nav.right`/`nav.up` step up, `nav.left`/`nav.down` step down.
    /// `None` leaves the press to focus.
    pub(super) fn capture_slider_nav(
        &self,
        key: &str,
        rects: &FocusRectList,
        nav: NavIntent,
        writes: &mut Vec<SliderWrite>,
    ) -> Option<CapturedNav> {
        let slider = self.focused_slider_capturing(key, rects, nav)?;
        let held = Dir::from_nav(nav);
        if let Some(dir) = held {
            push_step(slider, rects, step_sign(dir), writes);
        }
        Some(CapturedNav { held })
    }

    /// Step the focused slider for a held direction's repeat. False when the
    /// focused node does not capture it.
    pub(super) fn repeat_slider_step(
        &self,
        key: &str,
        rects: &FocusRectList,
        dir: Dir,
        multiplier: i32,
        writes: &mut Vec<SliderWrite>,
    ) -> bool {
        let Some(slider) = self.focused_slider_capturing(key, rects, dir.to_nav()) else {
            return false;
        };
        push_step(slider, rects, step_sign(dir) * multiplier, writes);
        true
    }

    fn focused_slider_capturing<'a>(
        &self,
        key: &str,
        rects: &'a FocusRectList,
        nav: NavIntent,
    ) -> Option<&'a FocusRect> {
        let focused = self.focused_id(key)?;
        let rect = rects.rects.iter().find(|r| r.id == focused)?;
        let Some(NodeInteraction::Slider { captures_nav, .. }) = &rect.interaction else {
            return None;
        };
        captures_nav
            .iter()
            .any(|name| name == nav.wire_name())
            .then_some(rect)
    }
}

fn step_sign(dir: Dir) -> i32 {
    match dir {
        Dir::Right | Dir::Up => 1,
        Dir::Left | Dir::Down => -1,
    }
}

/// Queue `steps` for `slider`, netting them into an unbroken run on its slot:
/// opposite presses in one tick cancel, whatever the value's distance from a
/// bound.
fn push_step(slider: &FocusRect, rects: &FocusRectList, steps: i32, writes: &mut Vec<SliderWrite>) {
    let Some(NodeInteraction::Slider {
        slot,
        min,
        max,
        step,
        ..
    }) = &slider.interaction
    else {
        return;
    };
    if let Some(SliderWrite::Step(last)) = writes.last_mut()
        && last.slot == *slot
        && (last.step, last.min, last.max) == (*step, *min, *max)
    {
        last.steps += steps;
        if last.steps == 0 {
            writes.pop();
        }
        return;
    }
    writes.push(SliderWrite::Step(SliderStep {
        id: slider.id.clone(),
        slot: slot.clone(),
        owner: rects.owner.clone(),
        steps,
        step: *step,
        min: *min,
        max: *max,
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_step_from_an_off_grid_value_lands_on_the_grid() {
        assert_eq!(slider_value(0.37, 1, 0.1, 0.0, 1.0), 0.5);
        assert_eq!(slider_value(0.37, -1, 0.1, 0.0, 1.0), 0.3);
    }

    #[test]
    fn an_uneven_range_reaches_max_and_steps_back_onto_the_grid() {
        // 0.0, 0.3, 0.6, 0.9, then max.
        assert_eq!(slider_value(0.9, 1, 0.3, 0.0, 1.0), 1.0);
        assert_eq!(snap_to_step(0.96, 0.3, 0.0, 1.0), 1.0, "max is nearer");
        let below = snap_to_step(0.94, 0.3, 0.0, 1.0);
        assert!((below - 0.9).abs() < 1e-6, "{below}");
        let back = slider_value(1.0, -1, 0.3, 0.0, 1.0);
        assert!((back - 0.6).abs() < 1e-6, "{back}");
        // The grid counts from `min`, not zero.
        assert_eq!(snap_to_step(1.7, 1.0, 0.5, 3.0), 1.5);
    }

    #[test]
    fn whole_steps_reach_max_exactly_whatever_the_step_rounds_to() {
        for tenths in 1..=30 {
            for count in 1..=40_i32 {
                let step = tenths as f32 / 10.0;
                let max = (tenths * count) as f32 / 10.0;
                let last = slider_value(0.0, count, step, 0.0, max);
                assert_eq!(last, max, "{count} steps of {step}");
            }
        }
    }

    #[test]
    fn the_track_ends_are_exactly_min_and_max_and_past_them_changes_nothing() {
        let track = [40.0, 8.0, 180.0, 8.0];
        for step in [0.0, 0.0005, 0.003] {
            let at = |x| track_value(track, x, 0.0005, 0.01, step);
            assert_eq!([at(40.0), at(-500.0)], [0.0005; 2], "step {step}");
            assert_eq!([at(219.0), at(5000.0)], [0.01; 2], "step {step}");
        }
    }

    #[test]
    fn a_slider_without_a_step_follows_the_pointer_unsnapped() {
        let value = track_value([0.0, 0.0, 101.0, 8.0], 37.0, 0.0, 1.0, 0.0);
        assert!((value - 0.37).abs() < 1e-6, "{value}");
    }
}
