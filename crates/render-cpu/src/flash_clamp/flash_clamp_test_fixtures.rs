// An independent WCAG flash counter the flash-clamp and emissive-volume tests
// judge presented series against, and what a ghost draws over a dense grid of
// albedos and backgrounds.
// See: context/lib/testing_guide.md §4 · context/lib/rendering_pipeline.md §7.8

use super::value::{RED_SATURATED, redness};
use crate::flash_limiter::{LimiterFrameInput, LimiterFrameUniform, pack_limiter_frame};

/// Count transitions of `series` (one value per frame at `dt`) in any one
/// second, WCAG-style, from the last extremum. A reversal ends an
/// excursion only once it reaches the 0.1 threshold itself.
pub(super) fn worst_transitions(series: &[f32], dt: f32) -> usize {
    let times: Vec<f32> = (0..series.len()).map(|n| n as f32 * dt).collect();
    most_in_any_second(&transition_times(series, &times))
}

/// How far a value worked back out of a presented strength and tint may round
/// from the one the clamp held. A swing that must also pass its threshold by a
/// hair can count a frame late, and so fall in one second with later ones, so
/// each count here is the lower of the strict one and the one allowing a hair.
const HAIR: f32 = 1e-5;

/// Frame times stretched by far less than a frame, so two transitions exactly a
/// second apart never round into one window.
fn times_past_ties(frames: usize, dt: f32) -> Vec<f32> {
    let dt = dt * (1.0 + 10.0 * HAIR);
    (0..frames).map(|n| n as f32 * dt).collect()
}

/// [`worst_transitions`] for a brightness worked back out of a presented
/// strength and tint. A held value rests just under a swing of 0.1, and one
/// falling from 1 at the rate cap lands on the 0.8 dark limit, so rounding can
/// tip either: allowing a [`HAIR`], a swing counts from that far past 0.1, and
/// the dark limit is tried that far to each side.
pub(crate) fn worst_shown_transitions(series: &[f32], dt: f32) -> usize {
    let times = times_past_ties(series.len(), dt);
    let worst = |threshold: f32, dark_limit: f32| {
        let dark = |from: usize, to: usize| series[from].min(series[to]) < dark_limit;
        most_in_any_second(&swing_times(series, &times, threshold, dark))
    };
    worst(0.1, 0.8)
        .min(worst(0.1 + HAIR, 0.8 - HAIR))
        .min(worst(0.1 + HAIR, 0.8 + HAIR))
}

/// [`worst_transitions`] for red flashes: `series` is redness × strength, and a
/// swing of 0.2 counts whatever its darker state.
pub(super) fn worst_red_transitions(series: &[f32], dt: f32) -> usize {
    let times: Vec<f32> = (0..series.len()).map(|n| n as f32 * dt).collect();
    most_in_any_second(&swing_times(series, &times, 0.2, |_, _| true))
}

/// [`worst_red_transitions`] counting only swings with a saturated red at either
/// end, as WCAG does. `saturated[n]` is whether frame `n` shows one.
pub(crate) fn worst_saturated_red_transitions(
    series: &[f32],
    saturated: &[bool],
    dt: f32,
) -> usize {
    let times = times_past_ties(series.len(), dt);
    let counts = |from: usize, to: usize| saturated[from] || saturated[to];
    let worst =
        |threshold: f32| most_in_any_second(&swing_times(series, &times, threshold, counts));
    worst(0.2).min(worst(0.2 + HAIR))
}

/// A strength by the seconds since a red slid in, and the frame.
type StrengthAfter = fn(f32, usize) -> f32;

/// What the strength does once a red has slid in over budget: it falls to the
/// level the red is held at, and goes on from there.
const AFTER_A_REFUSED_RED: [(&str, StrengthAfter); 5] = [
    ("settles", |_, _| 0.6),
    ("jitters", |_, n| [0.68, 0.72][n % 2]),
    ("jitters wider", |_, n| [0.66, 0.74][n % 2]),
    ("jitters by a hair", |_, n| [0.6999, 0.6975][n % 2]),
    ("fades out", |since, _| (1.0 - 2.0 * since).max(0.0)),
];

