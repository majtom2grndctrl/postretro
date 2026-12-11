// One light's direct term at a texel: contribution, direction, reach, falloff, spot cone and the coverage floor.
// See: context/lib/build_pipeline.md §Compiler pipeline (step 12)

use glam::Vec3;

use crate::bake_math;
use crate::map_data::{FalloffModel, LightType, MapLight};
use crate::texel_footprint::{TexelSampler, TexelSite};

#[cfg(test)]
use super::soft_visibility;

/// Lambert contribution from one light plus the unit vector toward the light.
/// `pub(crate)` so the animated weight-map baker produces identical irradiance —
/// chunk boundaries must agree with the static bake or seams appear.
pub(crate) fn light_contribution_and_direction(
    light: &MapLight,
    surface_point: Vec3,
    surface_normal: Vec3,
) -> (Vec3, Vec3) {
    match light.light_type {
        LightType::Point => {
            let to_light = Vec3::new(
                light.origin.x as f32 - surface_point.x,
                light.origin.y as f32 - surface_point.y,
                light.origin.z as f32 - surface_point.z,
            );
            let dist = to_light.length();
            if dist < 1.0e-4 {
                return (Vec3::ZERO, Vec3::Y);
            }
            let l = to_light / dist;
            let ndotl = surface_normal.dot(l).max(0.0);
            if ndotl <= 0.0 {
                return (Vec3::ZERO, l);
            }
            let atten = falloff(light, dist);
            (
                Vec3::from(light.color) * (light.intensity * ndotl * atten),
                l,
            )
        }
        LightType::Spot => {
            let to_light = Vec3::new(
                light.origin.x as f32 - surface_point.x,
                light.origin.y as f32 - surface_point.y,
                light.origin.z as f32 - surface_point.z,
            );
            let dist = to_light.length();
            if dist < 1.0e-4 {
                return (Vec3::ZERO, Vec3::Y);
            }
            let l = to_light / dist;
            let ndotl = surface_normal.dot(l).max(0.0);
            if ndotl <= 0.0 {
                return (Vec3::ZERO, l);
            }
            let atten = falloff(light, dist);
            let cone = spot_cone(light, -l);
            (
                Vec3::from(light.color) * (light.intensity * ndotl * atten * cone),
                l,
            )
        }
        LightType::Directional => {
            let l = directional_light_direction(light);
            let ndotl = surface_normal.dot(l).max(0.0);
            if ndotl <= 0.0 {
                return (Vec3::ZERO, l);
            }
            (Vec3::from(light.color) * (light.intensity * ndotl), l)
        }
        LightType::Area => {
            // The windowed polygon term, in f64 like the rest of the polygon
            // maths; its direction is the clipped irradiance vector.
            let Some(emitter) = light.area.as_ref() else {
                return (Vec3::ZERO, Vec3::ZERO);
            };
            let (irradiance, vector) = emitter.windowed_irradiance(
                surface_point.as_dvec3(),
                surface_normal.as_dvec3(),
                f64::from(light.falloff_range),
            );
            if irradiance <= 0.0 {
                return (Vec3::ZERO, Vec3::ZERO);
            }
            let direction = vector.normalize_or_zero().as_vec3();
            (
                Vec3::from(light.color) * (light.intensity * irradiance as f32),
                direction,
            )
        }
    }
}

