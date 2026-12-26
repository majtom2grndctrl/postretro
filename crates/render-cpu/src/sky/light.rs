// How the moon, the city's glow and a streak light one sky texel, in stepped tones.
// See: context/lib/rendering_pipeline.md §7.3b · context/lib/resource_management.md §4.9

//! One result per texel, from its normal and its place on the sheet. Nothing
//! here follows light through a cloud: a texel is a painted chip of a flat sheet.

use glam::{Vec2, Vec3, Vec4Swizzles};

use super::frame::LayerRecord;
use super::texel::stepped;

/// Moonlight a texel gets whichever way it faces.
const MOON_EVERYWHERE: f32 = 0.2;
/// City glow a texel gets whichever way it faces, and what facing it adds.
const GLOW_EVERYWHERE: f32 = 0.05;
const GLOW_FACING: f32 = 1.05;
/// City glow straight overhead, against that over the city.
const GLOW_OVERHEAD: f32 = 0.3;
/// How far out the city's glow is whole, in sheet heights.
const GLOW_WHOLE: f32 = 2.4;
/// How far the glow's direction leans to the ground on an overhead sheet, and
/// toward the viewer on a horizon layer.
const GLOW_DOWN: f32 = 0.5;
const GLOW_TO_VIEWER: f32 = 0.3;
/// A streak's light hangs this far behind the sheet, in sheet heights.
const STREAK_BEHIND: f32 = 0.35;

/// What moon and glow add up to on a layer with no normals: painted art keeps
/// about the colour it was painted in under a lit city.
pub fn flat(moon: Vec3, glow: Vec3) -> Vec3 {
    moon * 5.1 + glow * 0.75
}

/// How much less glow a sheet far above the city takes.
pub fn glow_at_height(height: f32) -> f32 {
    (300.0 / height).min(1.0)
}

/// A streak's light over its run: quickly up, slowly down, gone at both ends.
pub fn streak_strength(control: f32) -> f32 {
    smoothstep(0.0, 0.15, control) * (1.0 - smoothstep(0.3, 1.0, control))
}

pub fn smoothstep(from: f32, to: f32, value: f32) -> f32 {
    let along = ((value - from) / (to - from)).clamp(0.0, 1.0);
    along * along * (3.0 - 2.0 * along)
}

/// Light on the texel in `cell`. `normal` is image right and image down.
pub fn on_texel(layer: &LayerRecord, cell: Vec2, normal: Vec2) -> Vec3 {
    let normal = normal.extend((1.0 - normal.length_squared()).max(0.0).sqrt());
    let moon_facing = (normal.x * layer.moon.w + normal.y * layer.glow.w).max(0.0);
    let mut light = layer.moon.xyz() * (MOON_EVERYWHERE + moon_facing * moon_facing.sqrt());
    if layer.is_horizon() {
        let toward = Vec3::new(0.0, 1.0, GLOW_TO_VIEWER).normalize();
        light += layer.glow.xyz() * (GLOW_EVERYWHERE + GLOW_FACING * normal.dot(toward).max(0.0));
        return stepped(light);
    }
    let out = (cell + 0.5 - layer.fade.zw()) * layer.streak.w;
    let toward = out.extend(GLOW_DOWN).normalize();
    let reach = GLOW_OVERHEAD + (1.0 - GLOW_OVERHEAD) * (out.length() / GLOW_WHOLE).min(1.0);
    light +=
        layer.glow.xyz() * ((GLOW_EVERYWHERE + GLOW_FACING * normal.dot(toward).max(0.0)) * reach);
    if layer.lights_streak() {
        let to = (layer.streak_place.xy() - out).extend(-STREAK_BEHIND);
        let squared = to.length_squared();
        let facing = (normal.dot(to) / squared.sqrt()).max(0.0);
        light +=
            layer.streak.xyz() * ((0.55 * facing * facing.sqrt() + 0.05) / (0.45 + 1.5 * squared));
    }
    stepped(light)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_streaks_light_is_gone_at_both_ends_of_its_run() {
        assert!(streak_strength(0.0).abs() < f32::EPSILON);
        assert!(streak_strength(1.0).abs() < f32::EPSILON);
        assert!(streak_strength(0.2) > 0.9);
    }

    // The example's moon and glow, against the mockup's skyline under power.
    #[test]
    fn a_lit_city_leaves_a_layer_with_no_normals_near_its_painted_colour() {
        let light = flat(Vec3::new(0.10, 0.16, 0.17), Vec3::new(0.62, 0.20, 0.075));
        assert!(
            (light - Vec3::new(0.98, 0.96, 0.93)).length() < 0.03,
            "{light}"
        );
    }
}