/// Spend the budget on three red flashes, slide a fourth red in and let its
/// strength fall ([`AFTER_A_REFUSED_RED`]): while the budget is spent no color
/// turns saturated red, and no second shows more than six transitions.
///
/// `start` gives a value with no history. Called with the frame and the
/// strength and color asked, it returns the strength and color it shows. Every
/// color has one luminance, so only the redness flashes.
pub(crate) fn assert_a_refused_red_stays_refused<P>(what: &str, start: impl Fn() -> P)
where
    P: FnMut(&LimiterFrameUniform, f32, [f32; 3]) -> (f32, [f32; 3]),
{
    const RED: [f32; 3] = [1.0, 0.0, 0.0];
    const GRAY: [f32; 3] = [0.2126; 3];
    const FLASH: f32 = 0.04;
    const SLIDE: f32 = 0.2;
    let worst = |shown: &[(f32, [f32; 3])], dt: f32| {
        let red: Vec<f32> = shown.iter().map(|&(s, rgb)| s * redness(rgb)).collect();
        let saturated: Vec<bool> = shown
            .iter()
            .map(|&(_, rgb)| redness(rgb) >= RED_SATURATED)
            .collect();
        worst_saturated_red_transitions(&red, &saturated, dt)
    };
    for fps in [30.0f32, 60.0, 144.0, 240.0] {
        for (name, after) in AFTER_A_REFUSED_RED {
            let what = format!("{what} {name} at {fps} fps");
            let elapsed_seconds = 1.0 / fps;
            let frame = pack_limiter_frame(LimiterFrameInput { elapsed_seconds }, true, false);
            let flash = (FLASH * fps).round() as usize;
            let mut present = start();
            let (mut asked, mut shown) = (Vec::new(), Vec::new());
            for n in 0..(1.5 * fps) as usize {
                let sliding = n.saturating_sub(7 * flash) as f32 / fps;
                let (strength, rgb) = if n < 7 * flash {
                    (1.0, [GRAY, RED][n / flash % 2])
                } else if sliding < SLIDE {
                    let mix = sliding / SLIDE;
                    let rgb = std::array::from_fn(|c| GRAY[c] + (RED[c] - GRAY[c]) * mix);
                    (1.0, rgb)
                } else {
                    let since = sliding - SLIDE;
                    (after(since, n).max(1.0 - 3.0 * since), RED)
                };
                asked.push((strength, rgb));
                // Nothing shows at no strength, whatever its color.
                shown.push(match present(&frame, strength, rgb) {
                    (0.0, _) => (0.0, [0.0; 3]),
                    lit => lit,
                });
                // Past a second the first flash leaves the window.
                if n >= 7 * flash && (n as f32) < fps {
                    let [from, to] = [n - 1, n].map(|n| redness(shown[n].1));
                    assert!(
                        to < RED_SATURATED || from >= RED_SATURATED,
                        "{what}, frame {n}: redness {from} to {to}"
                    );
                }
            }
            assert!(worst(&asked, elapsed_seconds) > 6, "{what}: it flashes");
            let shown = worst(&shown, elapsed_seconds);
            assert!(shown <= 6, "{what}: {shown} transitions");
        }
    }
}

/// Steps of the albedo and background grid a ghost's drawn value is counted
/// over: 0, 1/40, …, 1 on each axis. Denser than the clamp's own edge
/// samples, and off them, so a leak between samples shows.
const GRID_STEPS: usize = 40;

/// Every (albedo, background) of the grid.
fn grid() -> impl Iterator<Item = (f32, f32)> {
    let step = |k: usize| k as f32 / GRID_STEPS as f32;
    (0..=GRID_STEPS).flat_map(move |a| (0..=GRID_STEPS).map(move |b| (step(a), step(b))))
}