/// Whether `light` can have a direct term at a texel for some intensity and
/// colour: [`light_contribution_and_direction`]'s geometric factors, each
/// tested where it returns or multiplies in an exact zero. A texel where this
/// is false has contribution exactly zero (or NaN) at every intensity and
/// colour, so it is never a covered record; where it is true, the photometric
/// test (`contribution_covers_shadowmask`) decides. The lightmap partitions
/// record visibility over this set, so they hold no photometric field, and
/// apply the photometric test when they meet the light's current colour.
/// Keep it in step with `light_contribution_and_direction`.
pub(crate) fn light_texel_reached(
    light: &MapLight,
    surface_point: Vec3,
    surface_normal: Vec3,
) -> bool {
    match light.light_type {
        LightType::Point | LightType::Spot => {
            let to_light = Vec3::new(
                light.origin.x as f32 - surface_point.x,
                light.origin.y as f32 - surface_point.y,
                light.origin.z as f32 - surface_point.z,
            );
            let dist = to_light.length();
            if dist < 1.0e-4 {
                return false;
            }
            let l = to_light / dist;
            let ndotl = surface_normal.dot(l).max(0.0);
            if ndotl <= 0.0 || falloff(light, dist) == 0.0 {
                return false;
            }
            light.light_type == LightType::Point || spot_cone(light, -l) != 0.0
        }
        LightType::Directional => {
            let l = directional_light_direction(light);
            surface_normal.dot(l).max(0.0) > 0.0
        }
        LightType::Area => {
            let Some(emitter) = light.area.as_ref() else {
                return false;
            };
            let (irradiance, _) = emitter.windowed_irradiance(
                surface_point.as_dvec3(),
                surface_normal.as_dvec3(),
                f64::from(light.falloff_range),
            );
            // NaN passes, as it passes the contribution's own `<= 0` exit.
            irradiance > 0.0 || irradiance.is_nan()
        }
    }
}

/// Whether `light` contributes nothing at any texel whatever its geometry:
/// zero intensity or black colour. Every contribution is then exactly zero
/// (or NaN), so the light covers no texel and its partitions are empty.
pub(crate) fn light_is_dark(light: &MapLight) -> bool {
    light.intensity == 0.0 || light.color == [0.0; 3]
}

/// The direct-contribution floor that gates the bake's `None` result in
/// `light_texel_contribution_and_visibility_with`. `light_texel_is_covered`
/// (test-only) reuses it as a coverage oracle, so tests agree with the bake.
pub(crate) const LIGHT_TEXEL_CONTRIBUTION_EPSILON_SQUARED: f32 = 1.0e-12;

pub(crate) fn contribution_covers_shadowmask(contribution_squared: f32) -> bool {
    contribution_squared > LIGHT_TEXEL_CONTRIBUTION_EPSILON_SQUARED
}

#[cfg(test)]
/// Whether a light geometrically covers a texel before any visibility ray.
pub(crate) fn light_texel_is_covered(
    light: &MapLight,
    world_p: Vec3,
    surface_normal: Vec3,
) -> bool {
    let (contribution, _) = light_contribution_and_direction(light, world_p, surface_normal);
    contribution_covers_shadowmask(contribution.length_squared())
}

/// One light's contribution to a single atlas texel: the shadowed irradiance
/// (RGB) and the unnormalized weighted direction (`to_light * luminance`),
/// the exact two terms the monolithic oracle accumulates per light
/// before the per-texel `irr` sum and `weighted_dir.normalize()`.
///
/// Factored out so the monolithic oracle and generic per-light consumers share
/// byte-identical math — the cache's bit-for-bit composite gate depends on both
/// paths producing the same float terms in the same order.
///
/// `trace(from, to)` is the segment-clear closure the caller wraps around its
/// own `segment_clear`, and `reach` and `lead_in` the footprint's wall tests
/// (see [`TexelSampler::visibility`]); it returns `(Vec3::ZERO, Vec3::ZERO)` when
/// the light contributes nothing (below the irradiance floor or fully
/// occluded), so an out-of-range light adds exactly `0.0` — the property that
/// makes per-light layers sum back to the monolithic result.
pub(crate) fn light_texel_contribution(
    light: &MapLight,
    site: &TexelSite,
    sampler: &TexelSampler,
    trace: impl Fn(Vec3, Vec3) -> bool,
    reach: impl Fn(Vec3, Vec3) -> bool,
    lead_in: impl Fn(Vec3, Vec3) -> bool,
) -> (Vec3, Vec3) {
    let (irr, weighted_dir, _) =
        light_texel_contribution_and_visibility_with(light, site.world_p, site.normal, || {
            sampler.visibility(light, site, trace, reach, lead_in)
        });
    (irr, weighted_dir)
}

/// [`light_texel_contribution_and_visibility_with`] fed the centre-point
/// `soft_visibility`: the floor-disabled texel path at one texel, without a
/// chart frame.
#[cfg(test)]
pub(crate) fn light_texel_contribution_and_visibility(
    light: &MapLight,
    world_p: Vec3,
    surface_normal: Vec3,
    seed: u64,
    area_sample_count: u32,
    trace: impl Fn(Vec3, Vec3) -> bool,
) -> (Vec3, Vec3, Option<f32>) {
    light_texel_contribution_and_visibility_with(light, world_p, surface_normal, || {
        soft_visibility(
            world_p,
            surface_normal,
            light,
            seed,
            area_sample_count,
            trace,
        )
    })
}

