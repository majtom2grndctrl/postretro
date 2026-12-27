// What a tile says of its frame, and how it is written.
// See: context/lib/rendering_pipeline.md §7.8

use std::fmt;

use super::digits::{GLYPH, glyph};

/// Sheet pixels to a side of one pixel of a glyph.
const SCALE: u32 = 3;
/// From one glyph's left edge to the next one's.
const ADVANCE: u32 = (GLYPH[0] + 1) * SCALE;
/// Above and below the text, and before it.
const MARGIN: u32 = 4;
/// The height of the strip a label has to itself.
pub(super) const LABEL_HEIGHT: u32 = GLYPH[1] * SCALE + 2 * MARGIN;

/// Which moment of the run a frame shows: `88`, or `88 1/4` a quarter of the way
/// from tick 88 to 89.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::observability::capture_run::video) struct FrameLabel {
    pub(in crate::observability::capture_run::video) tick: u32,
    /// How far past `tick`, as a numerator and a denominator.
    pub(in crate::observability::capture_run::video) past: Option<(u32, u32)>,
}

impl fmt::Display for FrameLabel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.tick)?;
        match self.past {
            Some((part, whole)) => write!(f, " {part}/{whole}"),
            None => Ok(()),
        }
    }
}

/// The pixels of `label`, from the top left of its strip.
pub(super) fn ink(label: FrameLabel) -> Vec<[u32; 2]> {
    let mut ink = Vec::new();
    for (place, character) in (0..).zip(label.to_string().chars()) {
        let rows = glyph(character);
        for y in 0..GLYPH[1] * SCALE {
            let row = rows[(y / SCALE) as usize];
            ink.extend(
                (0..GLYPH[0] * SCALE)
                    .filter(|x| row >> (GLYPH[0] - 1 - x / SCALE) & 1 == 1)
                    .map(|x| [MARGIN + place * ADVANCE + x, MARGIN + y]),
            );
        }
    }
    ink
}

#[cfg(test)]
pub(super) mod tests {
    use super::super::layout::TILE_WIDTH;
    use super::*;

    fn label(tick: u32, past: Option<(u32, u32)>) -> FrameLabel {
        FrameLabel { tick, past }
    }

    /// The text whose ink is `ink`, read back glyph by glyph.
    pub(in super::super) fn read(ink: &[[u32; 2]]) -> String {
        let inked = |place: u32, x: u32, y: u32| {
            ink.contains(&[MARGIN + place * ADVANCE + x * SCALE, MARGIN + y * SCALE])
        };
        let written = (0..TILE_WIDTH / ADVANCE).map(|place| {
            "0123456789/ "
                .chars()
                .find(|&character| {
                    let rows = glyph(character);
                    (0..GLYPH[1]).all(|y| {
                        (0..GLYPH[0]).all(|x| {
                            let bit = rows[y as usize] >> (GLYPH[0] - 1 - x) & 1 == 1;
                            bit == inked(place, x, y)
                        })
                    })
                })
                .expect("the ink is a character of a label")
        });
        written.collect::<String>().trim_end().to_string()
    }

    #[test]
    fn label_names_a_whole_tick_and_a_moment_after_one() {
        for (label, text) in [
            (label(0, None), "0"),
            (label(1_234_567_890, None), "1234567890"),
            (label(88, Some((1, 4))), "88 1/4"),
            (label(119, Some((59, 60))), "119 59/60"),
        ] {
            assert_eq!(label.to_string(), text);
            assert_eq!(read(&ink(label)), text, "what is drawn");
        }
    }

    #[test]
    fn longest_label_stays_inside_its_strip() {
        let ink = ink(label(u32::MAX, Some((59, 60))));
        assert!(
            ink.iter().all(|&[x, y]| x < TILE_WIDTH && y < LABEL_HEIGHT),
            "a label runs into the next tile"
        );
    }
}
