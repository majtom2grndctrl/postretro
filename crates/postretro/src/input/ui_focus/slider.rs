// Slider values: the step grid every device lands on, steps captured from nav
// intents, and the value under a pointer.
// See: context/lib/ui.md §4

use crate::input::ui_nav::NavIntent;
use postretro_ui::tree::NodeInteraction;

/// A focused slider's captured nav for one frame: the net signed steps and the
/// last captured direction, which arms its hold-to-repeat.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SliderCapture {
    pub steps: i32,
    pub held: NavIntent,
    min: f32,
    max: f32,
    step: f32,
}

impl SliderCapture {
    /// The value `steps` lands on from `current`, clamped to the slider's
    /// bounds without overshoot.
    #[cfg(test)]
    pub fn value_from(&self, current: f32) -> f32 {
        slider_value(current, self.steps, self.step, self.min, self.max)
    }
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
    if grid > high - step * 1e-4 || high - value < (value - grid).abs() {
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

/// Capture nav for a focused `slider`. Partitions
/// `nav_intents` into captured — removed in place — and uncaptured — retained
/// for the focus engine. Each captured directional intent is one step:
/// `nav.right`/`nav.up` increase, `nav.left`/`nav.down` decrease; any other
/// captured name is swallowed. Returns the net steps when they are non-zero. A
/// non-`Slider` interaction returns `None` and leaves `nav_intents` untouched.
/// The app applies the steps relative to the slot's value when the command
/// drain runs, so an external write on the same frame is never overwritten
/// by a value computed before it.
pub fn capture_slider_step(
    interaction: &NodeInteraction,
    nav_intents: &mut Vec<NavIntent>,
) -> Option<SliderCapture> {
    let NodeInteraction::Slider {
        min,
        max,
        step,
        captures_nav,
        ..
    } = interaction
    else {
        return None;
    };
    if captures_nav.is_empty() {
        return None;
    }

    let mut retained = Vec::with_capacity(nav_intents.len());
    let mut delta_steps = 0i32;
    let mut held = None;
    for &nav in nav_intents.iter() {
        if captures_nav.iter().any(|name| name == nav.wire_name()) {
            match nav {
                NavIntent::Right | NavIntent::Up => delta_steps += 1,
                NavIntent::Left | NavIntent::Down => delta_steps -= 1,
                _ => continue,
            }
            held = Some(nav);
        } else {
            retained.push(nav);
        }
    }
    *nav_intents = retained;

    if delta_steps == 0 {
        return None;
    }
    Some(SliderCapture {
        steps: delta_steps,
        held: held?,
        min: *min,
        max: *max,
        step: *step,
    })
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
