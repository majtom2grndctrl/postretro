// A level's sky images packed for the GPU: 8 by 8 blocks in shared texture arrays, by format.
// See: context/plans/in-progress/living-sky-contract.md (Draw)

//! Sixteen layers of several images each cannot bind a texture apiece, and no
//! one texture holds an 8192-wide image beside an 8192-tall one without a page
//! nobody can afford. So an image is cut into blocks, laid one after another,
//! and a texel's address is arithmetic: no table to read, and texels that are
//! neighbours on the image stay neighbours in memory.

use super::description::{SkyImage, SkyImageFormat};

/// A block's side in texels, and a skip map's tile.
pub const BLOCK: u32 = 8;
/// Blocks along a page's side. The shader's shifts are its logarithm.
const PAGE_BLOCKS: u32 = 256;
const PAGE_TEXELS: u32 = PAGE_BLOCKS * BLOCK;
/// The block address of an image that is absent.
pub const NO_IMAGE: u32 = u32::MAX;

/// One format's images, as the texture array that holds them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockAtlas {
    pub format: SkyImageFormat,
    /// Texels, never 0: a level with no such image holds one empty block row.
    pub width: u32,
    pub height: u32,
    pub pages: u32,
    /// Page by page, rows tightly packed.
    pub bytes: Vec<u8>,
}

/// Where a texel lies in its atlas: column, row, page.
pub fn texel_address(first_block: u32, image_width: u32, x: u32, y: u32) -> [u32; 3] {
    let block = first_block + (y / BLOCK) * image_width.div_ceil(BLOCK) + x / BLOCK;
    [
        (block % PAGE_BLOCKS) * BLOCK + x % BLOCK,
        (block / PAGE_BLOCKS % PAGE_BLOCKS) * BLOCK + y % BLOCK,
        block / (PAGE_BLOCKS * PAGE_BLOCKS),
    ]
}

impl BlockAtlas {
    fn pack(format: SkyImageFormat, images: &[SkyImage], first_blocks: &mut [u32]) -> Self {
        let mut blocks = 0;
        for (image, first) in images.iter().zip(first_blocks.iter_mut()) {
            if image.format == format {
                *first = blocks;
                blocks += image.width.div_ceil(BLOCK) * image.height.div_ceil(BLOCK);
            }
        }
        let pages = blocks.div_ceil(PAGE_BLOCKS * PAGE_BLOCKS).max(1);
        // One page is only as tall as its blocks need; pages of an array share
        // a size, so a second makes them all whole.
        let height = match pages {
            1 => blocks.div_ceil(PAGE_BLOCKS).max(1) * BLOCK,
            _ => PAGE_TEXELS,
        };
        let size = format.texel_bytes();
        let mut atlas = Self {
            format,
            width: PAGE_TEXELS,
            height,
            pages,
            bytes: vec![0; PAGE_TEXELS as usize * height as usize * pages as usize * size],
        };
        for (image, &first) in images.iter().zip(first_blocks.iter()) {
            if image.format == format {
                atlas.lay(image, first);
            }
        }
        atlas
    }

    fn lay(&mut self, image: &SkyImage, first: u32) {
        let size = self.format.texel_bytes();
        let row = image.width as usize * size;
        for (y, texels) in (0..).zip(image.bytes.chunks_exact(row)) {
            for (block, run) in (0..).zip(texels.chunks(BLOCK as usize * size)) {
                let at = self.offset(texel_address(first, image.width, block * BLOCK, y));
                self.bytes[at..at + run.len()].copy_from_slice(run);
            }
        }
    }

    fn offset(&self, [x, y, page]: [u32; 3]) -> usize {
        let row = (page as usize * self.height as usize + y as usize) * self.width as usize;
        (row + x as usize) * self.format.texel_bytes()
    }

    /// The bytes the shader's integer fetch reads.
    pub fn fetch(&self, first_block: u32, image_width: u32, x: u32, y: u32) -> &[u8] {
        let at = self.offset(texel_address(first_block, image_width, x, y));
        &self.bytes[at..at + self.format.texel_bytes()]
    }
}

