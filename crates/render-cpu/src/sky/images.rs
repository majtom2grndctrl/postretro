// Where a level's sky images lie on the GPU: 8 by 8 blocks in shared texture arrays, by format.
// See: context/lib/rendering_pipeline.md §7.3b · context/lib/resource_management.md §4.9

//! Sixteen layers of several images each cannot bind a texture apiece, and no
//! one texture holds an 8192-wide image beside an 8192-tall one without a page
//! nobody can afford. So an image is cut into blocks, laid one after another,
//! and a texel's address is arithmetic: no table to read, and texels that are
//! neighbours on the image stay neighbours in memory.
//!
//! The layout is known before any image is decoded, so an upload can lay each
//! as it comes and let it go.

use postretro_level_format::sky::{SkyImage, SkyImageFormat, SkySection};

use super::description::LevelSky;

/// A block's side in texels, and a skip map's tile.
pub const BLOCK: u32 = postretro_level_format::sky::SKIP_TILE;
/// Blocks along a page's side. The shader's shifts are its logarithm.
const PAGE_BLOCKS: u32 = 256;
const PAGE_TEXELS: u32 = PAGE_BLOCKS * BLOCK;
/// The block address of an image that is absent.
pub const NO_IMAGE: u32 = u32::MAX;

/// Every image format, each in an atlas of its own, in this order.
pub const FORMATS: [SkyImageFormat; 3] = [
    SkyImageFormat::Colour,
    SkyImageFormat::Normal,
    SkyImageFormat::Order,
];

/// The texture array one format's images share. Never empty: a level with no
/// such image holds one row of blocks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AtlasSize {
    pub width: u32,
    pub height: u32,
    pub pages: u32,
}

impl AtlasSize {
    fn holding(blocks: u32) -> Self {
        let pages = blocks.div_ceil(PAGE_BLOCKS * PAGE_BLOCKS).max(1);
        // One page is only as tall as its blocks need; pages of an array share
        // a size, so a second makes them all whole.
        let height = match pages {
            1 => blocks.div_ceil(PAGE_BLOCKS).max(1) * BLOCK,
            _ => PAGE_TEXELS,
        };
        Self {
            width: PAGE_TEXELS,
            height,
            pages,
        }
    }

    fn texels(self) -> usize {
        self.width as usize * self.height as usize * self.pages as usize
    }

    fn offset(self, [x, y, page]: [u32; 3]) -> usize {
        let row = page as usize * self.height as usize + y as usize;
        row * self.width as usize + x as usize
    }
}

/// Where the block numbered `block` starts: column, row, page.
fn block_address(block: u32) -> [u32; 3] {
    [
        block % PAGE_BLOCKS * BLOCK,
        block / PAGE_BLOCKS % PAGE_BLOCKS * BLOCK,
        block / (PAGE_BLOCKS * PAGE_BLOCKS),
    ]
}

/// Where a texel lies in its atlas: column, row, page.
pub fn texel_address(first_block: u32, image_width: u32, x: u32, y: u32) -> [u32; 3] {
    let block = first_block + (y / BLOCK) * image_width.div_ceil(BLOCK) + x / BLOCK;
    let [left, top, page] = block_address(block);
    [left + x % BLOCK, top + y % BLOCK, page]
}

/// Neighbouring blocks of one image in one row of its atlas, one block high.
#[derive(Debug, Clone, Copy)]
pub struct BlockRun<'a> {
    /// Column, row and page of its top left texel.
    pub at: [u32; 3],
    pub width: u32,
    /// Rows tightly packed. A block's texels past its image's edge are 0.
    pub bytes: &'a [u8],
}

/// Where every image of a level's skies goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageLayout {
    atlases: [AtlasSize; FORMATS.len()],
    /// Parallel to the section's images.
    first_blocks: Vec<u32>,
}

