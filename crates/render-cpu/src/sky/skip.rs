// Reads a layer's images into its skip map, and packs the classes for the GPU.
// See: context/lib/resource_management.md §4.9

//! `postretro_sky::skip` holds the rule. This says which of a layer's images
//! it reads.

pub use postretro_level_format::sky::{
    SKIP_EMPTY as EMPTY, SKIP_MIXED as MIXED, SKIP_SOLID as SOLID,
};
use postretro_sky::skip::SkipMap;

use super::description::{HelperRule, Layer, LayerKind, SkyImage};

/// Classes a packed word holds, two bits each.
const PER_WORD: usize = 16;

/// The class of every tile of `layer`'s colour image, row by row.
pub fn skip_map(layer: &Layer, images: &[SkyImage]) -> Vec<u8> {
    let image = |index: u16| &images[usize::from(index)];
    let mut map = SkipMap::new(image(layer.colour));
    if let Some(glow) = layer.glow_image {
        map.glow(image(glow));
    }
    // An overhead layer's maps are fixed in the sky, not on its image.
    if matches!(layer.kind, LayerKind::Overhead { .. }) {
        return map.classes();
    }
    for helper in &layer.glow {
        if layer.glow_image.is_none() && matches!(helper.rule, HelperRule::Streak { .. }) {
            for order in &helper.orders {
                map.streak(image(order.image));
            }
        }
    }
    for helper in &layer.visible {
        if helper.orders.is_empty() {
            map.hides_all();
        }
        for order in &helper.orders {
            map.hides(image(order.image));
        }
    }
    map.classes()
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

#[cfg(test)]
mod tests {
    use super::super::description::{Helper, Transition};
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
    fn a_bare_streak_shows_where_its_map_is_painted_and_a_mapless_helper_thins_every_tile() {
        let mut sky = fixtures::skyline();
        let layer = &mut sky.skies[0].layers[0];
        layer.glow_image = None;
        layer.glow = vec![Helper {
            rule: HelperRule::Streak {
                control: 0,
                width: 0.1,
                colour: glam::Vec3::ONE,
            },
            orders: vec![fixtures::order(2)],
        }];
        layer.visible = vec![fixtures::driven(0, Transition::Fade, None)];
        let classes = skip_map(&sky.skies[0].layers[0], &sky.images);
        assert_eq!(classes[..4], [EMPTY, MIXED, EMPTY, EMPTY]);
        assert_eq!(classes[4..], [MIXED; 4]);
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
