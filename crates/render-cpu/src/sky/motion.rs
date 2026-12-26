// How far each layer's pattern has slid, kept in f64 and wrapped to its image.
// See: context/lib/rendering_pipeline.md §7.3b · context/lib/resource_management.md §4.9

use glam::DVec2;
use postretro_level_format::sky::{SkyLayer, SkyLayerKind};

use super::description::{LevelSky, driven_number};
use super::place;

/// A drifting horizon layer with no `distance` moves as if it were this far.
pub const UNPLACED_DISTANCE: f32 = 1000.0;
/// Parts of a texel a slide is held to. The shares of the texels a cell stands
/// over then add up to exactly 1, so a solid layer hides exactly everything.
pub const SLIDE_PARTS: f64 = 256.0;

/// Slides move by speed times time, never by time alone: a speed that changes
/// must not make the pattern jump.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SkyMotion {
    /// Per sky, per layer: texels right and down.
    slides: Vec<Vec<DVec2>>,
    at: Option<f64>,
}

impl SkyMotion {
    /// Brings every layer to `seconds` on the peer's animation clock. A clock
    /// that steps back moves nothing.
    pub fn advance_to(&mut self, seconds: f64, level: &LevelSky, controls: &[f32]) {
        if self.slides.len() != level.skies.len() {
            self.slides = level
                .skies
                .iter()
                .map(|sky| vec![DVec2::ZERO; sky.layers.len()])
                .collect();
        }
        let elapsed = (seconds - self.at.unwrap_or(0.0)).max(0.0);
        self.at = Some(seconds);
        for (sky, slides) in level.skies.iter().zip(&mut self.slides) {
            for (layer, slide) in sky.layers.iter().zip(slides) {
                let image = level.images[usize::from(layer.colour)];
                let size = DVec2::new(f64::from(image.width), f64::from(image.height));
                let speed = f64::from(driven_number(layer.speed, controls));
                let moved = texels_per_metre(layer, sky.wind, image.width) * speed * elapsed;
                *slide = (*slide + moved).rem_euclid(size);
            }
        }
    }

    /// Whole texels right and down, then the 256ths beyond them: a sky's cells
    /// stay still and its pattern passes beneath.
    pub(super) fn slide(&self, sky: usize, layer: usize) -> [i32; 4] {
        let Some(slide) = self.slides.get(sky).and_then(|slides| slides.get(layer)) else {
            return [0; 4];
        };
        // To the nearest, so a wind along one axis leaves the other at 0. A
        // slide rounded up to its whole image wraps when read.
        let [right, down] = [slide.x, slide.y].map(|at| (at * SLIDE_PARTS).round() as i32);
        let parts = SLIDE_PARTS as i32;
        [right / parts, down / parts, right % parts, down % parts]
    }
}

/// Image texels a metre of its speed moves `layer` by, right and down. An
/// overhead layer's speed runs along the wind. A horizon layer's is already
/// what crosses its centre, signed toward the image's right.
fn texels_per_metre(layer: &SkyLayer, wind: f32, image_width: u32) -> DVec2 {
    match layer.kind {
        SkyLayerKind::Overhead { texel, .. } => {
            place::on_plan(place::bearing(wind)).as_dvec2() / f64::from(texel)
        }
        SkyLayerKind::Horizon { distance, arc, .. } => {
            let texels_per_radian = f64::from(image_width) / f64::from(arc).to_radians();
            let distance = f64::from(distance.unwrap_or(UNPLACED_DISTANCE));
            DVec2::new(texels_per_radian / distance, 0.0)
        }
    }
}

#[cfg(test)]
#[path = "motion_tests.rs"]
mod tests;
