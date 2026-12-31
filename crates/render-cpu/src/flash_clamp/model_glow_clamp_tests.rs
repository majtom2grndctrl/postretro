// Model glows through the flash limiter: strobes, slow glows, bypasses, frames
// that never present, and how long an instance's history lasts.
// See: context/lib/rendering_pipeline.md §7.8 (Photosensitivity limiter)

use super::super::flash_clamp_test_fixtures::{
    worst_red_transitions, worst_saturated_red_transitions, worst_shown_transitions,
    worst_transitions,
};
use super::super::refused_red_test_fixtures::assert_a_refused_red_stays_refused;
use super::super::value::{INTENSITY_RATE_PER_SECOND, RED_SATURATED, luminance, redness};
use super::*;
use crate::flash_limiter::{LimiterFrameInput, pack_limiter_frame};
use crate::model_glow::MAX_GLOW_STRENGTH;

/// A generation-checked identity: slot and generation.
type Key = (u32, u32);

const NPC: Key = (3, 1);
const WHITE: [f32; 3] = [1.0; 3];
/// A mean glow with almost no green, so a red held under it cannot desaturate
/// without dimming.
const MAGENTA: [f32; 3] = [0.6, 0.05, 1.0];
const RED: [f32; 3] = [1.0, 0.1, 0.1];
const DT: f32 = 1.0 / 60.0;

fn frame(dt: f32, enabled: bool) -> LimiterFrameUniform {
    pack_limiter_frame(
        LimiterFrameInput {
            elapsed_seconds: dt,
        },
        enabled,
        false,
    )
}

fn white(strength: f32) -> GlowLevel {
    GlowLevel {
        strength,
        color: WHITE,
    }
}

/// A white-glowing model whose material strength is `strength`.
fn source(strength: f32) -> EmissiveFlashSource {
    EmissiveFlashSource::new(strength, WHITE)
}

/// A model as its shader draws it: a material strength and a mean glow colour.
#[derive(Clone, Copy, Debug)]
struct Lamp {
    strength: f32,
    mean: [f32; 3],
}

impl Lamp {
    fn source(self) -> EmissiveFlashSource {
        EmissiveFlashSource::new(self.strength, self.mean)
    }

    /// The colour shown under `strength` and `tint`.
    fn surface(self, strength: f32, tint: [f32; 3]) -> [f32; 3] {
        std::array::from_fn(|c| strength * self.strength * self.mean[c] * tint[c])
    }

    /// What an unlimited `asked` shows, in the clamp's units.
    fn shows(self, asked: GlowLevel) -> f32 {
        luminance(self.surface(asked.strength, asked.color)).min(1.0)
    }

    fn presents(self, glow: PresentedGlow) -> f32 {
        luminance(self.surface(glow.strength(), glow.color())).min(1.0)
    }

    /// The redness this shows under `tint` at any strength.
    fn redness(self, tint: [f32; 3]) -> f32 {
        redness(std::array::from_fn(|c| self.mean[c] * tint[c]))
    }
}

/// The SDK's flicker shape between `low` and 1, `rate` times a second.
fn flicker(low: f32, rate: f32, t: f32) -> f32 {
    const PATTERN: [f32; 8] = [0.95, 0.40, 1.00, 0.72, 0.15, 0.88, 0.30, 0.65];
    let at = (t * rate).fract() * 7.0;
    let (from, to) = (PATTERN[at as usize], PATTERN[(at as usize + 1).min(7)]);
    low + (1.0 - low) * (from + (to - from) * at.fract())
}

fn swing(series: &[f32]) -> f32 {
    series.iter().copied().fold(f32::MIN, f32::max)
        - series.iter().copied().fold(f32::MAX, f32::min)
}

/// One frame of a single instance whose glow a light follows, settled as
/// presented.
fn step_followed(
    clamp: &mut ModelGlowClamp<Key>,
    frame: &LimiterFrameUniform,
    source: EmissiveFlashSource,
    asked: Option<GlowLevel>,
    brightest: f32,
) -> Option<PresentedGlow> {
    clamp.begin_frame(Some(frame));
    let presented = asked.map(|asked| clamp.present_followed(NPC, source, asked, brightest));
    clamp.end_frame();
    clamp.finish_presentation(true);
    presented
}

/// 0 ↔ 1 at `hz`, starting dark.
fn square(hz: f32, t: f32) -> f32 {
    if (t * hz).fract() >= 0.5 { 1.0 } else { 0.0 }
}

/// One frame of a single instance, settled as presented.
fn step(
    clamp: &mut ModelGlowClamp<Key>,
    frame: Option<&LimiterFrameUniform>,
    source: EmissiveFlashSource,
    asked: Option<GlowLevel>,
) -> Option<PresentedGlow> {
    clamp.begin_frame(frame);
    let presented = asked.map(|asked| clamp.present(NPC, source, asked));
    clamp.end_frame();
    clamp.finish_presentation(true);
    presented
}

/// What a white model of material strength `strength` shows under each glow,
/// in the clamp's units: anything past 1 reads white.
fn shown(strength: f32, glow: f32) -> f32 {
    (strength * glow).min(1.0)
}

// The material is judged by what it shows, so one far past white is held as
// tightly as one that just reaches it.
#[test]
fn a_full_swing_flicker_presents_at_most_three_flashes_in_any_second() {
    for fps in [30.0f32, 60.0, 240.0] {
        for (material, hz) in [(1.0, 6.0), (1.0, 10.0), (17.0, 6.0), (17.0, 10.0)] {
            let dt = 1.0 / fps;
            let mut clamp = ModelGlowClamp::default();
            let raw: Vec<f32> = (0..(4.0 * fps) as usize)
                .map(|n| square(hz, n as f32 * dt))
                .collect();
            let limited: Vec<f32> = raw
                .iter()
                .map(|&asked| {
                    let glow = step(
                        &mut clamp,
                        Some(&frame(dt, true)),
                        source(material),
                        Some(white(asked)),
                    );
                    shown(material, glow.unwrap().strength())
                })
                .collect();
            let what = format!("{fps} fps, strength {material}, {hz} Hz");
            assert!(worst_transitions(&raw, dt) > 6, "{what}: it flashes");
            let worst = worst_transitions(&limited, dt);
            assert!((4..=6).contains(&worst), "{what}: {worst} transitions");
            for pair in limited.windows(2) {
                assert!(
                    (pair[1] - pair[0]).abs() <= INTENSITY_RATE_PER_SECOND * dt + 1e-5,
                    "{what}: {pair:?}"
                );
            }
        }
    }
}

// The SDK's flicker shape between unequal bounds, tinted, as an author writes
// it, counted on what shows: the mean glow colour through the tint.
//
// Regression: the tint was left out of the judged strength, so a dim tint, or
// one unlike the glow it tints, read as saturated white throughout while the
// screen strobed.
#[test]
fn a_tinted_uneven_flicker_presents_at_most_three_flashes_in_any_second() {
    let lamp = |strength, mean| Lamp { strength, mean };
    let cases = [
        (
            "orange",
            lamp(3.0, [1.0, 0.4, 0.05]),
            [1.0, 0.8, 0.6],
            0.0,
            6.0,
        ),
        ("dimmed white", lamp(3.0, WHITE), [0.3; 3], 0.34, 2.0),
        (
            "red on cyan",
            lamp(8.0, [0.05, 0.9, 1.0]),
            [1.0, 0.1, 0.1],
            0.34,
            2.0,
        ),
    ];
    for (name, lamp, color, low, rate) in cases {
        for fps in [30.0f32, 60.0, 240.0] {
            let dt = 1.0 / fps;
            let mut clamp = ModelGlowClamp::default();
            let (raw, limited): (Vec<f32>, Vec<f32>) = (0..(4.0 * fps) as usize)
                .map(|n| {
                    let asked = GlowLevel {
                        strength: flicker(low, rate, n as f32 * dt),
                        color,
                    };
                    let on = frame(dt, true);
                    let glow = step(&mut clamp, Some(&on), lamp.source(), Some(asked)).unwrap();
                    (lamp.shows(asked), lamp.presents(glow))
                })
                .unzip();
            let what = format!("{name}, {fps} fps");
            assert!(worst_transitions(&raw, dt) > 6, "{what}: it flashes");
            let worst = worst_shown_transitions(&limited, dt);
            assert!(worst <= 6, "{what}: {worst} transitions");
            assert!(swing(&limited) > 0.2, "{what}: it still moves");
        }
    }
}

