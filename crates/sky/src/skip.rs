// Which 8 by 8 tiles of a layer's image can show nothing, and which let nothing through.
// See: context/lib/resource_management.md §4.9

//! A tile says only whether it can show. It never says when, or what it is.
//!
//! The facts are gathered one image at a time, so a bake holds one decoded
//! image whatever a layer reads.

use postretro_level_format::sky::{
    ORDER_OUTSIDE, SKIP_EMPTY, SKIP_MIXED, SKIP_SOLID, SKIP_TILE, SkyImage,
};

/// What is known so far of each tile of one layer.
///
/// Leave out what the image alone cannot settle: a `visible` or a streak on an
/// overhead layer is fixed in the sky, not on the image, and is tested as the
/// layer is drawn. The ends of a drifting horizon layer are thinned there too, so
/// a solid tile need not hide all behind it.
#[derive(Debug, Clone)]
pub struct SkipMap {
    size: [u32; 2],
    tiles: Vec<Tile>,
}

#[derive(Debug, Clone, Copy)]
struct Tile {
    shows: bool,
    solid: bool,
}

impl SkipMap {
    pub fn new(colour: &SkyImage) -> Self {
        let tiles = colour.width.div_ceil(SKIP_TILE) as usize;
        let rows = colour.height.div_ceil(SKIP_TILE) as usize;
        let untouched = Tile {
            shows: false,
            solid: true,
        };
        let mut map = Self {
            size: [colour.width, colour.height],
            tiles: vec![untouched; tiles * rows],
        };
        map.each(colour, |tile, texel| {
            tile.shows |= texel[3] > 0;
            tile.solid &= texel[3] == u8::MAX;
        });
        map
    }

    /// The layer's glow image: any texel of it that is not black can show.
    pub fn glow(&mut self, glow: &SkyImage) {
        self.each(glow, |tile, texel| {
            tile.shows |= texel[..3].iter().any(|&channel| channel > 0);
        });
    }

    /// An order map lying on the image, of a streak with no glow image under
    /// it: the map alone says where it lights.
    pub fn streak(&mut self, order: &SkyImage) {
        self.each(order, |tile, texel| tile.shows |= texel[0] != ORDER_OUTSIDE);
    }

    /// An order map lying on the image that can hide what it paints.
    pub fn hides(&mut self, order: &SkyImage) {
        self.each(order, |tile, texel| tile.solid &= texel[0] == ORDER_OUTSIDE);
    }

    /// A helper with no order map that can hide every texel together.
    pub fn hides_all(&mut self) {
        self.tiles.iter_mut().for_each(|tile| tile.solid = false);
    }

    /// Runs `see` over every texel of the layer with the texel of `image` under
    /// its middle.
    fn each(&mut self, image: &SkyImage, see: impl Fn(&mut Tile, &[u8])) {
        let [width, height] = self.size;
        let across = width.div_ceil(SKIP_TILE) as usize;
        let under = |at: u32, of: u32, size: u32| {
            ((2 * u64::from(at) + 1) * u64::from(size) / (2 * u64::from(of))) as u32
        };
        for y in 0..height {
            let row = (y / SKIP_TILE) as usize * across;
            let image_y = under(y, height, image.height);
            for x in 0..width {
                let tile = &mut self.tiles[row + (x / SKIP_TILE) as usize];
                see(tile, image.texel(under(x, width, image.width), image_y));
            }
        }
    }

    /// One class per tile, row by row from the image's top left.
    pub fn classes(&self) -> Vec<u8> {
        let class = |tile: &Tile| match (tile.shows, tile.solid) {
            (false, _) => SKIP_EMPTY,
            (true, true) => SKIP_SOLID,
            (true, false) => SKIP_MIXED,
        };
        self.tiles.iter().map(class).collect()
    }
}

#[cfg(test)]
#[path = "skip_tests.rs"]
mod tests;