/// What a ghost draws, frame by frame, with `albedo` over `background`: at
/// presented (drawn) opacity o and drawn tint luminance L, B(1 − o) + a·o·L.
fn drawn_over(albedo: f32, background: f32, opacity: &[f32], tint_luminance: &[f32]) -> Vec<f32> {
    opacity
        .iter()
        .zip(tint_luminance)
        .map(|(level, luminance)| background * (1.0 - level) + albedo * level * luminance)
        .collect()
}

/// Count transitions of what a ghost draws in any one second with `albedo`
/// over `background`, one frame per `dt`.
pub(super) fn transitions_over(
    albedo: f32,
    background: f32,
    opacity: &[f32],
    tint_luminance: &[f32],
    dt: f32,
) -> usize {
    worst_transitions(&drawn_over(albedo, background, opacity, tint_luminance), dt)
}

/// The frames on which what a ghost draws with `albedo` over `background`
/// counts a transition, so an attack can show its crossing look presents.
pub(super) fn transition_frames_over(
    albedo: f32,
    background: f32,
    opacity: &[f32],
    tint_luminance: &[f32],
) -> Vec<usize> {
    let drawn = drawn_over(albedo, background, opacity, tint_luminance);
    let frames: Vec<f32> = (0..drawn.len()).map(|n| n as f32).collect();
    transition_times(&drawn, &frames)
        .into_iter()
        .map(|frame| frame as usize)
        .collect()
}

/// Count transitions of what a ghost draws in any one second at every albedo
/// and background of the grid, and return the most: the WCAG counter (a swing
/// of 0.1 with its darker state under 0.8) on the drawn value, one frame per
/// `dt`. `opacity` is what draws: the screen door's coverage when dithered.
pub(super) fn worst_transitions_over_any_background(
    opacity: &[f32],
    tint_luminance: &[f32],
    dt: f32,
) -> usize {
    let times: Vec<f32> = (0..opacity.len()).map(|n| n as f32 * dt).collect();
    worst_transitions_over_any_background_at(opacity, tint_luminance, &times)
}

/// [`worst_transitions_over_any_background`] for frames presented at `times`
/// (seconds, ascending), so hitches and skipped frames count as they elapsed.
pub(super) fn worst_transitions_over_any_background_at(
    opacity: &[f32],
    tint_luminance: &[f32],
    times: &[f32],
) -> usize {
    grid()
        .map(|(albedo, background)| {
            let drawn = drawn_over(albedo, background, opacity, tint_luminance);
            most_in_any_second(&transition_times(&drawn, times))
        })
        .max()
        .unwrap_or(0)
}

/// When each transition of `series` is counted, frame `n` presenting at
/// `times[n]`.
fn transition_times(series: &[f32], times: &[f32]) -> Vec<f32> {
    swing_times(series, times, 0.1, |from, to| {
        series[from].min(series[to]) < 0.8
    })
}

/// When each swing of `threshold` is counted: the first frame `to` it has come
/// that far from its extremum, frame `from`, and `counts(from, to)`.
fn swing_times(
    series: &[f32],
    times: &[f32],
    threshold: f32,
    counts: impl Fn(usize, usize) -> bool,
) -> Vec<f32> {
    let mut counted_at = Vec::new();
    let (mut ext, mut peak, mut dir, mut counted) = (0, 0, 0.0f32, false);
    for (n, &v) in series.iter().enumerate().skip(1) {
        let beyond = (v - series[peak]) * dir;
        if dir == 0.0 {
            if v != series[peak] {
                dir = (v - series[peak]).signum();
                peak = n;
            }
        } else if beyond > 0.0 {
            peak = n;
        } else if -beyond >= threshold {
            ext = peak;
            peak = n;
            dir = -dir;
            counted = false;
        }
        if !counted && (v - series[ext]).abs() >= threshold && counts(ext, n) {
            counted = true;
            counted_at.push(times[n]);
        }
    }
    counted_at
}

/// The most of `times` (ascending) inside any one second.
fn most_in_any_second(times: &[f32]) -> usize {
    (0..times.len())
        .map(|i| {
            times[i..]
                .iter()
                .take_while(|&&t| t < times[i] + 1.0)
                .count()
        })
        .max()
        .unwrap_or(0)
}
