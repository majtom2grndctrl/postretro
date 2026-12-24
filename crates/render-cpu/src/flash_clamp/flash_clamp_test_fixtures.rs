// An independent WCAG flash counter the flash-clamp and emissive-volume tests
// judge presented series against, and what a ghost draws over a dense grid of
// albedos and backgrounds. `postretro-engine`'s model glow tests compile this file
// too, so it uses nothing of this crate.
// See: context/lib/testing_guide.md §4 · context/lib/rendering_pipeline.md §7.8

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
