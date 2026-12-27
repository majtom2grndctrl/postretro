// Every texel of a level's sky images at its place in the atlases, and what the layout makes room for.
// See: context/lib/testing_guide.md

use postretro_level_format::coded_plane::BlockCodec;
use postretro_level_format::sky::{MAX_SKY_IMAGE_BYTES, StoredSkyImage};

use super::*;

const CODECS: [BlockCodec; 2] = [BlockCodec::Raw, BlockCodec::Zstd];

fn image(format: SkyImageFormat, width: u32, height: u32, tag: u8) -> SkyImage {
    let bytes = (0..format.decoded_bytes(width, height))
        .map(|at| (at as u8).wrapping_mul(31).wrapping_add(tag))
        .collect();
    SkyImage {
        format,
        width,
        height,
        bytes,
    }
}

fn holding(images: &[SkyImage], codec: BlockCodec) -> SkySection {
    SkySection {
        images: images
            .iter()
            .map(|image| StoredSkyImage::encode(image, codec))
            .collect(),
        ..SkySection::default()
    }
}

#[test]
fn every_texel_of_images_of_mixed_sizes_reads_back_as_authored() {
    let images = [
        image(SkyImageFormat::Colour, 768, 112, 1),
        image(SkyImageFormat::Order, 13, 9, 2),
        image(SkyImageFormat::Colour, 1, 1, 3),
        image(SkyImageFormat::Normal, 40, 17, 4),
        image(SkyImageFormat::Order, 128, 128, 5),
        image(SkyImageFormat::Colour, 5, 300, 6),
        // Wider than one row of blocks.
        image(SkyImageFormat::Order, 2100, 20, 7),
    ];
    for codec in CODECS {
        let (sky, packed) = PackedImages::read(&holding(&images, codec));
        for (index, image) in (0..).zip(&images) {
            let facts = sky.images[usize::from(index)];
            assert_eq!([facts.width, facts.height], [image.width, image.height]);
            let first = packed.layout.first_block(Some(index));
            for y in 0..image.height {
                for x in 0..image.width {
                    let read = packed.fetch(image.format, first, image.width, [x, y]);
                    assert_eq!(read, image.texel(x, y), "image {index}, {x} {y}");
                }
            }
        }
    }
}

// The two shapes no single page could hold together without waste: they
// still land whole, inside the sides every adapter guarantees.
#[test]
fn images_at_the_side_limit_fit_the_guaranteed_texture_size_without_waste() {
    let images = [
        image(SkyImageFormat::Colour, 8192, 512, 1),
        image(SkyImageFormat::Colour, 512, 8192, 2),
    ];
    let (_, packed) = PackedImages::read(&holding(&images, BlockCodec::Raw));
    let atlas = packed.layout.atlas(SkyImageFormat::Colour);
    assert!(atlas.width <= 8192 && atlas.height <= 8192 && atlas.pages <= 256);
    assert_eq!(
        atlas.texels() as u64 * 4,
        MAX_SKY_IMAGE_BYTES,
        "whole blocks leave no waste at the level's bound"
    );
    for (index, image) in (0..).zip(&images) {
        let first = packed.layout.first_block(Some(index));
        for [x, y] in [[0, 0], [image.width - 1, image.height - 1], [300, 411]] {
            let read = packed.fetch(image.format, first, image.width, [x, y]);
            assert_eq!(read, image.texel(x, y));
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
fn a_level_with_no_image_of_a_format_still_has_a_texture_for_it() {
    let layout = ImageLayout::of(&SkySection::default());
    for format in FORMATS {
        let atlas = layout.atlas(format);
        assert_eq!((atlas.height, atlas.pages), (BLOCK, 1));
    }
}

// Each run is staged on its own, so no image needs a second copy of itself.
#[test]
fn an_image_is_laid_at_most_one_row_of_blocks_at_a_time() {
    let wide = image(SkyImageFormat::Colour, 1000, 1000, 9);
    let layout = ImageLayout::of(&holding(std::slice::from_ref(&wide), BlockCodec::Zstd));
    let mut texels = 0;
    layout.lay(0, &wide, |run| {
        assert!(run.width <= PAGE_TEXELS);
        assert_eq!(run.bytes.len(), (run.width * BLOCK * 4) as usize);
        texels += run.width * BLOCK;
    });
    assert_eq!(texels, 1000 * 1000);
}

// Sizes only a damaged table declares: 256 MiB each, which nothing decodes.
#[test]
fn a_size_past_the_levels_bound_is_given_no_room() {
    let sound = image(SkyImageFormat::Colour, 16, 8, 3);
    let four = [(); 4].map(|()| sound.clone());
    let mut section = holding(&four, BlockCodec::Zstd);
    for at in [1, 2] {
        (section.images[at].width, section.images[at].height) = (8192, 8192);
    }
    let (_, packed) = PackedImages::read(&section);
    let firsts = [0, 1, 2, 3].map(|image| packed.layout.first_block(Some(image)));
    assert_eq!(firsts, [0, NO_IMAGE, NO_IMAGE, 2]);
    assert_eq!(packed.layout.atlas(SkyImageFormat::Colour).height, BLOCK);
}