impl ImageLayout {
    /// Room for every image `section` may decode, at the size each declares.
    /// None past the level's bound gets any, so no false size costs memory.
    pub fn of(section: &SkySection) -> Self {
        let mut blocks = [0; FORMATS.len()];
        let first_blocks = section
            .images
            .iter()
            .zip(section.images_in_bound())
            .map(|(image, in_bound)| {
                if !in_bound {
                    return NO_IMAGE;
                }
                let next = &mut blocks[image.format as usize];
                let first = *next;
                let [width, height] = [image.width, image.height].map(u32::from);
                *next += width.div_ceil(BLOCK) * height.div_ceil(BLOCK);
                first
            })
            .collect();
        Self {
            atlases: blocks.map(AtlasSize::holding),
            first_blocks,
        }
    }

    pub fn atlas(&self, format: SkyImageFormat) -> AtlasSize {
        self.atlases[format as usize]
    }

    /// The first block of `image`, [`NO_IMAGE`] for none.
    pub fn first_block(&self, image: Option<u16>) -> u32 {
        image
            .and_then(|image| self.first_blocks.get(usize::from(image)))
            .map_or(NO_IMAGE, |&first| first)
    }

    /// Hands `put` the image at `index` of the section's table, a run of
    /// blocks at a time: at most one atlas row, so whoever stages them needs
    /// little beside the image.
    pub fn lay(&self, index: u16, image: &SkyImage, mut put: impl FnMut(BlockRun<'_>)) {
        let first = self.first_block(Some(index));
        if first == NO_IMAGE {
            return;
        }
        let size = image.format.texel_bytes();
        let across = image.width.div_ceil(BLOCK);
        let blocks = across * image.height.div_ceil(BLOCK);
        let mut rows = Vec::new();
        let mut next = 0;
        while next < blocks {
            let at = first + next;
            let run = (PAGE_BLOCKS - at % PAGE_BLOCKS).min(blocks - next);
            let row = (run * BLOCK) as usize * size;
            rows.clear();
            rows.resize(row * BLOCK as usize, 0);
            for step in 0..run {
                let block = next + step;
                let [left, top] = [block % across * BLOCK, block / across * BLOCK];
                let wide = BLOCK.min(image.width - left) as usize * size;
                for down in 0..BLOCK.min(image.height - top) {
                    let from = ((top + down) * image.width + left) as usize * size;
                    let to = down as usize * row + (step * BLOCK) as usize * size;
                    rows[to..to + wide].copy_from_slice(&image.bytes[from..from + wide]);
                }
            }
            put(BlockRun {
                at: block_address(at),
                width: run * BLOCK,
                bytes: &rows,
            });
            next += run;
        }
    }
}

/// The three textures' own bytes, for the CPU reference: what an upload of the
/// same section leaves on the GPU.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackedImages {
    pub layout: ImageLayout,
    atlases: [Vec<u8>; FORMATS.len()],
}

impl PackedImages {
    /// Every image of `section`, laid as the renderer lays it, and the skies
    /// that read them.
    pub fn read(section: &SkySection) -> (LevelSky, Self) {
        let layout = ImageLayout::of(section);
        let mut atlases =
            FORMATS.map(|format| vec![0; layout.atlas(format).texels() * format.texel_bytes()]);
        let sky = LevelSky::read(section, |index, image| {
            let (atlas, size) = (layout.atlas(image.format), image.format.texel_bytes());
            let bytes = &mut atlases[image.format as usize];
            layout.lay(index, image, |run| {
                let row = run.width as usize * size;
                for (down, texels) in (0..).zip(run.bytes.chunks_exact(row)) {
                    let [x, y, page] = run.at;
                    let at = atlas.offset([x, y + down, page]) * size;
                    bytes[at..at + row].copy_from_slice(texels);
                }
            });
        });
        (sky, Self { layout, atlases })
    }

    /// One texture's bytes, rows tight and page after page.
    pub fn bytes(&self, format: SkyImageFormat) -> &[u8] {
        &self.atlases[format as usize]
    }

    /// The bytes the shader's integer fetch reads.
    pub fn fetch(
        &self,
        format: SkyImageFormat,
        first_block: u32,
        image_width: u32,
        [x, y]: [u32; 2],
    ) -> &[u8] {
        let size = format.texel_bytes();
        let address = texel_address(first_block, image_width, x, y);
        let at = self.layout.atlas(format).offset(address) * size;
        &self.atlases[format as usize][at..at + size]
    }
}

#[cfg(test)]
#[path = "images_tests.rs"]
mod tests;
