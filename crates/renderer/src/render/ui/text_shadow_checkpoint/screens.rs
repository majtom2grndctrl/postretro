//! What the shadow measurements draw: the frame's size, the two shadow styles,
//! and the brief's screens.

use postretro_ui::{UiText, UiTextShadow};

use crate::render::ui::text_prepare_gate_test::text;

pub(in crate::render::ui) const VIEWPORT: [u32; 2] = [3840, 2160];
pub(super) const LETTERS: [&str; 4] = ["ABCDEFGHIJ", "KLMNOPQRST", "UVWXYZabde", "0123456789"];
pub(super) const LETTER_COUNT: u32 = 40;
/// 18 logical px at 4K's UI scale of 3, as is the shadow.
pub(in crate::render::ui) const HUD_SIZE: f32 = 54.0;
pub(super) const SIZE_NUDGE: f32 = 0.005;
pub(in crate::render::ui) const SHADOW: UiTextShadow = UiTextShadow {
    color: [0.0, 0.0, 0.0, 0.9],
    outline: 3.0,
    blur: 12.0,
    offset: [0.0, 0.0],
    strength: 1.6,
};

/// The widest style the limits allow, at 4K's UI scale of 3.
pub(in crate::render::ui) const WIDEST: UiTextShadow = UiTextShadow {
    color: [0.0, 0.0, 0.0, 0.9],
    outline: 24.0,
    blur: 96.0,
    offset: [0.0, 0.0],
    strength: 4.0,
};

#[derive(Clone, Copy, PartialEq)]
pub(in crate::render::ui) enum Screen {
    /// The 40-letter HUD screen.
    Hud40,
    /// 1,000 letters in 20 rows of 50, a long mission tracker.
    Tracker1000,
    /// 300 different letter-and-size pairs, so none shares a mask.
    Distinct300,
    /// 30 damage numbers drifting upward, five changing value each frame.
    Damage,
}

impl Screen {
    pub(in crate::render::ui) fn texts(
        self,
        size_base: f32,
        step: u32,
        shadow: Option<UiTextShadow>,
    ) -> Vec<UiText> {
        let line = |content: String, x: f32, y: f32, size: f32| UiText {
            shadow,
            ..text(&content, [x, y], size)
        };
        let printable: Vec<char> = ('!'..='~').collect();
        match self {
            Screen::Hud40 => LETTERS
                .iter()
                .enumerate()
                .map(|(row, s)| line((*s).into(), 120.0, 120.0 + 90.0 * row as f32, size_base))
                .collect(),
            Screen::Tracker1000 => (0..20)
                .map(|row| {
                    let s: String = (0..50)
                        .map(|c| printable[(row * 50 + c) % printable.len()])
                        .collect();
                    line(s, 120.0, 60.0 + 100.0 * row as f32, size_base)
                })
                .collect(),
            Screen::Distinct300 => (0..6)
                .map(|row| {
                    let s: String = printable.iter().skip(row % 2 * 40).take(50).collect();
                    line(
                        s,
                        60.0,
                        100.0 + 300.0 * row as f32,
                        size_base + 4.0 * row as f32,
                    )
                })
                .collect(),
            Screen::Damage => (0..30u32)
                .map(|i| {
                    let value = if i < 5 {
                        100 + (step * 7 + i * 13) % 900
                    } else {
                        100 + i * 29
                    };
                    let x = 200.0 + 340.0 * (i % 10) as f32;
                    let y = 1500.0 - 400.0 * (i / 10) as f32 - (step % 60) as f32 * 3.25;
                    line(value.to_string(), x, y, size_base)
                })
                .collect(),
        }
    }
}
