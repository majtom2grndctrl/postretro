// A red refused over budget, whose strength then falls: the attack every clamp
// that limits a tint is put through.
// See: context/lib/testing_guide.md §4 · context/lib/rendering_pipeline.md §7.8

use super::flash_clamp_test_fixtures::worst_saturated_red_transitions;
use super::value::{RED_SATURATED, redness};
use crate::flash_limiter::{LimiterFrameInput, LimiterFrameUniform, pack_limiter_frame};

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
