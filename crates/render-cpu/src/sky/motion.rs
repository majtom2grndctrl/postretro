// How far each layer's pattern has slid, kept in f64 and wrapped to its image.
// See: context/plans/in-progress/living-sky-contract.md (Clocks and time)

use glam::DVec2;

use super::description::{Layer, LayerKind, LevelSky, Sky};
use super::place;

/// A drifting horizon layer with no `distance` moves as if it were this far.
pub const UNPLACED_DISTANCE: f32 = 1000.0;
/// The widest `arc` that drifts: a full ring would run against the wind behind
/// the player.
const WIDEST_DRIFTING_ARC: f32 = 180.0;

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
                let image = &level.images[usize::from(layer.colour)];
                let size = DVec2::new(f64::from(image.width), f64::from(image.height));
                let speed = f64::from(layer.speed.at(controls));
                let moved = *slide + texels_per_metre(sky, layer, image.width) * speed * elapsed;
                *slide = moved.rem_euclid(size);
            }
        }
    }

    /// Whole texels: a sky's cells stay still and its pattern steps beneath.
    pub(super) fn slide(&self, sky: usize, layer: usize) -> [i32; 2] {
        self.slides
            .get(sky)
            .and_then(|slides| slides.get(layer))
            .map_or([0, 0], |slide| [slide.x as i32, slide.y as i32])
    }
}

/// Image texels a metre of wind moves `layer` by, right and down.
fn texels_per_metre(sky: &Sky, layer: &Layer, image_width: u32) -> DVec2 {
    let wind = place::bearing(sky.wind);
    match layer.kind {
        LayerKind::Overhead { texel, .. } => place::on_plan(wind).as_dvec2() / f64::from(texel),
        LayerKind::Horizon { arc, .. } if arc > WIDEST_DRIFTING_ARC => DVec2::ZERO,
        LayerKind::Horizon {
            distance,
            arc,
            facing,
        } => {
            let distance = if distance > 0.0 {
                distance
            } else {
                UNPLACED_DISTANCE
            };
            let across = f64::from(wind.dot(place::right_of(facing)));
            let texels_per_radian = f64::from(image_width) / f64::from(arc).to_radians();
            DVec2::new(across / f64::from(distance) * texels_per_radian, 0.0)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::description::Driven;
    use super::super::test_fixtures as fixtures;
    use super::*;

    fn drifting(kind: LayerKind, wind: f32) -> LevelSky {
        let mut sky = fixtures::skyline();
        sky.skies[0].wind = wind;
        sky.skies[0].layers[0].kind = kind;
        sky.skies[0].layers[0].speed = Driven::fixed(2.0);
        sky
    }

    const DECK: LayerKind = LayerKind::Overhead {
        height: 100.0,
        texel: 4.0,
        tilt: 0.0,
        facing: 0.0,
    };

    #[test]
    fn an_overhead_pattern_slides_toward_the_wind() {
        // Bearing 90 is -X, the image's left; bearing 180 is +Z, its down.
        for (wind, expected) in [(90.0, [-1.0, 0.0]), (180.0, [0.0, 1.0])] {
            let level = drifting(DECK, wind);
            let step = texels_per_metre(&level.skies[0], &level.skies[0].layers[0], 32) * 4.0;
            assert!((step - DVec2::from(expected)).length() < 1.0e-6, "{step}");
        }
    }

    #[test]
    fn a_horizon_layer_scrolls_with_the_wind_across_its_centre() {
        for facing in [0.0, 45.0, 170.0, 300.0_f32] {
            let kind = LayerKind::Horizon {
                distance: 100.0,
                arc: 180.0,
                facing,
            };
            let rate = |wind| {
                let level = drifting(kind, wind);
                texels_per_metre(&level.skies[0], &level.skies[0].layers[0], 32).x
            };
            assert!(rate(facing).abs() < 1.0e-6, "wind along the facing");
            assert!(rate(facing - 90.0) > 0.0, "wind to the viewer's right");
            assert!(rate(facing + 90.0) < 0.0, "wind to the viewer's left");
        }
    }

    #[test]
    fn a_horizon_layer_wider_than_half_the_ring_stands_still() {
        let level = drifting(
            LayerKind::Horizon {
                distance: 100.0,
                arc: 181.0,
                facing: 0.0,
            },
            90.0,
        );
        let mut motion = SkyMotion::default();
        motion.advance_to(100.0, &level, &[]);
        assert_eq!(motion.slide(0, 0), [0, 0]);
    }

    #[test]
    fn a_changing_speed_never_moves_what_has_already_slid() {
        let mut level = drifting(DECK, 180.0);
        level.skies[0].layers[0].speed = Driven {
            control: Some(0),
            from: 2.0,
            to: 40.0,
        };
        let mut motion = SkyMotion::default();
        motion.advance_to(7.0, &level, &[0.0]);
        let before = motion.slides[0][0];
        motion.advance_to(7.0, &level, &[1.0]);
        assert_eq!(before, motion.slides[0][0]);
        motion.advance_to(3.0, &level, &[1.0]);
        assert_eq!(before, motion.slides[0][0], "a clock that steps back");
    }
}
