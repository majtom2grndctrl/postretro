// What one capture's picture shows.

use std::fs;
use std::path::Path;

use image::RgbaImage;

use super::runspec::{Frame, View};
use super::{MapPoint, map_axes};
use crate::support::load_capture_rgba;

/// How far a channel must lead the others, out of 255, to count as that hue.
/// Every coloured thing in the fixtures is a pure hue among greys.
const HUE_LEAD: u8 = 20;

#[derive(Clone, Copy, Debug)]
pub(crate) enum Hue {
    Red,
    Green,
    Blue,
    Magenta,
}

/// One capture's PNG.
#[derive(Clone)]
pub(crate) struct Shot {
    pub(crate) frame: Frame,
    pub(crate) png: Vec<u8>,
    pub(crate) image: RgbaImage,
}

impl Shot {
    pub(super) fn read(frame: Frame, path: &Path) -> Self {
        Self {
            frame,
            png: fs::read(path).expect("the engine wrote the PNG"),
            image: load_capture_rgba(path),
        }
    }

    /// The pixels of `hue`, wherever the picture has them.
    pub(crate) fn hue(&self, hue: Hue) -> Vec<[u32; 2]> {
        self.pixels(|[r, g, b]| {
            let (weakest, rest) = match hue {
                Hue::Red => (r, g.max(b)),
                Hue::Green => (g, r.max(b)),
                Hue::Blue => (b, r.max(g)),
                Hue::Magenta => (r.min(b), g),
            };
            weakest > rest.saturating_add(HUE_LEAD)
        })
    }

    pub(crate) fn pixels(&self, wanted: impl Fn([u8; 3]) -> bool) -> Vec<[u32; 2]> {
        self.image
            .enumerate_pixels()
            .filter(|(_, _, pixel)| wanted([pixel.0[0], pixel.0[1], pixel.0[2]]))
            .map(|(x, y, _)| [x, y])
            .collect()
    }

    /// Where `point` lands in the picture, in pixels.
    pub(crate) fn project(&self, point: MapPoint) -> [f32; 2] {
        let (position, yaw_deg, pitch_deg, fov_deg) = match self.frame.view {
            View::Camera(camera) => (camera.position, 0.0, camera.pitch_deg, camera.fov_deg),
            View::Eye(eye) => (
                map_axes(eye.position),
                eye.yaw_deg,
                eye.pitch_deg,
                eye.fov_deg,
            ),
            View::Player | View::PlayerWithWeapon => {
                panic!("say where the player stood, with `seen_from`")
            }
        };
        let offset: [f32; 3] = std::array::from_fn(|axis| point[axis] - position[axis]);
        let (sin, cos) = f32::to_radians(yaw_deg).sin_cos();
        let ahead = offset[0] * cos + offset[1] * sin;
        let left = offset[1] * cos - offset[0] * sin;
        let up = offset[2];
        let (sin, cos) = f32::to_radians(pitch_deg).sin_cos();
        let depth = ahead * cos + up * sin;
        assert!(depth > 0.0, "{point:?} is behind the camera");
        let [width, height] = self.frame.resolution.map(|size| size as f32);
        let focal = width / 2.0 / f32::to_radians(fov_deg / 2.0).tan();
        [
            width / 2.0 - focal * left / depth,
            height / 2.0 - focal * (up * cos - ahead * sin) / depth,
        ]
    }

    /// This picture, taken from `view`: what [`Self::project`] needs to be told
    /// of the player's own.
    pub(crate) fn seen_from(&self, view: View) -> Self {
        Self {
            frame: Frame { view, ..self.frame },
            ..self.clone()
        }
    }

    /// Mean linear light of the 5x5 pixels around `point`.
    pub(crate) fn light_at(&self, point: MapPoint) -> [f32; 3] {
        const REACH: i32 = 2;
        let [x, y] = self.project(point).map(|pixel| pixel.floor() as i32);
        let [width, height] = self.frame.resolution.map(|size| size as i32);
        assert!(
            (REACH..width - REACH).contains(&x) && (REACH..height - REACH).contains(&y),
            "{point:?} lands at {x}, {y}, outside the picture"
        );
        let mut sum = [0.0; 3];
        for (dx, dy) in (-REACH..=REACH).flat_map(|dx| (-REACH..=REACH).map(move |dy| (dx, dy))) {
            let pixel = self.image.get_pixel((x + dx) as u32, (y + dy) as u32);
            for (total, encoded) in sum.iter_mut().zip(pixel.0) {
                *total += linear(encoded);
            }
        }
        sum.map(|total| total / ((2 * REACH + 1) * (2 * REACH + 1)) as f32)
    }
}

/// How many pixels differ by more than `slack` in some channel, out of 255.
pub(crate) fn differing_pixels(one: &Shot, other: &Shot, slack: u8) -> usize {
    pixels_apart(one, other, slack).len()
}

/// Which pixels differ by more than `slack` in some channel, out of 255.
pub(crate) fn pixels_apart(one: &Shot, other: &Shot, slack: u8) -> Vec<[u32; 2]> {
    assert_eq!(one.image.dimensions(), other.image.dimensions());
    one.image
        .enumerate_pixels()
        .zip(other.image.pixels())
        .filter(|((_, _, one), other)| {
            let channels = one.0.iter().zip(other.0);
            channels
                .into_iter()
                .any(|(one, other)| one.abs_diff(other) > slack)
        })
        .map(|((x, y, _), _)| [x, y])
        .collect()
}

/// Mean position of `pixels`.
pub(crate) fn centroid(pixels: &[[u32; 2]]) -> [f32; 2] {
    assert!(!pixels.is_empty(), "no such pixel in the picture");
    let mean = |axis: usize| {
        pixels.iter().map(|pixel| pixel[axis] as f32).sum::<f32>() / pixels.len() as f32
    };
    [mean(0), mean(1)]
}

/// How far each of `shots` is from `baked` to `promoted`, over the pixels those
/// two draw apart. They are one view with a light's shadow wholly baked and
/// wholly promoted, so this is the promotion weight a shot shows.
pub(crate) fn shown_weights<const N: usize>(
    baked: &Shot,
    promoted: &Shot,
    shots: [&Shot; N],
) -> [f32; N] {
    /// Fewer than the smallest shadow measured covers.
    const MIN_PIXELS: usize = 100;
    /// Of linear light: several steps of an 8-bit channel at these levels.
    const MIN_SHADOW: f32 = 0.03;
    let light = |shot: &Shot, [x, y]: [u32; 2]| linear(shot.image.get_pixel(x, y).0[0]);
    let shadow: Vec<[u32; 2]> = baked
        .image
        .enumerate_pixels()
        .map(|(x, y, _)| [x, y])
        .filter(|&at| light(baked, at) - light(promoted, at) > MIN_SHADOW)
        .collect();
    assert!(
        shadow.len() >= MIN_PIXELS,
        "the promoted light's shadow covers {} pixels",
        shadow.len()
    );
    let total = |shot: &Shot| shadow.iter().map(|&at| light(shot, at)).sum::<f32>();
    let [none, whole] = [baked, promoted].map(total);
    shots.map(|shot| (none - total(shot)) / (none - whole))
}

/// The linear value of an sRGB-encoded channel. A capture's highlight curve is
/// the identity below 0.98, so under that these are the scene's own values.
fn linear(encoded: u8) -> f32 {
    let value = f32::from(encoded) / 255.0;
    if value <= 0.04045 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}
