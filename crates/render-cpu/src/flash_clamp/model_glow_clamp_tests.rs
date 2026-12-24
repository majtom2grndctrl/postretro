// Model glows through the flash limiter: strobes, slow glows, bypasses, frames
// that never present, and how long an instance's history lasts.
// See: context/lib/rendering_pipeline.md §7.8 (Photosensitivity limiter)

use super::super::flash_clamp_test_fixtures::{
    worst_red_transitions, worst_shown_transitions, worst_transitions,
};
use super::super::value::{INTENSITY_RATE_PER_SECOND, luminance, redness};
use super::*;
use crate::flash_limiter::{LimiterFrameInput, pack_limiter_frame};
use crate::model_glow::MAX_GLOW_STRENGTH;

/// A generation-checked identity: slot and generation.
type Key = (u32, u32);

const NPC: Key = (3, 1);
const WHITE: [f32; 3] = [1.0; 3];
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
    const TINTS: [[f32; 3]; 6] = [
        WHITE,
        [0.3; 3],
        [0.0; 3],
        [0.02, 0.05, 1.0],
        [0.002; 3],
        [1e-20; 3],
    ];
    let lerp = |from: [f32; 3], to: [f32; 3], t: f32| -> [f32; 3] {
        std::array::from_fn(|c| from[c] * (1.0 - t) + to[c] * t)
    };
    for (strength, followed) in [(1.0, false), (17.0, false), (1.0, true), (17.0, true)] {
        let lamp = Lamp {
            strength,
            mean: WHITE,
        };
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
                    let what = format!("{strength}, {from:?} to {to:?}, frame {n}");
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
                let what = format!("{strength}, {from:?} to {to:?}, {hz} Hz, swapped {swapped}");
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
    let lamp = Lamp {
        strength: 6.0,
        mean: WHITE,
    };
    for fps in [30.0f32, 60.0, 240.0] {
        let dt = 1.0 / fps;
        let mut clamp = ModelGlowClamp::default();
        let (mut raw, mut red, mut shown, mut desaturated) = (vec![], vec![], vec![], 0);
        for n in 0..(4.0 * fps) as usize {
            let asked = GlowLevel {
                strength: square(6.0, n as f32 * dt),
                color: [1.0, 0.05, 0.02],
            };
            let glow = step(
                &mut clamp,
                Some(&frame(dt, true)),
                lamp.source(),
                Some(asked),
            )
            .unwrap();
            raw.push(lamp.shows(asked) * redness(asked.color));
            red.push(lamp.presents(glow) * redness(glow.color()));
            shown.push(lamp.presents(glow));
            desaturated += usize::from(redness(glow.color()) < redness(asked.color) - 0.1);
        }
        assert!(worst_red_transitions(&raw, dt) > 6, "{fps} fps: it flashes");
        let worst = worst_red_transitions(&red, dt);
        assert!((1..=6).contains(&worst), "{fps} fps: {worst} red");
        let worst = worst_shown_transitions(&shown, dt);
        assert!(worst <= 6, "{fps} fps: {worst} transitions");
        assert!(desaturated > 0, "{fps} fps: an onset is held");
    }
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
    let mut random = || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed as f32 / u32::MAX as f32
    };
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
