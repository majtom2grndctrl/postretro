// One sky as one eye sees it: the uniform record the shader and its reference read.
// See: context/lib/rendering_pipeline.md §7.3b · context/lib/resource_management.md §4.9

use bytemuck::{Pod, Zeroable};
use glam::{Mat2, Vec2, Vec3, Vec4};
use postretro_level_format::sky::bounds::SHORTEST_BLINK_SECONDS;
use postretro_level_format::sky::{SkyHelperRule, SkyLayerKind, SkyRecord};

use super::description::{MAX_HELPERS, MAX_LAYERS, Transition, control_value, driven_number};
use super::drawn::DrawnControls;
use super::images::NO_IMAGE;
use super::light;
use super::motion::SkyMotion;
use super::place;
use super::plan::{LayerPlan, SkyPlan};
use super::texel::{streak_control, travel};
use crate::flash_clamp::LayerLimits;

/// Every helper a sky's layers may hold between them, on `glow` and `visible`.
pub const MAX_SKY_HELPERS: usize = MAX_LAYERS * MAX_HELPERS * 2;
/// Parallax stops here: a share of a layer's distance, on either kind.
const CLOSEST: f32 = 0.5;

/// `LayerRecord` flags. The shader names them alike.
pub const HORIZON: u32 = 1;
/// Columns go round: an overhead layer, or a full ring.
pub const GOES_ROUND: u32 = 1 << 1;
/// The image has soft alpha, so `visible` thins a texel before it goes.
pub const SOFT: u32 = 1 << 2;
/// A streak can light where the image is empty.
pub const STREAK_LIVE: u32 = 1 << 3;
/// Glow with no glow image: a streak's own colour.
pub const PLAIN_GLOW: u32 = 1 << 4;
/// A horizon layer that drifts and is no ring: its image slides past ends that
/// stay put, so it thins out before them.
pub const THIN_ENDS: u32 = 1 << 5;

/// `HelperRecord` rules. The first three are `Transition`'s.
pub const STUTTER: u32 = 0;
pub const FADE: u32 = 1;
pub const CUT: u32 = 2;
pub const STREAK: u32 = 3;
pub const BLINK: u32 = 4;

/// A layer, placed for one eye. Two kinds share the rows; each names its own.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
pub struct LayerRecord {
    /// Overhead: a ray's dot with xyz, over its dot with `plane`, plus w, is
    /// its column. Horizon: the facing's right in x and z, the eye along it
    /// in y, texels a radian in w.
    pub across: Vec4,
    /// Overhead: as `across`, for the row. Horizon: the facing in x and z, the
    /// eye along it in y, the eye's height in texels in w.
    pub down: Vec4,
    /// Overhead: the sheet's normal. Horizon: how far inside the ring the eye
    /// is, in x.
    pub plane: Vec4,
    /// Where the fade toward edge-on starts, one over its length, and the
    /// image's middle.
    pub fade: Vec4,
    /// Width, height, tiles across, flags.
    pub size: [u32; 4],
    /// First block of colour, normal and glow, and first tile of the skip map.
    pub first: [u32; 4],
    /// First helper, how many on `glow`, how many on `visible`.
    pub helpers: [u32; 4],
    /// How far the pattern has slid: whole texels right and down, then 256ths
    /// of one right and down.
    pub slide: [i32; 4],
    /// The dither's first block, width and height.
    pub dither: [u32; 4],
    /// Colour, and the way to the moon along image right.
    pub moon: Vec4,
    /// The city's colour here, and the way to the moon along image down.
    pub glow: Vec4,
    /// Light on a layer with no normals, and what scales its glow image.
    pub flat: Vec4,
    /// Where a streak's light hangs, in sheet heights from the pivot.
    pub streak_place: Vec4,
    /// That light now, and one texel in sheet heights.
    pub streak: Vec4,
}

impl LayerRecord {
    pub fn has(&self, flag: u32) -> bool {
        self.size[3] & flag != 0
    }

    pub fn is_horizon(&self) -> bool {
        self.has(HORIZON)
    }

    pub fn lights_streak(&self) -> bool {
        !self.is_horizon() && self.has(STREAK_LIVE)
    }
}