/// Single-light texel bake plus the raw visibility used by ShadowmaskAtlas.
///
/// The returned visibility is `None` when the light has no direct term at this
/// texel (out of range, backfacing, outside spot cone, etc.). Otherwise it is
/// exactly the raw value `visibility` returns, which the irradiance path
/// multiplies into the unshadowed direct term, including `Some(0.0)` for fully
/// occluded but otherwise contributing texels. `visibility` runs only for a
/// covered texel, so an unreached texel traces nothing.
pub(crate) fn light_texel_contribution_and_visibility_with(
    light: &MapLight,
    world_p: Vec3,
    surface_normal: Vec3,
    visibility: impl FnOnce() -> f32,
) -> (Vec3, Vec3, Option<f32>) {
    let (contribution, to_light) = light_contribution_and_direction(light, world_p, surface_normal);
    if !contribution_covers_shadowmask(contribution.length_squared()) {
        return (Vec3::ZERO, Vec3::ZERO, None);
    }
    // Lightmaps always bake shadowed: an occluded texel goes dark so a
    // `static_light_map` light's static shadow lives in the atlas. The
    // visibility is the `[0,1]` unoccluded fraction over the texel's receiver
    // footprint and an area sample of the emitter. `sdf` lights are filtered
    // out of the static set upstream (their direct shadow resolves at
    // runtime), so no double-shadow.
    let v = visibility();
    if v <= 0.0 {
        return (Vec3::ZERO, Vec3::ZERO, Some(0.0));
    }
    let irr = contribution * v;
    // Weight the dominant-direction accumulation by `v` too: in a penumbra a
    // partially-occluded light should bias the baked direction less than a
    // fully-visible one, matching the softened irradiance it contributes.
    let lum = (contribution.x + contribution.y + contribution.z) * v;
    let weighted_dir = to_light * lum;
    (irr, weighted_dir, Some(v))
}

pub(crate) fn falloff(light: &MapLight, distance: f32) -> f32 {
    let range = light.falloff_range.max(1.0e-4);
    match light.falloff_model {
        FalloffModel::Linear => (1.0 - distance / range).clamp(0.0, 1.0),
        FalloffModel::InverseDistance => {
            if distance > range {
                0.0
            } else {
                1.0 / distance.max(1.0e-4)
            }
        }
        FalloffModel::InverseSquared => {
            if distance > range {
                0.0
            } else {
                let d2 = (distance * distance).max(1.0e-4);
                1.0 / d2
            }
        }
    }
}

/// The unit vector toward a directional light, as its direct term reads it.
/// The chart coverage cull evaluates N·L with it, so a sun pair it drops is
/// the bake's own zero.
pub(crate) fn directional_light_direction(light: &MapLight) -> Vec3 {
    let aim = Vec3::from(light.cone_direction.unwrap_or([0.0, -1.0, 0.0]));
    (-aim).normalize_or_zero()
}

/// A spot's aim and its inner and outer half-angles in radians, defaults
/// applied, as [`spot_cone`] reads them; the chart coverage cull reads the
/// same.
pub(crate) fn spot_cone_angles(light: &MapLight) -> (Vec3, f32, f32) {
    let aim = Vec3::from(light.cone_direction.unwrap_or([0.0, -1.0, 0.0])).normalize_or_zero();
    let inner = light.cone_angle_inner.unwrap_or(0.0);
    let outer = light.cone_angle_outer.unwrap_or(inner + 0.01);
    (aim, inner, outer)
}

fn spot_cone(light: &MapLight, light_to_surface: Vec3) -> f32 {
    let (aim, inner, outer) = spot_cone_angles(light);
    let cos_inner = bake_math::cos(inner);
    let cos_outer = bake_math::cos(outer);
    let cos_theta = aim.dot(light_to_surface.normalize_or_zero());
    smoothstep(cos_outer, cos_inner, cos_theta)
}

fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0).max(1.0e-4)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