// Heat, charge and cell move the tint every frame, and an animation state swaps
// it. Neither resets the count, and a tint that darkens never multiplies the
// strength past what was asked or last shown.
#[test]
fn a_changing_tint_neither_resets_the_count_nor_blows_the_glow_out() {
    const TINTS: [[f32; 3]; 7] = [
        WHITE,
        [0.3; 3],
        [0.0; 3],
        [0.02, 0.05, 1.0],
        [0.002; 3],
        [1e-20; 3],
        RED,
    ];
    let lerp = |from: [f32; 3], to: [f32; 3], t: f32| -> [f32; 3] {
        std::array::from_fn(|c| from[c] * (1.0 - t) + to[c] * t)
    };
    for (strength, mean, followed) in [1.0, 17.0].into_iter().flat_map(|strength| {
        [WHITE, MAGENTA]
            .into_iter()
            .flat_map(move |mean| [(strength, mean, false), (strength, mean, true)])
    }) {
        let lamp = Lamp { strength, mean };
        for (from, to) in (0..TINTS.len()).flat_map(|a| (0..a).map(move |b| (TINTS[a], TINTS[b]))) {
            for (hz, swapped) in [(1.3, false), (5.0, false), (5.0, true)] {
                let mut clamp = ModelGlowClamp::default();
                let (mut body, mut light, mut last) = (vec![], vec![], None);
                for n in 0..180 {
                    let t = n as f32 * DT;
                    let mix = match swapped {
                        true => square(hz, t),
                        false => 0.5 + 0.5 * (t * hz * std::f32::consts::TAU).sin(),
                    };
                    let asked = GlowLevel {
                        strength: 0.4 + 0.6 * square(7.0, t),
                        color: lerp(from, to, mix),
                    };
                    let on = frame(DT, true);
                    let glow = if followed {
                        step_followed(&mut clamp, &on, lamp.source(), Some(asked), 1.0)
                    } else {
                        step(&mut clamp, Some(&on), lamp.source(), Some(asked))
                    }
                    .unwrap();
                    let what = format!("{lamp:?}, {from:?} to {to:?}, frame {n}");
                    assert!(
                        glow.strength() <= asked.strength.max(last.unwrap_or(0.0)),
                        "{what}: {glow:?} for {asked:?} after {last:?}"
                    );
                    assert!(
                        glow.color().iter().all(|c| (0.0..=1.0).contains(c)),
                        "{what}: {glow:?}"
                    );
                    last = Some(glow.strength());
                    body.push(lamp.presents(glow));
                    light.push(glow.strength());
                }
                let what = format!("{lamp:?}, {from:?} to {to:?}, {hz} Hz, swapped {swapped}");
                let worst = worst_shown_transitions(&body, DT);
                assert!(worst <= 6, "{what}: body {worst}");
                if followed {
                    let worst = worst_shown_transitions(&light, DT);
                    assert!(worst <= 6, "{what}: light {worst}");
                }
            }
        }
    }
}

// A held bright glow whose tint darkens in one frame shows that tint as asked:
// holding the old brightness would take 100 times the strength. Brightening
// again is a rise like any other.
#[test]
fn a_tint_that_darkens_shows_at_once_and_one_that_brightens_rises_at_the_rate_cap() {
    let on = frame(DT, true);
    let lamp = Lamp {
        strength: 1.0,
        mean: WHITE,
    };
    for dark in [[0.01; 3], [0.0; 3]] {
        let mut clamp = ModelGlowClamp::default();
        let mut show = |color| {
            let asked = GlowLevel {
                strength: 1.0,
                color,
            };
            step(&mut clamp, Some(&on), lamp.source(), Some(asked)).unwrap()
        };
        for color in [WHITE, WHITE, dark, dark] {
            let asked = GlowLevel {
                strength: 1.0,
                color,
            };
            assert_eq!(show(color), PresentedGlow::limited(asked));
        }
        let mut before = lamp.shows(GlowLevel {
            strength: 1.0,
            color: dark,
        });
        for n in 0..5 {
            let now = lamp.presents(show(WHITE));
            let rate = INTENSITY_RATE_PER_SECOND * DT;
            assert!((now - before - rate).abs() < 1e-5, "{n}: {before} to {now}");
            before = now;
        }
    }
}

// A red tint's onsets share the budget, and one past it desaturates.
#[test]
fn a_red_strobe_presents_at_most_three_red_flashes_in_any_second() {
    for (mean, fps) in [WHITE, MAGENTA]
        .into_iter()
        .flat_map(|mean| [(mean, 30.0f32), (mean, 60.0), (mean, 240.0)])
    {
        let dt = 1.0 / fps;
        let lamp = Lamp {
            strength: 6.0,
            mean,
        };
        let mut clamp = ModelGlowClamp::default();
        let (mut raw, mut red, mut shown, mut desaturated) = (vec![], vec![], vec![], 0);
        for n in 0..(4.0 * fps) as usize {
            let asked = GlowLevel {
                strength: square(6.0, n as f32 * dt),
                color: [1.0, 0.05, 0.02],
            };
            let on = frame(dt, true);
            let glow = step(&mut clamp, Some(&on), lamp.source(), Some(asked)).unwrap();
            let (asked_red, shown_red) = (lamp.redness(asked.color), lamp.redness(glow.color()));
            raw.push(lamp.shows(asked) * asked_red);
            red.push(lamp.presents(glow) * shown_red);
            shown.push(lamp.presents(glow));
            desaturated += usize::from(shown_red < asked_red - 0.1);
        }
        let what = format!("{mean:?}, {fps} fps");
        assert!(worst_red_transitions(&raw, dt) > 6, "{what}: it flashes");
        let worst = worst_red_transitions(&red, dt);
        assert!((1..=6).contains(&worst), "{what}: {worst} red");
        let worst = worst_shown_transitions(&shown, dt);
        assert!(worst <= 6, "{what}: {worst} transitions");
        assert!(desaturated > 0, "{what}: an onset is held");
    }
}

// Regression: a held red desaturates at unchanged luminance, which a coloured
// glow cannot show, so it dimmed. The clamp recorded no dip, and a red tint
// alternating with a white one of the same brightness strobed.
//
// The dip counts, and the hold rests where it lands. Desaturating from the
// dimmed level each frame would sink it to black, sooner at a higher rate.
#[test]
fn a_held_red_on_a_coloured_glow_never_strobes() {
    let lamp = Lamp {
        strength: 3.0,
        mean: MAGENTA,
    };
    let red = GlowLevel {
        strength: 1.0,
        color: RED,
    };
    for (other, followed) in [(0.6, false), (1.0, false), (0.6, true), (1.0, true)] {
        for fps in [60usize, 240] {
            let dt = 1.0 / fps as f32;
            let on = frame(dt, true);
            let mut clamp = ModelGlowClamp::default();
            let (mut body, mut light) = (vec![], vec![]);
            for n in 0..4 * fps {
                let asked = match (n / (fps / 12)) % 2 {
                    0 => white(other),
                    _ => red,
                };
                let glow = if followed {
                    step_followed(&mut clamp, &on, lamp.source(), Some(asked), 1.0)
                } else {
                    step(&mut clamp, Some(&on), lamp.source(), Some(asked))
                }
                .unwrap();
                body.push(lamp.presents(glow));
                light.push(glow.strength());
            }
            let what = format!("white at {other}, followed {followed}, {fps} fps");
            let worst = worst_shown_transitions(&body, dt);
            assert!(worst <= 6, "{what}: {worst} transitions");
            if followed {
                let worst = worst_shown_transitions(&light, dt);
                assert!(worst <= 6, "{what}: light {worst}");
            } else {
                assert!(body.iter().all(|&level| level > 0.2), "{what}: {body:?}");
            }
        }
    }
}

