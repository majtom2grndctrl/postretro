// One thing in a picture, where it shows on black.

use std::ops::Range;

use image::{RgbaImage, imageops};

use super::shot::{Hue, Shot};

/// The part of a picture that holds one thing alone.
pub(crate) struct Part {
    pub(crate) what: &'static str,
    x: Range<u32>,
    y: Range<u32>,
}

impl Part {
    pub(crate) const fn new(what: &'static str, x: Range<u32>, y: Range<u32>) -> Self {
        Self { what, x, y }
    }

    pub(crate) fn of(&self, shot: &Shot) -> RgbaImage {
        let [width, height] = [&self.x, &self.y].map(|side| side.end - side.start);
        imageops::crop_imm(&shot.image, self.x.start, self.y.start, width, height).to_image()
    }

    /// Its pixels of `hue`.
    pub(crate) fn hue(&self, shot: &Shot, hue: Hue) -> Vec<[u32; 2]> {
        let mut pixels = shot.hue(hue);
        pixels.retain(|[x, y]| self.x.contains(x) && self.y.contains(y));
        pixels
    }

    /// Asserts that each of `shots` shows the thing, and none as the one before.
    #[track_caller]
    pub(crate) fn assert_moves(&self, shots: &[Shot]) {
        /// Of 255, and fewer pixels than the smallest thing measured covers.
        const SEEN: (u8, usize) = (20, 40);
        for pair in shots.windows(2) {
            let [before, now] = [0, 1].map(|index| self.of(&pair[index]));
            let seen = now
                .pixels()
                .filter(|pixel| pixel.0[..3].iter().any(|channel| *channel > SEEN.0))
                .count();
            let (what, tick) = (self.what, pair[1].frame.tick);
            assert!(seen >= SEEN.1, "{seen} pixels of {what} by tick {tick}");
            assert!(before != now, "{what} holds still by tick {tick}");
        }
    }
}