/// Every image of a level's skies, and each one's first block in its atlas.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackedImages {
    pub colour: BlockAtlas,
    pub normal: BlockAtlas,
    pub order: BlockAtlas,
    /// Parallel to the level's images.
    pub first_blocks: Vec<u32>,
}

impl PackedImages {
    pub fn pack(images: &[SkyImage]) -> Self {
        let mut first_blocks = vec![NO_IMAGE; images.len()];
        let mut atlas = |format| BlockAtlas::pack(format, images, &mut first_blocks);
        let colour = atlas(SkyImageFormat::Colour);
        let normal = atlas(SkyImageFormat::Normal);
        let order = atlas(SkyImageFormat::Order);
        Self {
            colour,
            normal,
            order,
            first_blocks,
        }
    }

    /// What the three textures hold: at least the images' own bytes, and more
    /// where a side is not a whole number of blocks.
    pub fn allocated_bytes(&self) -> usize {
        self.colour.bytes.len() + self.normal.bytes.len() + self.order.bytes.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(format: SkyImageFormat, width: u32, height: u32, tag: u8) -> SkyImage {
        let bytes = (0..width as usize * height as usize * format.texel_bytes())
            .map(|at| (at as u8).wrapping_mul(31).wrapping_add(tag))
            .collect();
        SkyImage {
            format,
            width,
            height,
            bytes,
        }
    }

    #[test]
    fn packed_images_of_mixed_sizes_read_back_every_texel() {
        let images = [
            image(SkyImageFormat::Colour, 768, 112, 1),
            image(SkyImageFormat::Order, 13, 9, 2),
            image(SkyImageFormat::Colour, 1, 1, 3),
            image(SkyImageFormat::Normal, 40, 17, 4),
            image(SkyImageFormat::Order, 128, 128, 5),
            image(SkyImageFormat::Colour, 5, 300, 6),
        ];
        let packed = PackedImages::pack(&images);
        for (image, &first) in images.iter().zip(&packed.first_blocks) {
            let atlas = match image.format {
                SkyImageFormat::Colour => &packed.colour,
                SkyImageFormat::Normal => &packed.normal,
                SkyImageFormat::Order => &packed.order,
            };
            for y in 0..image.height {
                for x in 0..image.width {
                    assert_eq!(atlas.fetch(first, image.width, x, y), image.texel(x, y));
                }
            }
        }
    }

    // The two shapes no single page could hold together without waste: they
    // still land whole, inside the sides every adapter guarantees.
    #[test]
    fn images_at_the_side_limit_pack_within_the_guaranteed_texture_size() {
        let images = [
            image(SkyImageFormat::Colour, 8192, 512, 1),
            image(SkyImageFormat::Colour, 512, 8192, 2),
        ];
        let packed = PackedImages::pack(&images);
        let colour = &packed.colour;
        assert!(colour.width <= 8192 && colour.height <= 8192 && colour.pages <= 256);
        assert_eq!(
            packed.colour.bytes.len(),
            images.iter().map(|image| image.bytes.len()).sum::<usize>(),
            "whole blocks leave no waste at the level's 32 MiB bound"
        );
        for (image, &first) in images.iter().zip(&packed.first_blocks) {
            for (x, y) in [(0, 0), (image.width - 1, image.height - 1), (300, 411)] {
                assert_eq!(colour.fetch(first, image.width, x, y), image.texel(x, y));
            }
        }
    }

    #[test]
    fn a_second_page_starts_where_the_first_ends() {
        let whole = PAGE_BLOCKS * PAGE_BLOCKS;
        assert_eq!(texel_address(whole - 1, 8, 7, 7), [2047, 2047, 0]);
        assert_eq!(texel_address(whole, 8, 0, 0), [0, 0, 1]);
    }

    #[test]
    fn a_level_with_no_image_of_a_format_still_holds_a_texture_for_it() {
        let packed = PackedImages::pack(&[]);
        assert_eq!((packed.normal.height, packed.normal.pages), (BLOCK, 1));
        assert!(!packed.normal.bytes.is_empty());
    }
}