// Once the window has room the red presents as asked, and gets there no faster
// than any rise.
#[test]
fn a_held_red_on_a_coloured_glow_releases_at_the_rate_cap() {
    let lamp = Lamp {
        strength: 3.0,
        mean: MAGENTA,
    };
    let red = GlowLevel {
        strength: 1.0,
        color: RED,
    };
    for fps in [60usize, 240] {
        let dt = 1.0 / fps as f32;
        let on = frame(dt, true);
        let mut clamp = ModelGlowClamp::default();
        let mut shown = vec![];
        let mut last = None;
        for n in 0..3 * fps {
            let strobes = n < fps && (n / (fps / 12)) % 2 == 0;
            let asked = if strobes { white(0.6) } else { red };
            last = step(&mut clamp, Some(&on), lamp.source(), Some(asked));
            shown.push(lamp.presents(last.unwrap()));
        }
        assert!(shown[fps] < 0.3, "{fps} fps: held at {}", shown[fps]);
        for pair in shown[fps..].windows(2) {
            assert!(
                pair[1] - pair[0] <= INTENSITY_RATE_PER_SECOND * dt + 1e-5,
                "{fps} fps: {pair:?}"
            );
        }
        assert_eq!(last, Some(PresentedGlow::limited(red)), "{fps} fps");
    }
}

/// The next of a repeatable run of numbers in `[0, 1]`.
fn random(seed: &mut u32) -> f32 {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 17;
    *seed ^= *seed << 5;
    *seed as f32 / u32::MAX as f32
}

/// A glow whose strength and tint each swap between two values at their own
/// rate, on one model.
#[derive(Clone, Copy, Debug)]
struct Strobe {
    lamp: Lamp,
    fps: f32,
    strengths: [f32; 2],
    hz: f32,
    tints: [[f32; 3]; 2],
    tint_hz: f32,
    /// The tint slides between its two values instead of swapping.
    slides: bool,
    followed: bool,
}

/// What a strobe asked for and what presented, frame by frame.
#[derive(Default)]
struct Shown {
    raw: Vec<f32>,
    body: Vec<f32>,
    light: Vec<f32>,
    red: Vec<f32>,
    saturated: Vec<bool>,
}

impl Strobe {
    fn asked(self, t: f32) -> GlowLevel {
        let mix = match self.slides {
            true => 0.5 + 0.5 * (t * self.tint_hz * std::f32::consts::TAU).sin(),
            false => square(self.tint_hz, t),
        };
        let [from, to] = self.tints;
        GlowLevel {
            strength: self.strengths[usize::from(square(self.hz, t) == 1.0)],
            color: std::array::from_fn(|c| from[c] * (1.0 - mix) + to[c] * mix),
        }
    }

    fn step(self, clamp: &mut ModelGlowClamp<Key>, asked: Option<GlowLevel>) -> PresentedGlow {
        let on = frame(1.0 / self.fps, true);
        let source = self.lamp.source();
        if self.followed {
            step_followed(clamp, &on, source, asked, 1.0)
        } else {
            step(clamp, Some(&on), source, asked)
        }
        .unwrap()
    }

    /// Run for `seconds`. No strength may pass the greater of the one asked and
    /// the one last presented.
    fn run(self, clamp: &mut ModelGlowClamp<Key>, seconds: f32) -> Shown {
        let lamp = self.lamp;
        let mut shown = Shown::default();
        let mut last = f32::INFINITY;
        for n in 0..(seconds * self.fps) as usize {
            let asked = self.asked(n as f32 * (1.0 / self.fps));
            let glow = self.step(clamp, Some(asked));
            assert!(
                glow.strength() <= asked.strength.max(last),
                "{self:?}, frame {n}: {glow:?} for {asked:?} after {last}"
            );
            last = glow.strength();
            let redness = lamp.redness(glow.color());
            shown.raw.push(lamp.shows(asked));
            shown.body.push(lamp.presents(glow));
            shown.light.push(glow.strength());
            shown.red.push(lamp.presents(glow) * redness);
            shown.saturated.push(redness >= RED_SATURATED);
        }
        shown
    }

    /// The most transitions in any second of the body, of the light where one
    /// follows, and of saturated red.
    fn worst(self, shown: &Shown) -> [usize; 3] {
        let dt = 1.0 / self.fps;
        [
            worst_shown_transitions(&shown.body, dt),
            match self.followed {
                true => worst_shown_transitions(&shown.light, dt),
                false => 0,
            },
            worst_saturated_red_transitions(&shown.red, &shown.saturated, dt),
        ]
    }
}

/// Strobes whose held red once strobed on. Dimmed to what shows, the red asked
/// rose too little to count, so the clamp recorded a rise that never showed, and
/// the next frame showed it.
const HELD_REDS: [(&str, Strobe); 4] = {
    const PINK: Lamp = Lamp {
        strength: 8.0,
        mean: [1.0, 0.05, 0.6],
    };
    let base = Strobe {
        lamp: PINK,
        fps: 30.0,
        strengths: [0.0; 2],
        hz: 1.0,
        tints: [RED; 2],
        tint_hz: 1.0,
        slides: false,
        followed: false,
    };
    [
        (
            "red and mauve",
            Strobe {
                strengths: [0.5028547; 2],
                tints: [RED, [0.7060127, 0.48385787, 0.67326474]],
                tint_hz: 7.0887012,
                ..base
            },
        ),
        (
            "pink and red, followed",
            Strobe {
                strengths: [0.58156055; 2],
                tints: [[0.8454773, 0.2351788, 0.6041668], RED],
                tint_hz: 4.253032,
                followed: true,
                ..base
            },
        ),
        (
            "green and red on magenta, followed",
            Strobe {
                lamp: Lamp {
                    strength: 8.0,
                    mean: MAGENTA,
                },
                fps: 60.0,
                strengths: [0.5247333; 2],
                tints: [[0.60526794, 0.76994795, 0.19582532], RED],
                tint_hz: 11.891336,
                followed: true,
                ..base
            },
        ),
        // Run 52083 of the random sweep below, when it runs that far.
        (
            "red and white, the strength swapping too",
            Strobe {
                strengths: [0.6906004, 0.5307081],
                hz: 3.5048456,
                tints: [RED, WHITE],
                tint_hz: 11.2578125,
                ..base
            },
        ),
    ]
};

// Regression: see `HELD_REDS`.
#[test]
fn a_held_red_shows_no_rise_the_clamp_missed() {
    for (name, strobe) in HELD_REDS {
        let shown = strobe.run(&mut ModelGlowClamp::default(), 2.5);
        let worst = strobe.worst(&shown);
        assert!(worst.iter().all(|&count| count <= 6), "{name}: {worst:?}");
    }
}

