// The red-flash rule on one value's clamp: which swings count, over however many
// frames, and what a refused onset shows.
// See: context/lib/rendering_pipeline.md §7.8 (Photosensitivity limiter)

use super::super::flash_clamp_test_fixtures::worst_saturated_red_transitions;
use super::super::value::ValueClamp;
use super::*;
use crate::flash_limiter::{LimiterFrameInput, LimiterFrameUniform, pack_limiter_frame};

const RED: [f32; 3] = [1.0, 0.0, 0.0];
/// Saturated red by less than a swing: sliding away from it, the color is no
/// longer saturated by the time the swing completes.
const CRIMSON: [f32; 3] = [0.85, 0.075, 0.075];
/// Redder than any swing's threshold, and short of saturated red.
const BRICK: [f32; 3] = [0.7, 0.15, 0.15];

fn on(fps: f32) -> LimiterFrameUniform {
    let elapsed_seconds = 1.0 / fps;
    pack_limiter_frame(LimiterFrameInput { elapsed_seconds }, true, false)
}

/// `rgb` mixed toward the grey of its own luminance, sliding 0 → 1 → 0 at `hz`:
/// only the redness swings.
fn slide(rgb: [f32; 3], hz: f32, t: f32) -> [f32; 3] {
    let mix = 0.5 + 0.5 * (t * hz * std::f32::consts::TAU).cos();
    let gray = luminance(rgb);
    rgb.map(|channel| channel + (gray - channel) * mix)
}

/// Two seconds of `asked(t)` at strength 1, limited.
fn limited(fps: f32, asked: impl Fn(f32) -> [f32; 3]) -> Vec<[f32; 3]> {
    let mut clamp = ValueClamp::fresh(1.0, asked(0.0));
    (0..(2.0 * fps) as usize)
        .map(|n| {
            let (strength, rgb) = clamp.limit(1.0, asked(n as f32 / fps), &on(fps));
            assert_eq!(strength, 1.0, "only the red is limited");
            rgb
        })
        .collect()
}

fn worst(colors: &[[f32; 3]], fps: f32) -> usize {
    let red: Vec<f32> = colors.iter().map(|&rgb| redness(rgb)).collect();
    let saturated: Vec<bool> = red.iter().map(|&red| red >= RED_SATURATED).collect();
    worst_saturated_red_transitions(&red, &saturated, 1.0 / fps)
}

// Regression: the rule remembered one frame's color, so a return that left
// saturated red before it had swung far enough went uncounted, and up to ten red
// flashes a second presented.
#[test]
fn a_red_swing_counts_however_many_frames_it_takes() {
    for fps in [30.0f32, 60.0, 240.0] {
        for (rgb, hz) in [RED, CRIMSON]
            .into_iter()
            .flat_map(|rgb| [4.0, 5.0, 7.0].map(|hz| (rgb, hz)))
        {
            let asked = |t: f32| slide(rgb, hz, t);
            let raw: Vec<_> = (0..(2.0 * fps) as usize)
                .map(|n| asked(n as f32 / fps))
                .collect();
            assert!(worst(&raw, fps) > 6, "{fps} fps, {hz} Hz flashes");
            let shown = worst(&limited(fps, asked), fps);
            assert!(shown <= 6, "{fps} fps, {hz} Hz: {shown} transitions");
        }
    }
}

// Beside it: neither end is saturated, so nothing counts and nothing changes. Nor
// does a red swing inside the budget.
#[test]
fn a_swing_with_no_saturated_end_or_inside_the_budget_passes_unchanged() {
    assert!((RED_TRANSITION_THRESHOLD..RED_SATURATED).contains(&redness(BRICK)));
    for fps in [30.0f32, 60.0, 240.0] {
        for (rgb, hz) in [(BRICK, 5.0), (BRICK, 7.0), (RED, 2.5), (RED, 0.5)] {
            for (n, shown) in limited(fps, |t| slide(rgb, hz, t)).into_iter().enumerate() {
                assert_eq!(
                    shown,
                    slide(rgb, hz, n as f32 / fps),
                    "{fps} fps, {hz} Hz, {rgb:?}, frame {n}"
                );
            }
        }
    }
}

// Regression: an onset refused partway up rested at a level reached by colors
// short of saturated red. When the strength then fell, that level took a purer
// red, and the refused flash showed after all.
#[test]
fn an_onset_refused_partway_never_shows_as_saturated_red() {
    /// Just short of saturated red.
    const NEARLY: [f32; 3] = [0.78, 0.11, 0.11];
    let fps = 60.0;
    let partway = |clamp: &mut ValueClamp| {
        [(1.0, NEARLY), (1.0, RED), (0.95, RED), (0.9, RED)]
            .map(|(strength, rgb)| clamp.limit(strength, rgb, &on(fps)).1)[3]
    };
    let gray = [luminance(RED); 3];

    let mut fresh = ValueClamp::fresh(1.0, gray);
    assert_eq!(partway(&mut fresh), RED, "an onset the budget admits");

    let mut spent = ValueClamp::fresh(1.0, gray);
    for _ in 0..3 {
        spent.limit(1.0, RED, &on(fps));
        spent.limit(1.0, gray, &on(fps));
    }
    let held = redness(partway(&mut spent));
    assert!(
        (0.5..RED_SATURATED).contains(&held),
        "the refused onset shows redness {held}"
    );
}

// The ends a swing is judged by: the color at the extremum it left, however long
// ago, and either of two colors that reached one level.
#[test]
fn a_swing_counts_by_the_color_at_either_end() {
    let counted = |frames: &[(f32, [f32; 3])]| -> Vec<bool> {
        let mut red = Redness::fresh(0.0, BRICK);
        frames
            .iter()
            .filter_map(|&(strength, rgb)| red.limit(strength, rgb, true).1)
            .collect()
    };
    let level = redness(BRICK) / redness(RED);
    assert_eq!(level * redness(RED), redness(BRICK));
    assert!(counted(&[(1.0, BRICK), (0.0, BRICK)]).is_empty());
    // One level, reached by a saturated red and by a paler color, either first.
    for reached in [[(level, RED), (1.0, BRICK)], [(1.0, BRICK), (level, RED)]] {
        let frames = [reached[0], reached[1], (0.4, BRICK), (0.0, BRICK)];
        assert_eq!(counted(&frames), [true, false], "{reached:?}");
    }
    // A paler color takes the peak, so the return does not count. The next red
    // onset still does.
    let frames = [(0.5, RED), (1.0, BRICK), (0.0, BRICK), (1.0, RED)];
    assert_eq!(counted(&frames), [true, true]);
}
