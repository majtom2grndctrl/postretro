// A sky's images as PNG files, for this crate's tests.
// See: context/lib/testing_guide.md

use std::cell::Cell;
use std::collections::BTreeMap;
use std::io;

/// PNGs by name, and how often each was opened.
#[derive(Default)]
pub struct Files {
    pub pngs: BTreeMap<String, Vec<u8>>,
    pub reads: Cell<usize>,
}

impl Files {
    pub fn with(mut self, name: &str, png: Vec<u8>) -> Self {
        self.pngs.insert(name.to_owned(), png);
        self
    }
}

impl crate::SkyImageFiles for Files {
    fn read(&self, name: &str) -> io::Result<Option<Vec<u8>>> {
        self.reads.set(self.reads.get() + 1);
        match self.pngs.get(name) {
            Some(png) if png == b"locked" => Err(io::Error::other("locked")),
            png => Ok(png.cloned()),
        }
    }
}

/// A PNG of `colour` whose raw texels, row by row, are `bytes`.
pub fn png(colour: png::ColorType, width: u32, height: u32, bytes: &[u8]) -> Vec<u8> {
    let mut file = Vec::new();
    let mut encoder = png::Encoder::new(&mut file, width, height);
    encoder.set_color(colour);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(bytes).unwrap();
    writer.finish().unwrap();
    file
}

pub fn rgba(width: u32, height: u32, texel: impl Fn(u32, u32) -> [u8; 4]) -> Vec<u8> {
    let bytes: Vec<u8> = (0..height)
        .flat_map(|y| (0..width).map(move |x| (x, y)))
        .flat_map(|(x, y)| texel(x, y))
        .collect();
    png(png::ColorType::Rgba, width, height, &bytes)
}

/// An order map from shade and alpha.
pub fn order(width: u32, height: u32, texel: impl Fn(u32, u32) -> [u8; 2]) -> Vec<u8> {
    let bytes: Vec<u8> = (0..height)
        .flat_map(|y| (0..width).map(move |x| (x, y)))
        .flat_map(|(x, y)| texel(x, y))
        .collect();
    png(png::ColorType::GrayscaleAlpha, width, height, &bytes)
}
