// A level's skies made ready to draw: images and skip maps packed, each layer's fixed facts.
// See: context/plans/in-progress/living-sky-contract.md (Draw)

use bytemuck::Zeroable;
use glam::{Mat2, Vec2, Vec4};

use super::description::{
    HelperRule, Layer, LayerKind, LevelSky, MAX_LAYERS, OrderMap, Sky, SkyImage,
};
use super::frame::{
    GOES_ROUND, HORIZON, HelperPlan, LayerRecord, MAX_SKY_HELPERS, PLAIN_GLOW, PlacedMap, SOFT,
};
use super::images::{BLOCK, NO_IMAGE, PackedImages};
use super::place::MapPlace;
use super::skip;
use super::texel::OUTSIDE;

/// An overhead sheet seen this edge-on has faded out, and this square-on is
/// whole: the sine of the angle between the sheet and the eye's ray.
const FADED: f32 = 0.05;
const WHOLE: f32 = 0.3;

/// Everything about a level's skies that no eye and no control changes.
#[derive(Debug, Clone, PartialEq)]
pub struct PackedSky {
    pub images: PackedImages,
    /// Every layer's skip map, one after another.
    pub skip: Vec<u32>,
    /// Parallel to the level's skies.
    pub plans: Vec<SkyPlan>,
}

/// One sky's fixed half.
#[derive(Debug, Clone, PartialEq)]
pub struct SkyPlan {
    pub sky: Sky,
    pub layers: Vec<LayerPlan>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LayerPlan {
    pub kind: LayerKind,
    /// The record with every field no eye changes.
    pub record: LayerRecord,
    /// `glow`'s, then `visible`'s.
    pub helpers: Vec<HelperPlan>,
}

impl PackedSky {
    pub fn new(level: &LevelSky) -> Self {
        let images = PackedImages::pack(&level.images);
        let mut classes = Vec::new();
        let plans = level
            .skies
            .iter()
            .map(|sky| {
                let mut sky = sky.clone();
                // The nearest extras go, as the build drops them.
                sky.layers.truncate(MAX_LAYERS);
                let layers = sky
                    .layers
                    .iter()
                    .map(|layer| {
                        let first_tile = classes.len() as u32;
                        classes.extend(skip::skip_map(layer, &level.images));
                        plan_layer(layer, &level.images, &images, first_tile)
                    })
                    .collect::<Vec<LayerPlan>>();
                debug_assert!(
                    layers
                        .iter()
                        .map(|layer| layer.helpers.len())
                        .sum::<usize>()
                        <= MAX_SKY_HELPERS
                );
                SkyPlan { sky, layers }
            })
            .collect();
        let mut skip = skip::packed(&classes);
        // A binding cannot be empty.
        skip.resize(skip.len().max(1), 0);
        Self {
            images,
            skip,
            plans,
        }
    }
}

fn plan_layer(
    layer: &Layer,
    images: &[SkyImage],
    packed: &PackedImages,
    first_tile: u32,
) -> LayerPlan {
    let colour = &images[usize::from(layer.colour)];
    let first = |image: Option<u16>| {
        image.map_or(NO_IMAGE, |image| packed.first_blocks[usize::from(image)])
    };
    let mut flags = match layer.kind {
        LayerKind::Overhead { .. } => GOES_ROUND,
        LayerKind::Horizon { arc, .. } if arc >= 360.0 => HORIZON | GOES_ROUND,
        LayerKind::Horizon { .. } => HORIZON,
    };
    let soft = |texel: &[u8; 4]| texel[3] != 0 && texel[3] != u8::MAX;
    if colour.bytes.as_chunks().0.iter().any(soft) {
        flags |= SOFT;
    }
    let streaks = |helper: &super::Helper| matches!(helper.rule, HelperRule::Streak { .. });
    if layer.glow_image.is_none() && layer.glow.iter().any(streaks) {
        flags |= PLAIN_GLOW;
    }
    let mut record = LayerRecord::zeroed();
    record.fade = Vec4::new(
        FADED,
        1.0 / (WHOLE - FADED),
        colour.width as f32 * 0.5,
        colour.height as f32 * 0.5,
    );
    record.size = [
        colour.width,
        colour.height,
        colour.width.div_ceil(BLOCK),
        flags,
    ];
    record.first = [
        first(Some(layer.colour)),
        first(layer.normal),
        first(layer.glow_image),
        first_tile,
    ];
    record.helpers = [0, layer.glow.len() as u32, layer.visible.len() as u32, 0];
    let place = |helper: &super::Helper| HelperPlan {
        rule: helper.rule,
        maps: place_maps(helper, layer.kind, colour, images, packed),
    };
    let helpers = layer.glow.iter().chain(&layer.visible).map(place).collect();
    LayerPlan {
        kind: layer.kind,
        record,
        helpers,
    }
}

fn place_maps(
    helper: &super::Helper,
    kind: LayerKind,
    colour: &SkyImage,
    images: &[SkyImage],
    packed: &PackedImages,
) -> Vec<PlacedMap> {
    if helper.orders.is_empty() {
        // With no map every texel goes together.
        return vec![PlacedMap {
            turn: Mat2::ZERO,
            shift: Vec2::ZERO,
            map: [NO_IMAGE, 0, 0],
            light: None,
        }];
    }
    let lights = matches!(helper.rule, HelperRule::Streak { .. });
    helper
        .orders
        .iter()
        .map(|order| {
            let image = &images[usize::from(order.image)];
            let mut placed = place_map(order, kind, colour, image);
            placed.map = [
                packed.first_blocks[usize::from(order.image)],
                image.width,
                image.height,
            ];
            if !lights {
                placed.light = None;
            }
            placed
        })
        .collect()
}

fn place_map(order: &OrderMap, kind: LayerKind, colour: &SkyImage, image: &SkyImage) -> PlacedMap {
    let size = [image.width, image.height];
    let LayerKind::Overhead { height, texel, .. } = kind else {
        // It lies on the image, whatever its own size.
        let scale = Vec2::new(
            image.width as f32 / colour.width as f32,
            image.height as f32 / colour.height as f32,
        );
        return PlacedMap {
            turn: Mat2::from_diagonal(scale),
            shift: Vec2::ZERO,
            map: [0; 3],
            light: None,
        };
    };
    let span = order.span.unwrap_or(colour.width as f32 * texel);
    let place = MapPlace::new(order.facing, span, size);
    let scale = texel / place.texel;
    // The map's axes are a turn, so its transpose takes the sheet back to it.
    let turn = Mat2::from_cols(
        Vec2::new(place.right.x, place.down.x) * scale,
        Vec2::new(place.right.y, place.down.y) * scale,
    );
    let middle = Vec2::new(colour.width as f32, colour.height as f32) * 0.5;
    PlacedMap {
        turn,
        shift: place.middle - turn * middle,
        map: [0; 3],
        light: Some(place.on_sheet(darkest(image)) / height),
    }
}

/// The middle of the texel painted darkest: where a streak starts. Of several,
/// the one nearest their middle.
fn darkest(order: &SkyImage) -> Vec2 {
    let texels = || (0..order.height).flat_map(|y| (0..order.width).map(move |x| (x, y)));
    let first = order.bytes.iter().copied().min().unwrap_or(OUTSIDE);
    let starts: Vec<Vec2> = texels()
        .filter(|&(x, y)| order.texel(x, y)[0] == first)
        .map(|(x, y)| Vec2::new(x as f32 + 0.5, y as f32 + 0.5))
        .collect();
    let middle = starts.iter().sum::<Vec2>() / starts.len().max(1) as f32;
    starts
        .into_iter()
        .min_by(|a, b| {
            a.distance_squared(middle)
                .total_cmp(&b.distance_squared(middle))
        })
        .unwrap_or(middle)
}

#[cfg(test)]
mod tests {
    use super::super::description::SkyImageFormat;
    use super::*;

