//! Measurement helper: how many different shadowed letters fit the shadow atlas
//! at 4K, and what a screen close to that many costs while a counter changes.
//!
//! Run: cargo test --release -p postretro-renderer --lib text_shadow_near_limit \
//!        -- --ignored --nocapture --test-threads=1
//!
//! See: context/lib/ui.md §5

use postretro_ui::{UiText, UiTextShadow};

use super::UiPass;
use super::text_prepare_gate_test::text;
use super::text_shadow_checkpoint::{
    Bench, FORMAT, HUD_SIZE, SHADOW, VIEWPORT, WIDEST, ms, spread,
};
use super::tree::UiDrawData;

const FRAMES: u32 = 300;
/// Letters that differ only in size, by too little to change a tile.
const SIZE_NUDGE: f32 = 0.002;
/// Letters no font joins into one, so each has its own mask.
const LETTERS: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
const ROW: usize = LETTERS.len();

/// `count` letters, no two sharing a mask, cut to a sliver so that a software
/// GPU spends little on them.
fn still(count: usize, shadow: UiTextShadow) -> UiDrawData {
    let mut draw = UiDrawData::default();
    draw.set_clip(Some([0.0, 100.0, VIEWPORT[0] as f32, 2.0]));
    for first in (0..count).step_by(ROW) {
        let content = &LETTERS[..ROW.min(count - first)];
        let size = HUD_SIZE + SIZE_NUDGE * (first / ROW) as f32;
        draw.push_text(UiText {
            shadow: Some(shadow),
            ..text(content, [60.0, 70.0], size)
        });
    }
    draw
}

#[derive(Debug, Clone, Copy)]
enum Counter {
    /// Ten digits at one size.
    Digits,
    /// A new size every frame, so no digit is ever known.
    Growing,
}

impl Counter {
    fn at(self, frame: u32, shadow: UiTextShadow) -> UiDrawData {
        let size = match self {
            Counter::Digits => HUD_SIZE + 1.0,
            Counter::Growing => HUD_SIZE + 1.0 + SIZE_NUDGE * frame as f32,
        };
        let mut draw = UiDrawData::default();
        let value = (1023 + frame * 37).to_string();
        draw.push_text(UiText {
            shadow: Some(shadow),
            ..text(&value, [60.0, 1200.0], size)
        });
        draw
    }
}

/// Whether `count` letters all get a mask in a fresh atlas.
fn fits(bench: &mut Bench, count: usize, shadow: UiTextShadow) -> bool {
    let mut pass = UiPass::new(&bench.ctx.device, &bench.ctx.queue, FORMAT);
    let (_, built, _) = bench.draw_layers(&mut pass, &[still(count, shadow)]);
    built as usize == count
}

fn most_that_fit(bench: &mut Bench, shadow: UiTextShadow) -> usize {
    let (mut fit, mut over) = (1, 2);
    while fits(bench, over, shadow) {
        (fit, over) = (over, over * 2);
    }
    while over - fit > 1 {
        let middle = (fit + over) / 2;
        if fits(bench, middle, shadow) {
            fit = middle;
        } else {
            over = middle;
        }
    }
    fit
}

#[test]
#[ignore = "measurement: letters that fit the shadow atlas, and the cost of a counter near that many"]
fn text_shadow_near_limit() {
    let Some(mut bench) = Bench::new("text_shadow_near_limit") else {
        return;
    };
    for (name, shadow) in [("default", SHADOW), ("widest", WIDEST)] {
        let most = most_that_fit(&mut bench, shadow);
        println!("== {name}: {most} different letters fit at {HUD_SIZE} px");
        for percent in [80, 85, 90, 95] {
            for counter in [Counter::Digits, Counter::Growing] {
                let count = most * percent / 100;
                let mut pass = UiPass::new(&bench.ctx.device, &bench.ctx.queue, FORMAT);
                let screen = still(count, shadow);
                let (mut ordinary, mut repacking) = (Vec::new(), Vec::new());
                let mut rebuilt = Vec::new();
                let (mut trials, mut evictions) = (0, 0);
                for frame in 0..FRAMES + 1 {
                    let effort = |pass: &mut UiPass| {
                        let shadows = pass.text_for_test().shadows_for_test();
                        shadows.effort_for_test()
                    };
                    let before = effort(&mut pass);
                    let layers = [screen.clone(), counter.at(frame, shadow)];
                    let (sample, built, _) = bench.draw_layers(&mut pass, &layers);
                    if frame == 0 {
                        continue;
                    }
                    let after = effort(&mut pass);
                    trials += after.trials - before.trials;
                    evictions += after.evictions - before.evictions;
                    if after.repacks > before.repacks {
                        repacking.push(ms(sample.frame_thread()));
                        rebuilt.push(f64::from(built));
                    } else {
                        ordinary.push(ms(sample.frame_thread()));
                    }
                }
                print!(
                    "  {percent}% ({count}), {counter:?}: {} of {FRAMES} frames repack, \
                     {trials} trials, {evictions} evictions",
                    repacking.len()
                );
                if repacking.is_empty() || ordinary.is_empty() {
                    println!();
                    continue;
                }
                let usual = spread(ordinary)[1];
                let [low, mid, high] = spread(repacking).map(|cost| cost - usual);
                let [fewest, masks, greatest] = spread(rebuilt);
                println!(
                    "; masks built {masks} ({fewest} to {greatest}); \
                     CPU ADDED {mid:.3} ms ({low:.3} to {high:.3}) over {usual:.3}"
                );
            }
        }
    }
}
