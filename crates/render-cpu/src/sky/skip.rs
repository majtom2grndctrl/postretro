// Which 8 by 8 tiles of a layer's image can show nothing, and which let nothing through.
// See: context/plans/in-progress/living-sky/index.md (Draw)
//      context/plans/in-progress/living-sky/ip-check.md (Rule S10)

//! A tile says only whether it can show. It never says when, or what it is.

use super::description::{HelperRule, Layer, LayerKind, SkyImage};
use super::images::BLOCK;
use super::texel::OUTSIDE;

pub const MIXED: u8 = 0;
/// Neither paint nor glow can show.
pub const EMPTY: u8 = 1;
/// Nothing on the image can thin it.
pub const SOLID: u8 = 2;

/// Classes a packed word holds, two bits each.
const PER_WORD: usize = 16;

/// The class of every tile of `layer`'s colour image, row by row.
pub fn skip_map(layer: &Layer, images: &[SkyImage]) -> Vec<u8> {
    let image = &images[usize::from(layer.colour)];
    let facts = LayerFacts::new(layer, images);
    let mut classes = Vec::new();
    for tile_y in 0..image.height.div_ceil(BLOCK) {
        for tile_x in 0..image.width.div_ceil(BLOCK) {
            let (mut paints, mut glows, mut solid) = (false, false, true);
            for y in tile_y * BLOCK..((tile_y + 1) * BLOCK).min(image.height) {
                for x in tile_x * BLOCK..((tile_x + 1) * BLOCK).min(image.width) {
                    let alpha = image.texel(x, y)[3];
                    paints |= alpha > 0;
                    glows |= facts.can_glow(x, y);
                    solid &= alpha == u8::MAX && !facts.can_thin(x, y);
                }
            }
            classes.push(match (paints || glows, solid) {
                (false, _) => EMPTY,
                (true, true) => SOLID,
                (true, false) => MIXED,
            });
        }
    }
    classes
}

/// Classes packed for the GPU, first in the low bits.
pub fn packed(classes: &[u8]) -> Vec<u32> {
    classes
        .chunks(PER_WORD)
        .map(|word| {
            word.iter()
                .rev()
                .fold(0, |packed, &class| packed << 2 | u32::from(class))
        })
        .collect()
}

/// The class at `tile`, as the shader reads it.
pub fn class_at(words: &[u32], tile: u32) -> u8 {
    ((words[tile as usize / PER_WORD] >> (tile as usize % PER_WORD * 2)) & 3) as u8
}

struct LayerFacts<'a> {
    size: [u32; 2],
    glow: Option<&'a SkyImage>,
    /// A streak with no glow image under it: its own maps say where it lights.
    /// Only a horizon layer's lie on the image.
    streaks: Vec<&'a SkyImage>,
    /// Maps that can hide a horizon layer's texels, and whether a helper with
    /// no map hides them all.
    hides: Vec<&'a SkyImage>,
    hides_all: bool,
}

impl<'a> LayerFacts<'a> {
    fn new(layer: &Layer, images: &'a [SkyImage]) -> Self {
        let colour = &images[usize::from(layer.colour)];
        let on_image = matches!(layer.kind, LayerKind::Horizon { .. });
        let glow = layer.glow_image.map(|image| &images[usize::from(image)]);
        let mut facts = Self {
            size: [colour.width, colour.height],
            glow,
            streaks: Vec::new(),
            hides: Vec::new(),
            hides_all: false,
        };
        if !on_image {
            return facts;
        }
        if glow.is_none() {
            facts.streaks = layer
                .glow
                .iter()
                .filter(|helper| matches!(helper.rule, HelperRule::Streak { .. }))
                .flat_map(|helper| &helper.orders)
                .map(|order| &images[usize::from(order.image)])
                .collect();
        }
        for helper in &layer.visible {
            facts.hides_all |= helper.orders.is_empty();
            facts.hides.extend(
                helper
                    .orders
                    .iter()
                    .map(|order| &images[usize::from(order.image)]),
            );
        }
        facts
    }

    fn can_glow(&self, x: u32, y: u32) -> bool {
        match self.glow {
            Some(image) => {
                let [x, y] = self.on(image, x, y);
                image.texel(x, y)[..3].iter().any(|&channel| channel > 0)
            }
            None => self.painted(&self.streaks, x, y),
        }
    }

    fn can_thin(&self, x: u32, y: u32) -> bool {
        self.hides_all || self.painted(&self.hides, x, y)
    }

    fn painted(&self, orders: &[&SkyImage], x: u32, y: u32) -> bool {
        orders.iter().any(|order| {
            let [x, y] = self.on(order, x, y);
            order.texel(x, y)[0] != OUTSIDE
        })
    }

    /// The texel of `image` under the middle of the layer's texel.
    fn on(&self, image: &SkyImage, x: u32, y: u32) -> [u32; 2] {
        let under = |at: u32, of: u32, size: u32| (2 * at + 1) * size / (2 * of);
        [
            under(x, self.size[0], image.width),
            under(y, self.size[1], image.height),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::super::test_fixtures as fixtures;
    use super::*;

    #[test]
    fn tiles_are_empty_only_where_neither_paint_nor_glow_can_show() {
        let sky = fixtures::skyline();
        let layer = &sky.skies[0].layers[0];
        let classes = skip_map(layer, &sky.images);
        // Row 0 is clear above the roofs, but for one glowing texel at 20, 3.
        assert_eq!(classes[..4], [EMPTY, EMPTY, MIXED, EMPTY]);
    }

    #[test]
    fn a_tile_whose_texels_can_go_is_not_solid_and_those_beside_it_are() {
        let sky = fixtures::skyline();
        let layer = &sky.skies[0].layers[0];
        let classes = skip_map(layer, &sky.images);
        // The bottom row: only the second tile is painted in the order map.
        assert_eq!(classes[4..8], [SOLID, MIXED, SOLID, SOLID]);
    }

    #[test]
    fn an_overhead_visible_control_leaves_the_image_solid() {
        let mut sky = fixtures::skyline();
        let layer = &mut sky.skies[0].layers[0];
        layer.kind = LayerKind::Overhead {
            height: 100.0,
            texel: 1.0,
            tilt: 0.0,
            facing: 0.0,
        };
        let classes = skip_map(&sky.skies[0].layers[0], &sky.images);
        assert_eq!(classes[5], SOLID, "that control is fixed in the sky");
    }

    #[test]
    fn packed_classes_read_back_in_order() {
        let classes: Vec<u8> = (0..70).map(|tile| (tile * 7 % 3) as u8).collect();
        let words = packed(&classes);
        for (tile, &class) in classes.iter().enumerate() {
            assert_eq!(class_at(&words, tile as u32), class);
        }
    }
}