/// One helper: where its order map lies, and how far its control has gone.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
pub struct HelperRecord {
    /// An overhead layer's cells to map texels, column by column.
    pub turn: Vec4,
    /// The map texel under cell 0, then the streak's width or the blink's
    /// share, then the control's travel, the streak's control or the blink's
    /// phase.
    pub shift: Vec4,
    /// First block, width, height, rule.
    pub map: [u32; 4],
    /// A streak's colour.
    pub colour: Vec4,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
pub struct SkyFrame {
    pub eye: Vec4,
    pub zenith: Vec4,
    pub horizon: Vec4,
    /// Layers, then 1 to skip what cannot show.
    pub counts: [u32; 4],
    pub layers: [LayerRecord; MAX_LAYERS],
    pub helpers: [HelperRecord; MAX_SKY_HELPERS],
}

/// Who is looking, and what the level's controls say.
#[derive(Debug, Clone, Copy)]
pub struct SkyView<'a> {
    pub eye: Vec3,
    /// The peer's animation clock.
    pub seconds: f64,
    pub controls: &'a DrawnControls,
    pub skipping: bool,
}

impl SkyFrame {
    /// `sky` is the index `motion` knows `plan`'s sky by.
    pub fn pack(plan: &SkyPlan, sky: usize, motion: &SkyMotion, view: &SkyView<'_>) -> Self {
        let mut frame = Self::zeroed();
        let strength = driven_number(plan.sky.city_glow_strength, &view.controls.values);
        let glow = Vec3::from(plan.sky.city_glow) * strength;
        let mut next = 0;
        for (index, layer) in plan.layers.iter().enumerate() {
            let record = &mut frame.layers[index];
            *record = placed(layer, &plan.sky, glow, view.eye);
            record.slide = motion.slide(sky, index);
            record.helpers[0] = next as u32;
            let limits = if view.controls.limited {
                layer.limits
            } else {
                LayerLimits::default()
            };
            if limits.whole {
                record.size[3] &= !SOFT;
            }
            for helper in &layer.helpers {
                let written = helper.record(view, &limits);
                if written.map[3] == STREAK && written.shift.w > 0.0 {
                    record.size[3] |= STREAK_LIVE;
                    if let Some(place) = helper.light(view) {
                        record.streak_place = place.extend(0.0).extend(0.0);
                        let light =
                            written.colour.truncate() * light::streak_strength(written.shift.w);
                        record.streak = light.extend(record.streak.w);
                    }
                }
                frame.helpers[next] = written;
                next += 1;
            }
        }
        frame.eye = view.eye.extend(0.0);
        frame.zenith = Vec3::from(plan.sky.zenith).extend(0.0);
        // Half the city's glow lies along the horizon itself.
        frame.horizon = (Vec3::from(plan.sky.horizon) + glow * 0.5).extend(0.0);
        frame.counts = [plan.layers.len() as u32, u32::from(view.skipping), 0, 0];
        frame
    }
}

/// `layer`'s record with everything but its slide, helpers and streak.
fn placed(layer: &LayerPlan, sky: &SkyRecord, glow: Vec3, eye: Vec3) -> LayerRecord {
    let mut record = layer.record;
    let from_anchor = eye - Vec3::from(sky.anchor);
    let to_moon = -place::light_travel(sky.moon_angles.into());
    let (moon_way, glow) = match layer.kind {
        SkyLayerKind::Overhead {
            height,
            texel,
            tilt,
            facing,
        } => {
            let sheet = place::Sheet::new(height, tilt, facing);
            let toward = sheet.normal.dot(from_anchor);
            let eye = from_anchor - sheet.normal * (toward - sheet.distance * CLOSEST).max(0.0);
            let above = sheet.distance - sheet.normal.dot(eye);
            let axis = |along: Vec3, middle: f32| {
                let shift = (eye - sheet.pivot).dot(along) / texel + middle;
                (along * (above / texel)).extend(shift)
            };
            record.across = axis(sheet.right, record.fade.z);
            record.down = axis(sheet.down, record.fade.w);
            record.plane = sheet.normal.extend(0.0);
            record.streak = Vec4::new(0.0, 0.0, 0.0, texel / height);
            (
                Vec2::new(to_moon.dot(sheet.right), to_moon.dot(sheet.down)),
                glow * light::glow_at_height(height),
            )
        }
        SkyLayerKind::Horizon {
            distance,
            arc,
            facing,
        } => {
            let eye = distance.map_or(Vec3::ZERO, |distance| {
                (from_anchor / distance).clamp_length_max(CLOSEST)
            });
            let (right, toward) = (place::right_of(facing), place::bearing(facing));
            let texels = record.size[0] as f32 / arc.to_radians();
            record.across = Vec4::new(right.x, eye.dot(right), right.z, texels);
            record.down = Vec4::new(toward.x, eye.dot(toward), toward.z, eye.y * texels);
            record.plane = Vec4::new(1.0 - eye.x * eye.x - eye.z * eye.z, 0.0, 0.0, 0.0);
            (Vec2::new(to_moon.dot(right), -to_moon.y), glow)
        }
    };
    let moon_way = moon_way.normalize_or_zero();
    let moon = Vec3::from(sky.moon_colour);
    record.moon = moon.extend(moon_way.x);
    record.glow = glow.extend(moon_way.y);
    record.flat = light::flat(moon, glow).extend(record.flat.w);
    record
}

