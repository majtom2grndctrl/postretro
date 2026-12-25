//! `text_shadow_scenarios`: the first frame of 40, 1,000 and 300 distinct
//! letters, settled frames and moving damage numbers, shadow on and off, and
//! the memory the shadows hold after them.
//!
//! See: context/lib/rendering_pipeline.md §12

use postretro_memory::RowState;
use postretro_ui::UiTextShadow;

use super::rig::{Bench, FORMAT, Sample, median_added, ms, report};
use super::{PASSES, SHADOW, SIZE_NUDGE, WARMUP_ROUNDS, WIDEST};
use crate::render::ui::UiPass;
use crate::render::ui::text::UiTextRenderer;
use crate::render::ui::text_test_fixtures::{HUD_SIZE, Screen};

fn line_out(bench: &Bench, name: &str, on: &[Sample], off: &[Sample], built: &[u32]) {
    let mut built = built.to_vec();
    built.sort_unstable();
    println!(
        "== {name}: {} samples per arm, masks built per frame {}..{}",
        on.len(),
        built[0],
        built[built.len() - 1]
    );
    report(
        "CPU encode+finish+submit",
        on,
        off,
        |s| ms(s.frame_thread()),
    );
    bench.report_gpu(on, off);
}

#[test]
#[ignore = "measurement: finished-screen shadow costs, on against off"]
fn text_shadow_scenarios() {
    let Some(mut bench) = Bench::new("text_shadow_scenarios") else {
        return;
    };
    let mut verdict = (0.0, 0.0);
    // First frame: every letter new to the atlases.
    let first = [
        ("first frame, 40 letters, default", Screen::Hud40, SHADOW),
        (
            "first frame, 1000 letters, default",
            Screen::Tracker1000,
            SHADOW,
        ),
        (
            "first frame, 300 distinct, default",
            Screen::Distinct300,
            SHADOW,
        ),
        (
            "first frame, 300 distinct, widest",
            Screen::Distinct300,
            WIDEST,
        ),
    ];
    for (name, screen, style) in first {
        let (mut on, mut off, mut built) = (Vec::new(), Vec::new(), Vec::new());
        let mut size = HUD_SIZE;
        // A screen of 300 distinct letters fills the atlas in a few frames, so
        // each of its samples takes a fresh pass, warmed by the 40-letter screen.
        let fresh = matches!(screen, Screen::Distinct300);
        let (passes, rounds, warmup) = if fresh {
            (30, 1, 0)
        } else {
            (PASSES, WARMUP_ROUNDS + 5, WARMUP_ROUNDS)
        };
        for index in 0..passes {
            let mut pass = UiPass::new(&bench.ctx.device, &bench.ctx.queue, FORMAT);
            for round in 0..rounds {
                let mut arm = |bench: &mut Bench, shadow: Option<UiTextShadow>| {
                    size += SIZE_NUDGE;
                    if fresh {
                        pass = UiPass::new(&bench.ctx.device, &bench.ctx.queue, FORMAT);
                        size += SIZE_NUDGE;
                        bench.draw(&mut pass, Screen::Hud40.texts(size + 40.0, 0, shadow));
                    }
                    bench.draw(&mut pass, screen.texts(size, 0, shadow))
                };
                let (a, b) = if (round + index) % 2 == 0 {
                    let a = arm(&mut bench, Some(style));
                    (a, arm(&mut bench, None))
                } else {
                    let b = arm(&mut bench, None);
                    (arm(&mut bench, Some(style)), b)
                };
                if round >= warmup {
                    on.push(a.0);
                    built.push(a.1);
                    off.push(b.0);
                }
            }
        }
        line_out(&bench, name, &on, &off, &built);
        if screen == Screen::Hud40 {
            verdict = (
                median_added(&on, &off, Sample::frame_thread),
                median_added(&on, &off, Sample::gpu),
            );
        }
    }

    // Settled and moving screens: one pass per arm, so each keeps its cache.
    let running = [
        ("settled, 40 letters", Screen::Hud40, false),
        ("settled, 1000 letters", Screen::Tracker1000, false),
        ("damage numbers moving", Screen::Damage, true),
    ];
    for (name, screen, moves) in running {
        let mut with = UiPass::new(&bench.ctx.device, &bench.ctx.queue, FORMAT);
        let mut without = UiPass::new(&bench.ctx.device, &bench.ctx.queue, FORMAT);
        let (mut on, mut off, mut built, mut spans) = (Vec::new(), Vec::new(), Vec::new(), 0u32);
        for frame in 0..320u32 {
            let step = if moves { frame } else { 0 };
            let a = bench.draw(&mut with, screen.texts(HUD_SIZE, step, Some(SHADOW)));
            let b = bench.draw(&mut without, screen.texts(HUD_SIZE, step, None));
            if frame >= 20 {
                on.push(a.0);
                off.push(b.0);
                built.push(a.1);
                spans += a.2;
            }
        }
        line_out(&bench, name, &on, &off, &built);
        println!(
            "  text spans prepared per frame          {:.2}",
            f64::from(spans) / on.len() as f64
        );
    }
    report_memory(&mut bench);
    bench.verdict(verdict.0, verdict.1);
}

/// One line: what the shadows hold once one pass has drawn every screen above,
/// from the device's memory ledger, and the letter atlas's starting size.
fn report_memory(bench: &mut Bench) {
    let mut pass = UiPass::new(&bench.ctx.device, &bench.ctx.queue, FORMAT);
    for (screen, style) in [
        (Screen::Hud40, SHADOW),
        (Screen::Tracker1000, SHADOW),
        (Screen::Distinct300, SHADOW),
        (Screen::Distinct300, WIDEST),
        (Screen::Damage, SHADOW),
    ] {
        bench.draw(&mut pass, screen.texts(HUD_SIZE, 0, Some(style)));
    }
    let rows = bench.ctx.device.ledger().snapshot().rows;
    let held = |kind: &[&str]| -> u64 {
        rows.iter()
            .filter(|row| row.state == RowState::Live)
            .filter(|row| {
                row.row.label.as_deref().is_some_and(|label| {
                    label.starts_with("UI Text Shadow") && kind.iter().any(|k| label.ends_with(k))
                })
            })
            .map(|row| row.row.bytes)
            .sum()
    };
    let letters = UiTextRenderer::letter_atlas_starting_size_for_test(&bench.ctx.device);
    println!(
        "MEMORY, bytes held: shadow atlas {}, scratch {}, upload buffers {}, \
         instance buffers {}; letter atlas starts at {letters}x{letters}, {} bytes",
        held(&["Atlas"]),
        held(&["Scratch"]),
        held(&["Coverage Buffer", "Tile Buffer"]),
        held(&["Instance Buffer"]),
        u64::from(letters) * u64::from(letters),
    );
}
