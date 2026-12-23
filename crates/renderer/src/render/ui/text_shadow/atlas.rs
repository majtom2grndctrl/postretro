// Which letter's shadow mask sits where in the atlas: keys and packing. CPU
// only; `build.rs` fills the texture.
// See: context/lib/ui.md §5

use std::collections::HashMap;

use etagere::{AtlasAllocator, size2};
use glyphon::{CacheKey, SubpixelBin};

use super::mask_plan::MaskPlan;

/// 8 MiB at two 8-bit channels: over a thousand default shadows at 4K HUD size.
const ATLAS_SIZE: u32 = 2048;

/// Every input a mask's texels depend on. Position, color, opacity, strength
/// and offset are absent, so changing them builds nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct MaskKey {
    letter: CacheKey,
    font_generation: u64,
    blur_bits: u32,
    outline_reach: u32,
}

impl MaskKey {
    pub(super) fn new(letter: CacheKey, font_generation: u64, blur: f32, outline: f32) -> Self {
        Self {
            letter: CacheKey {
                x_bin: SubpixelBin::Zero,
                y_bin: SubpixelBin::Zero,
                ..letter
            },
            font_generation,
            blur_bits: blur.to_bits(),
            outline_reach: outline.ceil() as u32,
        }
    }

    /// The letter as the mask draws it, on whole pixels.
    pub(super) fn letter(&self) -> CacheKey {
        self.letter
    }

    pub(super) fn plan(&self) -> MaskPlan {
        MaskPlan::new(f32::from_bits(self.blur_bits), self.outline_reach)
    }
}

/// Where a letter's image sits against its pen position, in device px, y down.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct LetterBox {
    pub(super) offset: [i32; 2],
    pub(super) size: [u32; 2],
}

/// One mask in the atlas.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Mask {
    pub(super) plan: MaskPlan,
    pub(super) letter: LetterBox,
    /// The tile's first texel.
    pub(super) origin: [u32; 2],
}

pub(super) struct ShadowAtlas {
    size: u32,
    packing: AtlasAllocator,
    /// `None` for a letter with no ink, such as a space.
    masks: HashMap<MaskKey, Option<Mask>>,
}

impl ShadowAtlas {
    pub(super) fn new(max_texture_size: u32) -> Self {
        let size = ATLAS_SIZE.min(max_texture_size);
        Self {
            size,
            packing: new_packing(size),
            masks: HashMap::new(),
        }
    }

    pub(super) fn size(&self) -> u32 {
        self.size
    }

    pub(super) fn get(&self, key: &MaskKey) -> Option<Option<Mask>> {
        self.masks.get(key).copied()
    }

    pub(super) fn insert_inkless(&mut self, key: MaskKey) {
        self.masks.insert(key, None);
    }

    /// Reserve a tile. `None` when the atlas has no room for it.
    pub(super) fn insert(&mut self, key: MaskKey, letter: LetterBox) -> Option<Mask> {
        let plan = key.plan();
        let origin = place(&mut self.packing, plan.tile_size(letter.size))?;
        let mask = Mask {
            plan,
            letter,
            origin,
        };
        self.masks.insert(key, Some(mask));
        Some(mask)
    }
}

pub(super) fn new_packing(size: u32) -> AtlasAllocator {
    AtlasAllocator::new(size2(size as i32, size as i32))
}

/// The first texel of a free `size` rectangle.
pub(super) fn place(packing: &mut AtlasAllocator, size: [u32; 2]) -> Option<[u32; 2]> {
    let tile = packing.allocate(size2(size[0] as i32, size[1] as i32))?;
    Some([tile.rectangle.min.x as u32, tile.rectangle.min.y as u32])
}

#[cfg(test)]
mod tests {
    use super::*;
    use glyphon::cosmic_text::{CacheKeyFlags, Weight, fontdb};

    fn key(glyph: u16, blur: f32, outline: f32) -> MaskKey {
        let (letter, _, _) = CacheKey::new(
            fontdb::ID::dummy(),
            glyph,
            24.0,
            (0.3, 0.0),
            Weight::NORMAL,
            CacheKeyFlags::empty(),
        );
        MaskKey::new(letter, 0, blur, outline)
    }

    fn letter(size: [u32; 2]) -> LetterBox {
        LetterBox {
            offset: [0, 0],
            size,
        }
    }

    #[test]
    fn atlas_size_takes_a_smaller_device_limit() {
        assert_eq!(ShadowAtlas::new(16_384).size(), 2048);
        assert_eq!(ShadowAtlas::new(1024).size(), 1024);
    }

    #[test]
    fn tiles_stay_inside_the_atlas_and_never_overlap() {
        let mut atlas = ShadowAtlas::new(256);
        let mut tiles: Vec<([u32; 2], [u32; 2])> = Vec::new();
        for glyph in 0..400u16 {
            let n = u32::from(glyph);
            let ink = letter([3 + n * 7 % 29, 2 + n * 11 % 37]);
            let Some(mask) = atlas.insert(key(glyph, (n % 5) as f32 * 3.0, (n % 4) as f32), ink)
            else {
                continue;
            };
            let size = mask.plan.tile_size(ink.size);
            assert!((0..2).all(|axis| mask.origin[axis] + size[axis] <= 256));
            for (origin, other) in &tiles {
                let apart = (0..2).any(|axis| {
                    mask.origin[axis] >= origin[axis] + other[axis]
                        || origin[axis] >= mask.origin[axis] + size[axis]
                });
                assert!(apart, "glyph {glyph} overlaps another tile");
            }
            tiles.push((mask.origin, size));
        }
        assert!(tiles.len() > 20, "the atlas took {} tiles", tiles.len());
        assert!(tiles.len() < 400, "the atlas never filled");
    }

    #[test]
    fn a_mask_that_does_not_fit_is_refused_and_leaves_the_rest() {
        let mut atlas = ShadowAtlas::new(256);
        let small = key(1, 4.0, 1.0);
        let kept = atlas.insert(small, letter([20, 20]));
        assert!(kept.is_some());

        let large = key(2, 4.0, 1.0);
        assert_eq!(atlas.insert(large, letter([300, 20])), None);
        assert_eq!(atlas.get(&large), None);
        assert_eq!(atlas.get(&small), Some(kept));
    }

    #[test]
    fn a_key_ignores_the_quarter_pixel_and_moves_with_the_style() {
        let at = |x: f32| {
            let (letter, _, _) = CacheKey::new(
                fontdb::ID::dummy(),
                7,
                24.0,
                (x, 0.0),
                Weight::NORMAL,
                CacheKeyFlags::empty(),
            );
            MaskKey::new(letter, 0, 4.0, 1.0)
        };
        assert_eq!(at(0.0), at(0.75));
        assert_ne!(key(7, 4.0, 1.0), key(7, 4.5, 1.0));
        assert_ne!(key(7, 4.0, 1.0), key(7, 4.0, 1.5));
        assert_eq!(key(7, 4.0, 1.5), key(7, 4.0, 2.0));
    }
}
