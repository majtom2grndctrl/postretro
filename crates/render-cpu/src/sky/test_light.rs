// One texel's light over packed frames, as the shader adds it up, and how often it turns in a second.
// See: context/plans/in-progress/living-sky/index.md (Limits; Acceptance, Control)

use super::SkyFrame;
use super::frame::{CUT, FADE, SOFT};
use super::reference::helper_keeps;
use super::texel::{OUTSIDE, place, progress};

/// One texel of a layer as an author painted it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct PaintedTexel {
    /// Its place for each of the layer's helpers, in the layer's order.
    pub orders: Vec<u8>,
    pub alpha: u8,
    pub glows: bool,
}

/// What `texel` of layer `at` shows over a sky as bright as `behind`.
fn light(frame: &SkyFrame, at: usize, texel: &PaintedTexel, behind: f32) -> f32 {
    let layer = &frame.layers[at];
    let [first, glows, ..] = layer.helpers.map(|count| count as usize);
    let mut glow = if texel.glows { 2.0 } else { 0.0 };
    let mut hides = f32::from(texel.alpha) / 255.0;
    for (at, &order) in texel.orders.iter().enumerate() {
        let helper = &frame.helpers[first + at];
        let is_visible = at >= glows;
        if layer.has(SOFT) && is_visible && matches!(helper.map[3], FADE | CUT) {
            let gone = if order == OUTSIDE {
                0.0
            } else {
                progress(helper.shift.w, place(order)).clamp(0.0, 1.0)
            };
            hides = (hides - gone).max(0.0);
            glow *= 1.0 - gone;
            continue;
        }
        let kept = helper_keeps(helper, order);
        glow *= kept;
        if is_visible {
            hides *= kept;
        }
    }
    let lit = (layer.flat.x + layer.streak.x) * hides + glow;
    // Coarse enough that rounding is never a turn.
    ((lit + behind * (1.0 - hides)) * 512.0).round()
}

/// The most turns `texel` of layer `at` takes in any second of `frames`, drawn
/// at `rate`, over a dark sky or a bright one.
pub fn most_turns(frames: &[SkyFrame], rate: u32, at: usize, texel: &PaintedTexel) -> u32 {
    [0.0, 4.0]
        .into_iter()
        .map(|behind| {
            let history: Vec<f32> = frames
                .iter()
                .map(|frame| light(frame, at, texel, behind))
                .collect();
            turns(&history, rate as usize)
        })
        .fold(0, u32::max)
}

/// The most opposing changes within any `span` frames of `history`: two make
/// a flash.
pub fn turns(history: &[f32], span: usize) -> u32 {
    // Each stretch one way, with its first move and its last.
    let mut stretches: Vec<(f32, usize, usize)> = Vec::new();
    for (frame, pair) in history.windows(2).enumerate() {
        if pair[0] == pair[1] {
            continue;
        }
        let way = (pair[1] - pair[0]).signum();
        match stretches.last_mut() {
            Some((last, _, end)) if *last == way => *end = frame,
            _ => stretches.push((way, frame, frame)),
        }
    }
    // The fullest second opens on a stretch's last move.
    let from = |index: usize| {
        let end = stretches[index].2;
        let within = |&&(_, first, _): &&(f32, usize, usize)| first < end + span;
        stretches[index..].iter().take_while(within).count() as u32
    };
    (0..stretches.len()).map(from).max().unwrap_or(0)
}

/// How often `history` brightens.
pub fn relit(history: &[f32]) -> usize {
    history.windows(2).filter(|pair| pair[0] < pair[1]).count()
}