/// Strobes whose red swing took several frames to complete, so that it went
/// uncounted: a swap that falls just short of a red flash, which the strength's
/// own swap then completes, or a tint that slides out of red.
const SPREAD_REDS: [(&str, Strobe); 6] = {
    let swapped = Strobe {
        lamp: Lamp {
            strength: 3.0,
            mean: [1.0, 0.4, 0.05],
        },
        fps: 240.0,
        strengths: [0.6937328, 0.71616817],
        hz: 4.5616484,
        tints: [[0.4468611, 0.3836741, 0.9392787], RED],
        tint_hz: 7.2465014,
        slides: false,
        followed: false,
    };
    let sliding = Strobe {
        lamp: Lamp {
            strength: 0.9,
            mean: WHITE,
        },
        fps: 30.0,
        strengths: [1.0; 2],
        hz: 1.0,
        tints: [RED, [0.3; 3]],
        tint_hz: 5.0,
        slides: true,
        followed: false,
    };
    [
        ("lavender and red", swapped),
        (
            "mauve and red",
            Strobe {
                lamp: Lamp {
                    strength: 3.0,
                    mean: [1.0, 0.05, 0.6],
                },
                fps: 144.0,
                strengths: [0.8200186, 0.7791048],
                hz: 9.54877,
                tints: [[0.8094238, 0.48697597, 0.4534391], RED],
                tint_hz: 7.661688,
                ..swapped
            },
        ),
        (
            "red and pink, followed",
            Strobe {
                lamp: Lamp {
                    strength: 8.0,
                    mean: WHITE,
                },
                fps: 144.0,
                strengths: [0.8818799, 0.50488275],
                hz: 4.262766,
                tints: [RED, [0.94088113, 0.0036905257, 0.3423157]],
                tint_hz: 4.262766,
                followed: true,
                ..swapped
            },
        ),
        ("a slide at 30 Hz", sliding),
        (
            "a slide at 60 Hz",
            Strobe {
                fps: 60.0,
                ..sliding
            },
        ),
        (
            "a slide at 240 Hz",
            Strobe {
                fps: 240.0,
                ..sliding
            },
        ),
    ]
};

// Regression: see `SPREAD_REDS`.
#[test]
fn a_red_swing_spread_over_frames_is_counted() {
    for (name, strobe) in SPREAD_REDS {
        let shown = strobe.run(&mut ModelGlowClamp::default(), 2.5);
        let worst = strobe.worst(&shown);
        assert!(worst.iter().all(|&count| count <= 6), "{name}: {worst:?}");
    }
}

// Regression: a glow heating to red over budget is refused, and stays refused as
// it dims, a light following it or not. Its brightness is what a grey one shows.
#[test]
fn a_red_glow_refused_over_budget_stays_refused_as_it_dims() {
    let gray = [luminance([1.0, 0.0, 0.0]); 3];
    // Shows the strength asked, in any color of that luminance.
    let lamp = Lamp {
        strength: 1.0 / gray[0],
        mean: WHITE,
    };
    for followed in [false, true] {
        assert_a_refused_red_stays_refused(&format!("a glow, followed {followed},"), || {
            let mut clamps: [ModelGlowClamp<Key>; 2] = Default::default();
            move |frame, strength, color| {
                let [glow, gray] = [(0, color), (1, gray)].map(|(at, color)| {
                    let asked = Some(GlowLevel { strength, color });
                    match followed {
                        true => step_followed(&mut clamps[at], frame, lamp.source(), asked, 1.0),
                        false => step(&mut clamps[at], Some(frame), lamp.source(), asked),
                    }
                    .unwrap()
                });
                let [shown, gray] = [glow, gray].map(|glow| lamp.presents(glow));
                assert!((shown - gray).abs() < 1e-4, "{shown}, grey {gray}");
                (shown, lamp.surface(glow.strength(), glow.color()))
            }
        });
    }
}

// An orange lamp has too little blue to show its red any paler, so a refused red
// shows after all. Counted as the flash it is, it leaves less room for the next.
#[test]
fn a_red_too_short_of_a_channel_to_pale_is_counted() {
    const RED: [f32; 3] = [1.0, 0.0, 0.0];
    const CYAN: [f32; 3] = [0.2, 1.0, 1.0];
    // `nearly` shows each lamp just short of saturated red.
    for (mean, nearly, pales) in [
        ([1.0, 0.4, 0.05], [1.0, 0.6, 1.0], false),
        (WHITE, [1.0, 0.15, 0.15], true),
    ] {
        // So far past white that only the redness swings.
        let lamp = Lamp {
            strength: 17.0,
            mean,
        };
        let on = frame(DT, true);
        let mut clamp = ModelGlowClamp::default();
        let mut show = |color| {
            let asked = GlowLevel {
                strength: 1.0,
                color,
            };
            assert_eq!(lamp.shows(asked), 1.0, "{color:?}");
            let glow = step(&mut clamp, Some(&on), lamp.source(), Some(asked)).unwrap();
            let counted = clamp.glows.clamp(&NPC).unwrap().body.counted();
            (lamp.redness(glow.color()), counted)
        };
        show(CYAN);
        for flash in 1..=3 {
            show(RED);
            assert_eq!(show(CYAN).1, 2 * flash, "{mean:?}");
        }
        let (red, counted) = show(nearly);
        assert!(red > 0.6 && red < RED_SATURATED, "{mean:?}: {red}");
        assert_eq!(counted, 6, "{mean:?}: short of saturated red");

        let (red, counted) = show(RED);
        assert_eq!(red < RED_SATURATED, pales, "{mean:?}: shows {red}");
        assert_eq!(counted, if pales { 6 } else { 7 }, "{mean:?}");
    }
}
// A hold ends with its strobe: held steady at either tint, the glow comes back
// to exactly what it asks.
#[test]
fn a_glow_that_strobes_then_holds_steady_returns_to_what_it_asks() {
    // Its red return counts only at the dimmer strength that shows. Taking back
    // the hold there anyway left it desaturated for good.
    let returns_dimmed = Strobe {
        lamp: HELD_REDS[0].1.lamp,
        fps: 60.0,
        strengths: [0.4631604, 0.650613],
        hz: 8.704001,
        tints: [[0.02, 1.0, 0.05], [0.5, 0.0, 0.0]],
        tint_hz: 2.282482,
        slides: false,
        followed: false,
    };
    for (name, strobe) in HELD_REDS
        .into_iter()
        .chain([("a return at the dimmer strength", returns_dimmed)])
    {
        for (seconds, color) in [1.0, 1.7871346, 2.5]
            .into_iter()
            .flat_map(|seconds| strobe.tints.map(|tint| (seconds, tint)))
        {
            let mut clamp = ModelGlowClamp::default();
            strobe.run(&mut clamp, seconds);
            let steady = GlowLevel {
                strength: strobe.strengths[1],
                color,
            };
            for n in 0..(4.0 * strobe.fps) as usize {
                let glow = strobe.step(&mut clamp, Some(steady));
                assert!(
                    n < (1.5 * strobe.fps) as usize || glow == PresentedGlow::limited(steady),
                    "{name}, strobing {seconds} s, then frame {n}: {glow:?} for {steady:?}"
                );
            }
        }
    }
}