/// A helper's fixed half: its maps' places on the layer.
#[derive(Debug, Clone, PartialEq)]
pub struct HelperPlan {
    pub rule: SkyHelperRule,
    /// One a map, or one with no map.
    pub maps: Vec<PlacedMap>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlacedMap {
    /// An overhead layer's alone: a horizon layer's map lies on its image.
    pub turn: Mat2,
    pub shift: Vec2,
    /// First block, width, height.
    pub map: [u32; 3],
    /// A streak's light on an overhead layer, in sheet heights from the pivot.
    pub light: Option<Vec2>,
}

impl PlacedMap {
    pub const NONE: Self = Self {
        turn: Mat2::ZERO,
        shift: Vec2::ZERO,
        map: [NO_IMAGE, 0, 0],
        light: None,
    };
}

impl HelperPlan {
    fn shown(&self, view: &SkyView<'_>) -> &PlacedMap {
        let plays = match self.rule {
            SkyHelperRule::Streak { control, .. } => view.controls.plays_of(control),
            _ => 0,
        };
        &self.maps[plays % self.maps.len()]
    }

    fn light(&self, view: &SkyView<'_>) -> Option<Vec2> {
        let is_dark = match self.rule {
            SkyHelperRule::Streak { control, .. } => view.controls.is_unlit(control),
            _ => false,
        };
        self.shown(view).light.filter(|_| !is_dark)
    }

    fn record(&self, view: &SkyView<'_>, limits: &LayerLimits) -> HelperRecord {
        let shown = self.shown(view);
        let (rule, amount, value, colour) = match self.rule {
            SkyHelperRule::DrivenBy {
                control,
                transition,
            } => (
                match transition {
                    Transition::Stutter if limits.cuts || view.controls.cuts(control) => CUT,
                    asked => asked as u32,
                },
                0.0,
                travel(control_value(&view.controls.values, control)),
                Vec3::ONE,
            ),
            SkyHelperRule::Streak {
                control,
                width,
                colour,
                ..
            } => (
                STREAK,
                width,
                streak_control(control_value(&view.controls.streaks, control)),
                Vec3::from(colour),
            ),
            SkyHelperRule::Blink { share, .. } if limits.steady => (BLINK, share, 0.0, Vec3::ONE),
            SkyHelperRule::Blink { seconds, share } => {
                let period = f64::from(seconds.max(SHORTEST_BLINK_SECONDS));
                let phase = (view.seconds / period).rem_euclid(1.0) as f32;
                (BLINK, share, phase, Vec3::ONE)
            }
        };
        HelperRecord {
            turn: Vec4::from_array(shown.turn.to_cols_array()),
            shift: shown.shift.extend(amount).extend(value),
            map: [shown.map[0], shown.map[1], shown.map[2], rule],
            colour: colour.extend(0.0),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // WebGPU guarantees 64 KiB of uniform binding, and older adapters 16.
    #[test]
    fn the_largest_sky_fits_the_smallest_uniform_binding() {
        assert!(size_of::<SkyFrame>() <= 16 * 1024);
        assert_eq!(size_of::<LayerRecord>() % 16, 0);
        assert_eq!(size_of::<HelperRecord>() % 16, 0);
    }

    #[test]
    fn a_transition_is_its_rules_number() {
        assert_eq!(Transition::Stutter as u32, STUTTER);
        assert_eq!(Transition::Fade as u32, FADE);
        assert_eq!(Transition::Cut as u32, CUT);
    }
}
