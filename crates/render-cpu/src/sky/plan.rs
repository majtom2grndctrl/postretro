// A level's skies made ready to draw: skip maps packed, and each layer's fixed facts.
// See: context/lib/rendering_pipeline.md §7.3b · context/lib/resource_management.md §4.9

use bytemuck::Zeroable;
use glam::{Mat2, Vec2, Vec4};
use postretro_level_format::sky::{SkyHelper, SkyHelperRule, SkyLayer, SkyLayerKind, SkyRecord};

use super::description::{ImageFacts, LevelSky};
use super::frame::{
    GOES_ROUND, HORIZON, HelperPlan, LayerRecord, PLAIN_GLOW, PlacedMap, SOFT, THIN_ENDS,
};
use super::images::{BLOCK, ImageLayout};
use super::place::MapPlace;
use super::skip;
use crate::flash_clamp::LayerLimits;

/// An overhead sheet seen this edge-on has faded out, and this square-on is
/// whole: the sine of the angle between the sheet and the eye's ray.
const FADED: f32 = 0.05;
const WHOLE: f32 = 0.3;

/// Everything about a level's skies that no eye and no control changes.
#[derive(Debug, Clone, PartialEq)]
pub struct PackedSky {
    /// Every layer's skip map, one after another.
    pub skip: Vec<u32>,
    /// Parallel to the level's skies.
    pub plans: Vec<SkyPlan>,
}

/// One sky's fixed half.
#[derive(Debug, Clone, PartialEq)]
pub struct SkyPlan {
    pub sky: SkyRecord,
    pub layers: Vec<LayerPlan>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LayerPlan {
    pub kind: SkyLayerKind,
    /// The record with every field no eye changes.
    pub record: LayerRecord,
    /// `glow`'s, then `visible`'s.
    pub helpers: Vec<HelperPlan>,
    /// How the flash limiter holds it, while that is on.
    pub(super) limits: LayerLimits,
}

impl PackedSky {
    /// `layout` is where the same section's images lie.
    pub fn new(level: &LevelSky, layout: &ImageLayout) -> Self {
        let mut classes = Vec::new();
        let plans = level
            .skies
            .iter()
            .map(|sky| {
                let layers = sky.layers.iter().map(|layer| {
                    let first_tile = classes.len() as u32;
                    classes.extend_from_slice(&layer.skip);
                    plan_layer(sky, layer, &level.images, layout, first_tile)
                });
                SkyPlan {
                    layers: layers.collect(),
                    sky: sky.clone(),
                }
            })
            .collect();
        let mut skip = skip::packed(&classes);
        // A binding cannot be empty.
        skip.resize(skip.len().max(1), 0);
        Self { skip, plans }
    }
}

fn plan_layer(
    sky: &SkyRecord,
    layer: &SkyLayer,
    images: &[ImageFacts],
    layout: &ImageLayout,
    first_tile: u32,
) -> LayerPlan {
    let colour = images[usize::from(layer.colour)];
    let mut flags = match layer.kind {
        SkyLayerKind::Overhead { .. } => GOES_ROUND,
        SkyLayerKind::Horizon { arc, .. } if arc >= 360.0 => HORIZON | GOES_ROUND,
        SkyLayerKind::Horizon { .. } if drifts(layer) => HORIZON | THIN_ENDS,
        SkyLayerKind::Horizon { .. } => HORIZON,
    };
    if colour.soft {
        flags |= SOFT;
    }
    let streaks = |helper: &SkyHelper| matches!(helper.rule, SkyHelperRule::Streak { .. });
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
        layout.first_block(Some(layer.colour)),
        layout.first_block(layer.normal),
        layout.first_block(layer.glow_image),
        first_tile,
    ];
    let [wide, high] = layer.dither.map_or([0; 2], |tile| {
        let tile = images[usize::from(tile)];
        [tile.width, tile.height]
    });
    record.dither = [layout.first_block(layer.dither), wide, high, 0];
    record.helpers = [0, layer.glow.len() as u32, layer.visible.len() as u32, 0];
    record.flat.w = layer.emissive;
    let place = |helper: &SkyHelper| HelperPlan {
        rule: helper.rule.clone(),
        maps: place_maps(helper, layer.kind, colour, images, layout),
    };
    let helpers = layer.glow.iter().chain(&layer.visible).map(place).collect();
    LayerPlan {
        kind: layer.kind,
        record,
        helpers,
        limits: LayerLimits::of(sky, layer),
    }
}

/// Whether any value of its control moves the layer: one that starts and stops
/// must not change shape as it does.
fn drifts(layer: &SkyLayer) -> bool {
    layer.speed.from != 0.0 || layer.speed.to != 0.0
}

fn place_maps(
    helper: &SkyHelper,
    kind: SkyLayerKind,
    colour: ImageFacts,
    images: &[ImageFacts],
    layout: &ImageLayout,
) -> Vec<PlacedMap> {
    let lights = match &helper.rule {
        SkyHelperRule::Streak { lights, .. } => lights.as_slice(),
        _ => &[],
    };
    let mut maps: Vec<PlacedMap> = helper
        .orders
        .iter()
        .enumerate()
        .map(|(at, &order)| {
            let image = images[usize::from(order)];
            let size = [image.width, image.height];
            let mut placed = PlacedMap {
                map: [layout.first_block(Some(order)), image.width, image.height],
                ..PlacedMap::NONE
            };
            // A horizon layer's lies on its image, texel under texel.
            if let SkyLayerKind::Overhead { height, texel, .. } = kind {
                let span = helper.span.unwrap_or(colour.width as f32 * texel);
                let place = MapPlace::new(helper.facing, span, size);
                let middle = Vec2::new(colour.width as f32, colour.height as f32) * 0.5;
                (placed.turn, placed.shift) = under_cells(&place, texel, middle);
                placed.light = lights
                    .get(at)
                    .map(|&light| place.on_sheet(light.into()) / height);
            }
            placed
        })
        .collect();
    // With no map every texel goes together.
    if maps.is_empty() {
        maps.push(PlacedMap::NONE);
    }
    maps
}

/// What takes a place in a sheet's cells, `texel` metres each and numbered so
/// that the pivot is at `middle`, back to the map that `place` lays there.
fn under_cells(place: &MapPlace, texel: f32, middle: Vec2) -> (Mat2, Vec2) {
    let scale = texel / place.texel;
    // The map's axes are a turn, so its transpose takes the sheet back to it.
    let turn = Mat2::from_cols(
        Vec2::new(place.right.x, place.down.x) * scale,
        Vec2::new(place.right.y, place.down.y) * scale,
    );
    (turn, place.middle - turn * middle)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_overhead_map_takes_cells_back_to_where_it_lays_them() {
        let (texel, middle) = (4.0, Vec2::new(16.0, 8.0));
        let laid = MapPlace::new(35.0, 200.0, [8, 12]);
        let (turn, shift) = under_cells(&laid, texel, middle);
        for map in [
            Vec2::new(0.5, 0.5),
            Vec2::new(7.0, 2.0),
            Vec2::new(4.0, 6.0),
        ] {
            let cell = laid.on_sheet(map) / texel + middle;
            let back = turn * cell + shift;
            assert!((back - map).length() < 1.0e-3, "{back} is not {map}");
        }
    }
}