// Any strength, tint, glow colour and frame rate, followed or not: what shows
// flashes at most three times in any second, and no strength passes the greater
// of the one asked and the one last presented.
//
// Known gap, about 3 in a thousand sliding tints, all on strong coloured lamps:
// a refused red still shows saturated on a glow colour too short of a channel to
// pale. No run here meets it.
#[test]
fn a_random_glow_presents_at_most_three_flashes_in_any_second() {
    const MEANS: [[f32; 3]; 7] = [
        WHITE,
        MAGENTA,
        [0.9, 0.06, 0.04],
        [0.05, 0.9, 1.0],
        [1.0, 0.4, 0.05],
        [1.0, 0.05, 0.6],
        [0.1, 0.1, 1.0],
    ];
    const TINTS: [[f32; 3]; 7] = [
        WHITE,
        RED,
        [0.3; 3],
        [0.0; 3],
        [0.02, 0.05, 1.0],
        [0.02, 1.0, 0.05],
        [0.5, 0.0, 0.0],
    ];
    let mut seed = 0x9e37_79b9u32;
    let pick = |seed: &mut u32, colors: &[[f32; 3]]| -> [f32; 3] {
        let at = (random(seed) * (colors.len() + 1) as f32) as usize;
        let other = std::array::from_fn(|_| random(seed));
        colors.get(at).copied().unwrap_or(other)
    };
    let mut flashed = 0;
    for run in 0..400 {
        let lamp = Lamp {
            strength: [0.3, 1.0, 3.0, 8.0, 17.0][run % 5],
            mean: pick(&mut seed, &MEANS),
        };
        let fps = [30.0f32, 60.0, 144.0, 240.0][run / 5 % 4];
        let tints = [pick(&mut seed, &TINTS), pick(&mut seed, &TINTS)];
        let strengths = [random(&mut seed), 0.5 + 0.5 * random(&mut seed)];
        let hz = 1.0 + 11.0 * random(&mut seed);
        // Half swap the tint with the strength, or hold the strength.
        let tint_hz = match random(&mut seed) < 0.5 {
            true => hz,
            false => 1.0 + 11.0 * random(&mut seed),
        };
        let held = random(&mut seed) < 0.3;
        let strobe = Strobe {
            lamp,
            fps,
            strengths: if held { [strengths[1]; 2] } else { strengths },
            hz,
            tints,
            tint_hz,
            slides: random(&mut seed) < 0.25,
            followed: random(&mut seed) < 0.4,
        };
        let shown = strobe.run(&mut ModelGlowClamp::default(), 2.5);
        flashed += usize::from(worst_transitions(&shown.raw, 1.0 / fps) > 6);
        let [body, light, red] = strobe.worst(&shown);
        assert!(
            body <= 6 && light <= 6 && red <= 6,
            "run {run}: {strobe:?}: {body}, {light}, red {red}"
        );
    }
    assert!(flashed > 100, "only {flashed} runs flash unlimited");
}

// A pulse slower than the budget and the rate cap presents exactly as asked,
// tint included, on a material past white too.
#[test]
fn a_slow_pulse_passes_unchanged() {
    for material in [0.8, 9.0] {
        for fps in [30.0f32, 60.0, 240.0] {
            let dt = 1.0 / fps;
            let mut clamp = ModelGlowClamp::default();
            for n in 0..(6.0 * fps) as usize {
                let cycle = (n as f32 * dt / 2.0).fract();
                let asked = GlowLevel {
                    strength: (0.2 + 0.8 * (1.0 - (2.0 * cycle - 1.0).abs())) / material,
                    color: [0.2, 0.9, 1.0],
                };
                let glow = step(
                    &mut clamp,
                    Some(&frame(dt, true)),
                    source(material),
                    Some(asked),
                );
                assert_eq!(glow, Some(PresentedGlow::limited(asked)), "frame {n}");
            }
        }
    }
}

// Off and a capture both pass a strobe through. A capture also leaves the
// history of the frames around it alone.
#[test]
fn limiter_off_and_a_capture_pass_a_strobe_through() {
    for limiter in [Some(frame(DT, false)), None] {
        let mut clamp = ModelGlowClamp::default();
        for n in 0..120 {
            let asked = white(square(10.0, n as f32 * DT));
            let glow = step(&mut clamp, limiter.as_ref(), source(5.0), Some(asked));
            assert_eq!(glow, Some(PresentedGlow::limited(asked)), "{limiter:?}");
        }
    }
    let mut captured = ModelGlowClamp::default();
    let mut plain = ModelGlowClamp::default();
    for n in 0..120 {
        let asked = Some(white(square(10.0, n as f32 * DT)));
        let on = frame(DT, true);
        step(&mut captured, None, source(5.0), Some(white(7.0)));
        assert_eq!(
            step(&mut captured, Some(&on), source(5.0), asked),
            step(&mut plain, Some(&on), source(5.0), asked),
            "frame {n}"
        );
    }
}

// Nothing says the limiter is on until a frame does, and it is.
#[test]
fn a_frame_whose_setting_is_unknown_is_limited() {
    let unknown = crate::flash_limiter::flash_limiter_enabled_value(None);
    let mut clamp = ModelGlowClamp::default();
    step(
        &mut clamp,
        Some(&frame(DT, unknown)),
        source(1.0),
        Some(white(0.0)),
    );
    let glow = step(
        &mut clamp,
        Some(&frame(DT, unknown)),
        source(1.0),
        Some(white(1.0)),
    );
    assert!(glow.unwrap().strength() < 0.1);
}

// A failed frame leaves the clamp as it was, and its time joins the next.
#[test]
fn a_frame_that_never_presents_restores_the_clamp_and_merges_its_time() {
    let on = frame(DT, true);
    let mut skipping = ModelGlowClamp::default();
    let mut reference = ModelGlowClamp::default();
    for n in 0..45 {
        let asked = Some(white(square(6.0, n as f32 * DT)));
        step(&mut skipping, Some(&on), source(1.0), asked);
        step(&mut reference, Some(&on), source(1.0), asked);
    }
    let before = format!("{:?}", skipping.glows.clamp(&NPC));
    for _ in 0..3 {
        skipping.begin_frame(Some(&on));
        skipping.present(NPC, source(1.0), white(1.0));
        // An instance that only ever existed on failed frames leaves nothing.
        skipping.present((9, 9), source(1.0), white(1.0));
        skipping.end_frame();
        assert_ne!(format!("{:?}", skipping.glows.clamp(&NPC)), before);
        skipping.finish_presentation(false);
        assert_eq!(format!("{:?}", skipping.glows.clamp(&NPC)), before);
        assert!(skipping.glows.clamp(&(9, 9)).is_none());
    }
    for n in 0..60 {
        let asked = Some(white(square(6.0, n as f32 * DT)));
        let merged = frame(if n == 0 { 4.0 * DT } else { DT }, true);
        let got = step(&mut skipping, Some(&on), source(1.0), asked).unwrap();
        let want = step(&mut reference, Some(&merged), source(1.0), asked).unwrap();
        assert!(
            (got.strength() - want.strength()).abs() < 1e-5,
            "frame {n}: {got:?} vs {want:?}"
        );
    }
}

// A despawned instance's key stays while its last second still counts, then
// goes.
#[test]
fn a_despawned_key_is_dropped_once_at_rest() {
    let on = frame(DT, true);
    let mut clamp = ModelGlowClamp::default();
    for n in 0..60 {
        let asked = white(square(2.0, n as f32 * DT));
        step(&mut clamp, Some(&on), source(1.0), Some(asked));
    }
    for n in 0..90 {
        step(&mut clamp, Some(&on), source(1.0), None);
        if n < 30 {
            assert!(clamp.glows.clamp(&NPC).is_some(), "frame {n}");
        }
    }
    assert!(clamp.glows.clamp(&NPC).is_none());
}

// Coming and going is a strobe too, its first appearance included.
#[test]
fn a_glow_that_strobes_by_vanishing_presents_at_most_three_flashes() {
    for fps in [30.0f32, 60.0, 240.0] {
        let dt = 1.0 / fps;
        let on = frame(dt, true);
        let mut clamp = ModelGlowClamp::default();
        // History starts with nothing glowing.
        step(&mut clamp, Some(&on), source(4.0), None);
        let limited: Vec<f32> = (0..(4.0 * fps) as usize)
            .map(|n| {
                let asked = (square(7.0, n as f32 * dt) == 1.0).then_some(white(1.0));
                step(&mut clamp, Some(&on), source(4.0), asked)
                    .map_or(0.0, |glow| shown(4.0, glow.strength()))
            })
            .collect();
        let worst = worst_transitions(&limited, dt);
        assert!(worst <= 6, "{fps} fps: {worst} transitions");
    }
}