    #[test]
    fn a_streak_starts_at_its_darkest_texel() {
        let mut bytes = vec![OUTSIDE; 64];
        bytes[3 * 8 + 5] = 0;
        bytes[3 * 8 + 6] = 40;
        let order = SkyImage {
            format: SkyImageFormat::Order,
            width: 8,
            height: 8,
            bytes,
        };
        assert!((darkest(&order) - Vec2::new(5.5, 3.5)).length() < 1.0e-6);
    }

    #[test]
    fn an_overhead_map_takes_cells_back_to_where_it_lays_them() {
        let colour = SkyImage {
            format: SkyImageFormat::Colour,
            width: 32,
            height: 16,
            bytes: vec![0; 32 * 16 * 4],
        };
        let image = SkyImage {
            format: SkyImageFormat::Order,
            width: 8,
            height: 12,
            bytes: vec![0; 96],
        };
        let order = OrderMap {
            image: 0,
            span: Some(200.0),
            facing: 35.0,
        };
        let (height, texel) = (100.0, 4.0);
        let kind = LayerKind::Overhead {
            height,
            texel,
            tilt: 0.0,
            facing: 0.0,
        };
        let placed = place_map(&order, kind, &colour, &image);
        let laid = MapPlace::new(35.0, 200.0, [8, 12]);
        for map in [
            Vec2::new(0.5, 0.5),
            Vec2::new(7.0, 2.0),
            Vec2::new(4.0, 6.0),
        ] {
            let cell = laid.on_sheet(map) / texel + Vec2::new(16.0, 8.0);
            let back = placed.turn * cell + placed.shift;
            assert!((back - map).length() < 1.0e-3, "{back} is not {map}");
        }
    }
}
