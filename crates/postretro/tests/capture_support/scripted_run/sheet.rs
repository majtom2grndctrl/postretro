// A contact sheet, taken apart as the engine's `video/sheet/layout.rs` lays it out.

use std::fs;
use std::path::Path;

use image::{RgbaImage, imageops};

use crate::support::load_capture_rgba;

const TILE_WIDTH: u32 = 320;
const LABEL_HEIGHT: u32 = 29;
const GAP: u32 = 4;

pub(crate) struct Sheet {
    pub(crate) png: Vec<u8>,
    pub(crate) image: RgbaImage,
    picture_height: u32,
}

impl Sheet {
    /// The sheet at `path`, of a video whose frames are `width` by `height`.
    pub(crate) fn read(path: &Path, [width, height]: [u32; 2]) -> Self {
        Self {
            png: fs::read(path).expect("the engine wrote the sheet"),
            image: load_capture_rgba(path),
            picture_height: (TILE_WIDTH * height + width / 2) / width,
        }
    }

    /// The picture of tile `index`, without its label.
    pub(crate) fn picture(&self, index: u32) -> RgbaImage {
        let columns = (self.image.width() - GAP) / (TILE_WIDTH + GAP);
        let row_pitch = self.picture_height + LABEL_HEIGHT + GAP;
        let [left, top] = [
            GAP + index % columns * (TILE_WIDTH + GAP),
            GAP + index / columns * row_pitch,
        ];
        assert!(top + self.picture_height <= self.image.height());
        imageops::crop_imm(&self.image, left, top, TILE_WIDTH, self.picture_height).to_image()
    }
}
