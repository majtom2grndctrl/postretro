//! How much GPU texture a level's sky images take: 8 by 8 blocks of texels in one
//! texture array a format. The renderer allocates from these sizes and the load
//! price adds them up, so neither can count what the other does not.
//! See: context/lib/resource_management.md §4.9

use super::{SKIP_TILE, SkyImageFormat, SkySection};

/// Blocks along a page's side. The sky shader's shifts are its logarithm.
pub const SKY_PAGE_BLOCKS: u32 = 256;
const PAGE_TEXELS: u32 = SKY_PAGE_BLOCKS * SKIP_TILE;

/// Every image format, each in an atlas of its own, in this order.
pub const SKY_IMAGE_FORMATS: [SkyImageFormat; 3] = [
    SkyImageFormat::Colour,
    SkyImageFormat::Normal,
    SkyImageFormat::Order,
];

/// The texture array one format's images share. Never empty: a level with no
/// such image holds one row of blocks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SkyAtlasSize {
    pub width: u32,
    pub height: u32,
    pub pages: u32,
}

impl SkyAtlasSize {
    fn holding(blocks: u32) -> Self {
        let pages = blocks.div_ceil(SKY_PAGE_BLOCKS * SKY_PAGE_BLOCKS).max(1);
        // One page is only as tall as its blocks need; pages of an array share
        // a size, so a second makes them all whole.
        let height = match pages {
            1 => blocks.div_ceil(SKY_PAGE_BLOCKS).max(1) * SKIP_TILE,
            _ => PAGE_TEXELS,
        };
        Self {
            width: PAGE_TEXELS,
            height,
            pages,
        }
    }

    pub fn texels(self) -> u64 {
        u64::from(self.width) * u64::from(self.height) * u64::from(self.pages)
    }
}

/// The atlases a level's images need, and where each image starts in its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkyAtlases {
    /// In [`SKY_IMAGE_FORMATS`]' order.
    pub sizes: [SkyAtlasSize; SKY_IMAGE_FORMATS.len()],
    /// Each image's first block, parallel to the section's images. `None` for
    /// one past the level's bound, which gets no room.
    pub first_blocks: Vec<Option<u32>>,
}

impl SkyAtlases {
    /// Room for every image `section` may decode, at the size each declares.
    /// None past the level's bound gets any, so no false size costs memory.
    pub fn of(section: &SkySection) -> Self {
        let mut blocks = [0; SKY_IMAGE_FORMATS.len()];
        let first_blocks = section
            .images
            .iter()
            .zip(section.images_in_bound())
            .map(|(image, in_bound)| {
                if !in_bound {
                    return None;
                }
                let next = &mut blocks[image.format as usize];
                let first = *next;
                let [width, height] = [image.width, image.height].map(u32::from);
                *next += width.div_ceil(SKIP_TILE) * height.div_ceil(SKIP_TILE);
                Some(first)
            })
            .collect();
        Self {
            sizes: blocks.map(SkyAtlasSize::holding),
            first_blocks,
        }
    }

    /// What the three textures hold on the GPU.
    pub fn bytes(&self) -> u64 {
        SKY_IMAGE_FORMATS
            .iter()
            .zip(self.sizes)
            .map(|(format, size)| size.texels() * format.texel_bytes() as u64)
            .sum()
    }
}
