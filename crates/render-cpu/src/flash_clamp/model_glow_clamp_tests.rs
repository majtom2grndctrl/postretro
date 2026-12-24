// Model glows through the flash limiter: strobes, slow glows, bypasses, frames
// that never present, and how long an instance's history lasts.
// See: context/lib/rendering_pipeline.md §7.8 (Photosensitivity limiter)

use super::super::flash_clamp_test_fixtures::worst_transitions;
use super::super::value::INTENSITY_RATE_PER_SECOND;
use super::*;
use crate::flash_limiter::{LimiterFrameInput, pack_limiter_frame};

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
// it.
#[test]
fn a_tinted_uneven_flicker_presents_at_most_three_flashes_in_any_second() {
    const PATTERN: [f32; 8] = [0.95, 0.40, 1.00, 0.72, 0.15, 0.88, 0.30, 0.65];
    let orange = EmissiveFlashSource::new(3.0, [1.0, 0.4, 0.05]);
    // What the source shows a unit of glow strength.
    let peak = 3.0 * (0.2126 + 0.4 * 0.7152 + 0.05 * 0.0722);
    for fps in [30.0f32, 60.0, 240.0] {
        let dt = 1.0 / fps;
        let mut clamp = ModelGlowClamp::default();
        let (raw, limited): (Vec<f32>, Vec<f32>) = (0..(4.0 * fps) as usize)
            .map(|n| {
                let at = (n as f32 * dt * 6.0).fract() * 7.0;
                let (from, to) = (PATTERN[at as usize], PATTERN[(at as usize + 1).min(7)]);
                let asked = from + (to - from) * at.fract();
                let asked = GlowLevel {
                    strength: asked,
                    color: [1.0, 0.8, 0.6],
                };
                let glow = step(&mut clamp, Some(&frame(dt, true)), orange, Some(asked));
                (
                    shown(peak, asked.strength),
                    shown(peak, glow.unwrap().strength()),
                )
            })
            .unzip();
        assert!(worst_transitions(&raw, dt) > 6, "{fps} fps: it flashes");
        let worst = worst_transitions(&limited, dt);
        assert!(worst <= 6, "{fps} fps: {worst} transitions");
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
    let swing = |series: &[f32]| {
        series.iter().copied().fold(f32::MIN, f32::max)
            - series.iter().copied().fold(f32::MAX, f32::min)
    };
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
    let light = source(1.0);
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
    assert_eq!(EmissiveFlashSource::white_up_to(1.0), light);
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