// Regression: a dim glow could appear and vanish without either counting, and
// the clamp then dropped it with its history, so it flashed on every return.
//
// The tint drifts against the appearances, so each is a little brighter or
// dimmer than the last, through every phase in seven seconds.
#[test]
fn a_dim_glow_that_comes_and_goes_presents_at_most_three_flashes() {
    let strobe = Strobe {
        lamp: Lamp {
            strength: 1.0,
            mean: MAGENTA,
        },
        fps: 144.0,
        strengths: [0.6; 2],
        hz: 1.0,
        tints: [[0.0, 0.0, 1.0], WHITE],
        tint_hz: 6.06,
        slides: true,
        followed: false,
    };
    let dt = 1.0 / strobe.fps;
    let on = frame(dt, true);
    let source = strobe.lamp.source();
    let mut clamp = ModelGlowClamp::default();
    // History starts with nothing glowing.
    step(&mut clamp, Some(&on), source, None);
    let (mut raw, mut shown) = (vec![], vec![]);
    for n in 0..(7.0 * strobe.fps) as usize {
        let t = n as f32 * dt;
        let asked = (square(5.9, t) == 1.0).then(|| strobe.asked(t));
        let glow = step(&mut clamp, Some(&on), source, asked);
        raw.push(asked.map_or(0.0, |asked| strobe.lamp.shows(asked)));
        shown.push(glow.map_or(0.0, |glow| strobe.lamp.presents(glow)));
    }
    assert!(worst_transitions(&raw, dt) > 6, "it flashes");
    let worst = worst_shown_transitions(&shown, dt);
    assert!(worst <= 6, "{worst} transitions");
}

// Counting an appearance takes nothing from it: with its budget unspent, a glow
// presents whole on its first frame, a red one past white included.
#[test]
fn a_late_glow_first_presents_exactly_as_asked() {
    let on = frame(DT, true);
    for (material, color) in [(1.0, WHITE), (17.0, WHITE), (1.0, RED), (17.0, RED)] {
        for brightest in [None, Some(1.0), Some(4.0)] {
            let mut clamp = ModelGlowClamp::default();
            step(&mut clamp, Some(&on), source(material), None);
            let asked = GlowLevel {
                strength: brightest.unwrap_or(1.0),
                color,
            };
            for n in 0..30 {
                let glow = match brightest {
                    Some(up_to) => {
                        step_followed(&mut clamp, &on, source(material), Some(asked), up_to)
                    }
                    None => step(&mut clamp, Some(&on), source(material), Some(asked)),
                };
                let what = format!("material {material}, {brightest:?}, frame {n}");
                assert_eq!(glow, Some(PresentedGlow::limited(asked)), "{what}");
            }
            let judges = clamp.glows.clamp(&NPC).unwrap();
            assert!(judges.body.counted() >= 1, "the body's appearance counts");
            assert!(
                judges.light.is_none_or(|light| light.counted() == 1),
                "the light's appearance counts"
            );
        }
    }
}

// A light that starts to follow a glow already showing comes on at its strength,
// and that counts against the light alone.
#[test]
fn a_light_that_starts_to_follow_appears_at_the_strength_showing() {
    let on = frame(DT, true);
    let steady = Some(white(0.8));
    let mut clamp = ModelGlowClamp::default();
    for _ in 0..90 {
        step(&mut clamp, Some(&on), source(17.0), steady);
    }
    let glow = step_followed(&mut clamp, &on, source(17.0), steady, 1.0);
    assert_eq!(glow, Some(PresentedGlow::limited(white(0.8))));
    let judges = clamp.glows.clamp(&NPC).unwrap();
    assert_eq!(judges.body.counted(), 0);
    assert_eq!(judges.light.unwrap().counted(), 1);
}

// Every instance is limited each frame whether or not it is drawn. One that
// strobed out of view comes into it with its budget already spent.
#[test]
fn an_instance_limited_while_undrawn_keeps_its_history() {
    let on = frame(DT, true);
    let from = |start: usize, frames: usize| -> Vec<f32> {
        let mut clamp = ModelGlowClamp::default();
        (start..start + frames)
            .map(|n| {
                let asked = white(square(10.0, n as f32 * DT));
                step(&mut clamp, Some(&on), source(1.0), Some(asked))
                    .unwrap()
                    .strength()
            })
            .collect()
    };
    // Drawn from frame 45 on, before its first flashes leave the window.
    const DRAWN: usize = 45;
    let known = from(0, DRAWN + 12);
    let new = from(DRAWN, 12);
    assert!(swing(&new) >= 0.1, "a new instance flashes: {new:?}");
    let known = &known[DRAWN..];
    assert!(swing(known) < 0.1, "a known one holds: {known:?}");
}

// Two instances of one model keep their own budgets.
#[test]
fn each_instance_is_limited_on_its_own_history() {
    let on = frame(DT, true);
    let other: Key = (3, 2);
    let steady = GlowLevel {
        strength: 0.7,
        color: [1.0, 0.1, 0.1],
    };
    let mut clamp = ModelGlowClamp::default();
    for n in 0..180 {
        clamp.begin_frame(Some(&on));
        clamp.present(NPC, source(1.0), white(square(10.0, n as f32 * DT)));
        let shown = clamp.present(other, source(1.0), steady);
        clamp.end_frame();
        clamp.finish_presentation(true);
        assert_eq!(shown, PresentedGlow::limited(steady), "frame {n}");
    }
}

// A model that loads while its instance is already presenting rises at the
// limiter's rate.
#[test]
fn a_model_that_loads_late_rises_at_the_rate_cap() {
    let on = frame(DT, true);
    let mut clamp = ModelGlowClamp::default();
    for _ in 0..10 {
        let glow = step(
            &mut clamp,
            Some(&on),
            EmissiveFlashSource::DARK,
            Some(white(1.0)),
        );
        assert_eq!(glow, Some(PresentedGlow::limited(white(1.0))));
    }
    let glow = step(&mut clamp, Some(&on), source(1.0), Some(white(1.0)));
    let rate = INTENSITY_RATE_PER_SECOND * DT;
    assert!((glow.unwrap().strength() - rate).abs() < 1e-5, "{glow:?}");
}

// Body and light show one strength, and neither may pass a strobe: a model far
// past white hides one its light shows, and one that is dark or not loaded
// shows nothing. The asks wander, so the two judges disagree in every way they
// can: which caps the rate, which is out of budget, and which saturates. A glow
// that declares strengths past 1 is judged the same, against its brightest.
#[test]
fn a_followed_glow_is_limited_on_its_body_and_on_its_light() {
    let mut seed = 0x9e37_79b9u32;
    let mut random = || random(&mut seed);
    for (material, brightest) in [0.0, 0.3, 1.0, 17.0]
        .into_iter()
        .flat_map(|material| [(material, 1.0), (material, 4.0)])
    {
        for run in 0..200 {
            let hz = 3.0 + 9.0 * random();
            let (low, high) = (random() * 0.5, 0.5 + random() * 0.5);
            let dim = if run % 3 == 0 { 0.1 } else { 1.0 };
            let mut clamp = ModelGlowClamp::default();
            let (mut body, mut lit, mut raw) = (vec![], vec![], vec![]);
            for n in 0..360 {
                let t = n as f32 * DT;
                let asked = match run % 4 {
                    0 => square(hz, t),
                    1 => low + (high - low) * square(hz, t),
                    2 => 0.5 + 0.5 * (t * hz * std::f32::consts::TAU).sin(),
                    _ => random(),
                } * dim
                    * brightest;
                clamp.begin_frame(Some(&frame(DT, true)));
                let glow = clamp.present_followed(NPC, source(material), white(asked), brightest);
                clamp.end_frame();
                clamp.finish_presentation(true);
                raw.push(shown(1.0 / brightest, asked));
                body.push(shown(material, glow.strength()));
                lit.push(shown(1.0 / brightest, glow.strength()));
            }
            let what = format!("material {material}, up to {brightest}, run {run}, {hz} Hz");
            if run % 4 == 0 && dim == 1.0 && hz > 4.0 {
                assert!(worst_transitions(&raw, DT) > 6, "{what}: it flashes");
            }
            for (name, series) in [("body", &body), ("light", &lit)] {
                let worst = worst_transitions(series, DT);
                assert!(worst <= 6, "{what}: {name} {worst} transitions");
                for pair in series.windows(2) {
                    assert!(
                        (pair[1] - pair[0]).abs() <= INTENSITY_RATE_PER_SECOND * DT + 1e-4,
                        "{what}: {name} {pair:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn a_following_light_is_judged_white_at_its_brightest_or_at_one() {
    for (brightest, peak) in [
        (4.0, 0.25),
        (1.0, 1.0),
        (0.2, 1.0),
        (0.0, 1.0),
        (f32::NAN, 1.0),
    ] {
        assert_eq!(EmissiveFlashSource::white_up_to(brightest), source(peak));
    }
}

// Strobes, tints and frame rates a followed glow meets: neither the tinted body
// nor the untinted light passes more than three flashes, and both show one
// strength.
#[test]
fn a_followed_tinted_glow_is_limited_at_every_frame_rate() {
    for fps in [30.0f32, 60.0, 240.0] {
        let dt = 1.0 / fps;
        for (strength, tint) in [
            (1.0, WHITE),
            (3.0, [0.3; 3]),
            (17.0, [1.0, 0.4, 0.05]),
            (17.0, [0.02, 0.05, 1.0]),
        ] {
            let lamp = Lamp {
                strength,
                mean: [1.0, 0.8, 0.6],
            };
            let mut clamp = ModelGlowClamp::default();
            let (mut raw, mut body, mut light) = (vec![], vec![], vec![]);
            for n in 0..(4.0 * fps) as usize {
                let asked = GlowLevel {
                    strength: square(6.0, n as f32 * dt),
                    color: tint,
                };
                let on = frame(dt, true);
                let glow = step_followed(&mut clamp, &on, lamp.source(), Some(asked), 1.0).unwrap();
                raw.push(lamp.shows(asked));
                body.push(lamp.presents(glow));
                light.push(glow.strength());
            }
            let what = format!("{strength} tinted {tint:?}, {fps} fps");
            assert!(worst_transitions(&raw, dt) > 6, "{what}: it flashes");
            for (name, series) in [("body", &body), ("light", &light)] {
                let worst = worst_shown_transitions(series, dt);
                assert!(worst <= 6, "{what}: {name} {worst}");
            }
            assert!(swing(&body) > 0.1, "{what}: it still moves");
        }
    }
}

// Swapping between two lit models, or between two glows with their own
// brightest point, changes what the judges measure by and not what they
// remember.
#[test]
fn a_followed_glow_keeps_its_history_when_its_judges_change() {
    let on = frame(DT, true);
    let mut clamp = ModelGlowClamp::default();
    let (mut body, mut light) = (vec![], vec![]);
    for n in 0..240 {
        let other = (n / 5) % 2 == 1;
        let material = if other { 0.99 } else { 1.0 };
        let brightest = if other { 1.01 } else { 1.0 };
        let asked = white(square(6.0, n as f32 * DT));
        let glow = step_followed(&mut clamp, &on, source(material), Some(asked), brightest);
        let strength = glow.unwrap().strength();
        body.push(shown(material, strength));
        light.push(strength);
    }
    for (name, series) in [("body", &body), ("light", &light)] {
        let worst = worst_shown_transitions(series, DT);
        assert!((1..=6).contains(&worst), "{name}: {worst}");
    }
}

// A model that comes and goes under a steady light appears at the light's
// strength each time, and each appearance counts. A light that stops and
// resumes following is the same the other way round.
#[test]
fn a_followed_glow_whose_judge_comes_and_goes_is_limited() {
    let on = frame(DT, true);
    for material in [1.0, 17.0] {
        for hz in [2.0, 5.0, 9.0] {
            let mut unloads = ModelGlowClamp::default();
            let mut unfollows = ModelGlowClamp::default();
            let (mut body, mut light) = (Vec::<f32>::new(), vec![]);
            let (mut steady_body, mut resumed) = (vec![], vec![]);
            for n in 0..240 {
                let here = square(hz, n as f32 * DT) == 1.0;
                let model = match here {
                    true => source(material),
                    false => EmissiveFlashSource::DARK,
                };
                let glow = step_followed(&mut unloads, &on, model, Some(white(0.8)), 1.0);
                let strength = glow.unwrap().strength();
                let visible = if here { shown(material, strength) } else { 0.0 };
                if visible > 0.0 && body.iter().all(|&before| before == 0.0) {
                    assert_eq!(strength, 0.8, "the first appearance is whole");
                }
                body.push(visible);
                light.push(strength);

                let glow = if here {
                    step(
                        &mut unfollows,
                        Some(&on),
                        source(material),
                        Some(white(0.8)),
                    )
                } else {
                    step_followed(&mut unfollows, &on, source(material), Some(white(0.8)), 1.0)
                };
                let strength = glow.unwrap().strength();
                steady_body.push(shown(material, strength));
                resumed.push(if here { 0.0 } else { strength });
            }
            for (name, series) in [
                ("body that unloads", &body),
                ("its light", &light),
                ("body", &steady_body),
                ("light that stops following", &resumed),
            ] {
                let worst = worst_shown_transitions(series, DT);
                assert!(worst <= 6, "material {material}, {hz} Hz: {name} {worst}");
            }
        }
    }
}

// A glow that declares more than any strength may reach is judged against what
// it can reach, so the light it drives still counts. The model is dark: a lit
// one would hold the light far below its own swing.
#[test]
fn a_followed_glow_past_every_bound_is_bounded_and_still_limited() {
    let on = frame(DT, true);
    let mut clamp = ModelGlowClamp::default();
    let light: Vec<f32> = (0..240)
        .map(|n| {
            let asked = white(1e38 * square(6.0, n as f32 * DT));
            let dark = EmissiveFlashSource::DARK;
            let glow = step_followed(&mut clamp, &on, dark, Some(asked), 1e38);
            glow.unwrap().strength() / MAX_GLOW_STRENGTH
        })
        .collect();
    assert!(light.iter().all(|&share| share <= 1.0), "{light:?}");
    assert!(swing(&light) > 0.2, "{light:?}");
    assert!(worst_shown_transitions(&light, DT) <= 6, "{light:?}");
}

// A failed frame leaves both judges as they were, and its time joins the next.
#[test]
fn a_followed_glow_is_restored_by_a_frame_that_never_presents() {
    let on = frame(DT, true);
    let mut skipping = ModelGlowClamp::default();
    let mut reference = ModelGlowClamp::default();
    let tinted = |n: usize| GlowLevel {
        strength: square(6.0, n as f32 * DT),
        color: [1.0, 0.4, 0.05],
    };
    for n in 0..45 {
        step_followed(&mut skipping, &on, source(3.0), Some(tinted(n)), 1.0);
        step_followed(&mut reference, &on, source(3.0), Some(tinted(n)), 1.0);
    }
    let before = format!("{:?}", skipping.glows.clamp(&NPC));
    for _ in 0..3 {
        skipping.begin_frame(Some(&on));
        skipping.present_followed(NPC, source(3.0), white(1.0), 1.0);
        skipping.end_frame();
        assert_ne!(format!("{:?}", skipping.glows.clamp(&NPC)), before);
        skipping.finish_presentation(false);
        assert_eq!(format!("{:?}", skipping.glows.clamp(&NPC)), before);
    }
    for n in 0..60 {
        let merged = frame(if n == 0 { 4.0 * DT } else { DT }, true);
        let asked = Some(tinted(n));
        let got = step_followed(&mut skipping, &on, source(3.0), asked, 1.0).unwrap();
        let want = step_followed(&mut reference, &merged, source(3.0), asked, 1.0).unwrap();
        assert!(
            (got.strength() - want.strength()).abs() < 1e-5,
            "frame {n}: {got:?} vs {want:?}"
        );
    }
}

// Coming and going strobes the light as well as the body. Neither returns at
// the strength it left with.
#[test]
fn a_followed_glow_that_vanishes_returns_from_dark_and_stays_limited() {
    let lamp = Lamp {
        strength: 4.0,
        mean: WHITE,
    };
    for fps in [30.0f32, 60.0, 240.0] {
        let dt = 1.0 / fps;
        let on = frame(dt, true);
        let mut clamp = ModelGlowClamp::default();
        // History starts with nothing glowing.
        step_followed(&mut clamp, &on, lamp.source(), None, 1.0);
        let (mut body, mut light) = (vec![], vec![]);
        for n in 0..(4.0 * fps) as usize {
            let asked = GlowLevel {
                strength: 1.0,
                color: [0.3; 3],
            };
            let asked = (square(7.0, n as f32 * dt) == 1.0).then_some(asked);
            let glow = step_followed(&mut clamp, &on, lamp.source(), asked, 1.0);
            body.push(glow.map_or(0.0, |glow| lamp.presents(glow)));
            light.push(glow.map_or(0.0, PresentedGlow::strength));
        }
        for (name, series) in [("body", &body), ("light", &light)] {
            let worst = worst_shown_transitions(series, dt);
            assert!(worst <= 6, "{fps} fps: {name} {worst}");
        }
    }

    let on = frame(DT, true);
    let mut clamp = ModelGlowClamp::default();
    for _ in 0..30 {
        step_followed(&mut clamp, &on, lamp.source(), Some(white(1.0)), 1.0);
    }
    step_followed(&mut clamp, &on, lamp.source(), None, 1.0);
    let back = step_followed(&mut clamp, &on, lamp.source(), Some(white(1.0)), 1.0).unwrap();
    assert!(
        back.strength() <= INTENSITY_RATE_PER_SECOND * DT + 1e-5,
        "{back:?}"
    );
}

// A light that is already lit does not dip when its model loads, and the strobe
// it was limiting stays limited, on the body that appears too.
#[test]
fn a_followed_glow_stays_limited_through_its_model_loading() {
    let on = frame(DT, true);
    let run = |material: f32, loads: usize, asked: &dyn Fn(f32) -> f32| -> Vec<f32> {
        let mut clamp = ModelGlowClamp::default();
        (0..240)
            .map(|n| {
                let model = if n < loads {
                    EmissiveFlashSource::DARK
                } else {
                    source(material)
                };
                clamp.begin_frame(Some(&on));
                let glow = clamp.present_followed(NPC, model, white(asked(n as f32 * DT)), 1.0);
                clamp.end_frame();
                clamp.finish_presentation(true);
                glow.strength()
            })
            .collect()
    };
    let steady = run(17.0, 90, &|_| 0.8);
    assert!(steady.iter().all(|&strength| strength == 0.8));
    for material in [0.3, 1.0, 17.0] {
        // Every point of the strobe's cycle, budget spent or not.
        for loads in (1..120).step_by(3) {
            let light = run(material, loads, &|t| square(6.0, t));
            let body: Vec<f32> = light
                .iter()
                .enumerate()
                .map(|(n, &strength)| match n < loads {
                    true => 0.0,
                    false => shown(material, strength),
                })
                .collect();
            for (name, series) in [("light", &light), ("body", &body)] {
                let worst = worst_transitions(series, DT);
                assert!(
                    worst <= 6,
                    "material {material}, loads {loads}: {name} {worst}"
                );
            }
        }
    }
}

// A pulse slow enough for the light passes on both exactly.
#[test]
fn a_slow_followed_pulse_passes_unchanged() {
    let on = frame(DT, true);
    let mut clamp = ModelGlowClamp::default();
    for n in 0..360 {
        let cycle = (n as f32 * DT / 2.0).fract();
        let asked = white(0.2 + 0.8 * (1.0 - (2.0 * cycle - 1.0).abs()));
        clamp.begin_frame(Some(&on));
        let glow = clamp.present_followed(NPC, source(0.9), asked, 1.0);
        clamp.end_frame();
        clamp.finish_presentation(true);
        assert_eq!(glow, PresentedGlow::limited(asked), "frame {n}");
    }
}

// A light's glow may go as bright as its author asks. Only how fast it swings
// is limited, against its own brightest point, so a strobe wholly above
// strength 1 counts and a slow swing there passes untouched.
#[test]
fn a_followed_glow_above_one_keeps_its_brightness_and_loses_its_strobe() {
    let on = frame(DT, true);
    let run = |asked: &dyn Fn(f32) -> f32| -> Vec<f32> {
        let mut clamp = ModelGlowClamp::default();
        (0..360)
            .map(|n| {
                clamp.begin_frame(Some(&on));
                let asked = white(asked(n as f32 * DT));
                let glow = clamp.present_followed(NPC, source(17.0), asked, 3.0);
                clamp.end_frame();
                clamp.finish_presentation(true);
                glow.strength()
            })
            .collect()
    };
    let of_brightest = |series: &[f32]| series.iter().map(|s| s / 3.0).collect::<Vec<_>>();

    let slow = |t: f32| 2.0 + (t / 2.0 * std::f32::consts::TAU).cos();
    for (n, strength) in run(&slow).into_iter().enumerate() {
        assert_eq!(strength, slow(n as f32 * DT), "frame {n}");
    }

    let strobe = |t: f32| 1.0 + 2.0 * square(6.0, t);
    let raw: Vec<f32> = (0..360).map(|n| strobe(n as f32 * DT)).collect();
    assert!(worst_transitions(&of_brightest(&raw), DT) > 6, "it flashes");
    let shown = run(&strobe);
    assert!(
        worst_transitions(&of_brightest(&shown), DT) <= 6,
        "{shown:?}"
    );
}

// A strobe that goes on under another name is the same strobe: naming it afresh
// every few frames shows no more of it than leaving it be.
#[test]
fn a_renamed_glow_keeps_what_it_has_shown() {
    let on = frame(DT, true);
    let run = |renames: bool| -> Vec<f32> {
        let mut clamp = ModelGlowClamp::default();
        let mut key = NPC;
        (0..240)
            .map(|n| {
                if renames && n % 7 == 6 {
                    let next = (key.0 + 1, 1);
                    clamp.rename(|named| (named == key).then_some(next));
                    key = next;
                }
                clamp.begin_frame(Some(&on));
                let asked = white(square(6.0, n as f32 * DT));
                let glow = clamp.present(key, source(1.0), asked);
                clamp.end_frame();
                clamp.finish_presentation(true);
                glow.strength()
            })
            .collect()
    };
    let left_be = run(false);
    let raw: Vec<f32> = (0..240).map(|n| square(6.0, n as f32 * DT)).collect();
    assert_ne!(left_be, raw, "it is limited");
    assert_eq!(run(true), left_be);
}
