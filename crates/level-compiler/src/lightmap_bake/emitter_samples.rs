// Where a shadow ray aims on an emitter: the seeded sphere and cone lattices, the hard-ray target and the emitter radius.
// See: context/lib/build_pipeline.md §Compiler pipeline (step 12)

use glam::{DVec2, Quat, Vec3};

use super::DIRECTIONAL_LIGHT_RAY_LENGTH_METERS;
use crate::area_light::AreaSampler;
use crate::bake_math;
use crate::map_data::{LightType, MapLight};

/// Rotates the Fibonacci lattice off its axis so axis-aligned light directions
/// don't land on a degenerate sample, and lets the per-texel `seed` decorrelate
/// adjacent texels. Same "PHBAKER" convention as `sh_bake.rs` — the two bakers
/// share the constant value (not the symbol) so their soft-shadow sampling reads
/// identically. No RNG: identical input yields byte-identical output.
pub(super) const SAMPLING_LATTICE_OFFSET: u64 = 0x5048_4542_414b_4552; // "PHBAKER"

/// Un-rotated (seed == 0) sample direction for index `i` of `count`, using the
/// emitter's per-light-type lattice mapping. Used only to pick emitter samples
/// (`probe_indices`, the texel footprint's per-texel pairing, which turns it by
/// [`emitter_lattice_spin`], and the embedded-emitter test
/// `texel_footprint::embedded_emitter_fraction`, which casts the seed-0
/// lattice as ray directions from the light centre); the live sampling
/// re-derives targets through `area_sample_target` with the real seed. The
/// Point/Spot arm must stay light-independent: `SoftProbes::new` and the
/// footprint memo key their lattices by count alone, and the emitter test
/// relies on it too.
pub(crate) fn probe_sample_direction(light: &MapLight, i: u32, count: u32) -> Vec3 {
    match light.light_type {
        // An area light never reads this lattice: its samples come from
        // the polygon lattice through `AreaSampler`, per receiver.
        LightType::Point | LightType::Spot | LightType::Area => {
            fibonacci_sphere_sample(i, count, 0)
        }
        LightType::Directional => {
            let aim = Vec3::from(light.cone_direction.unwrap_or([0.0, -1.0, 0.0]));
            let to_light = (-aim).normalize_or_zero();
            let half_angle = light.angular_diameter.to_radians() * 0.5;
            cone_jittered_direction(to_light, half_angle, i, count, 0)
        }
    }
}

/// The emitter extent soft visibility samples: the sphere radius of a point or
/// spot light, the angular diameter of a sun. `<= 0` is an authored hard edge.
pub(crate) fn emitter_radius(light: &MapLight) -> f32 {
    match light.light_type {
        LightType::Point | LightType::Spot => light.light_size,
        LightType::Directional => light.angular_diameter,
        // Translation normalises `light_size` to 0. An area light's samples
        // come from its polygon lattice, never this radius, and its emitter
        // sphere is `MapLight::emitter_sphere`. A reader that takes one
        // target for a zero radius gets `hard_ray_target`'s, on a polygon.
        LightType::Area => 0.0,
    }
}

/// Single hard-ray target for the `radius <= 0` hard edge (see the note in
/// `soft_visibility` on the removed `shadow_visible`): the light origin for
/// Point/Spot, or a far point along `-cone_direction` for Directional.
///
/// An area light's origin is its centroid, which can sit inside a pillar or
/// on the glass, so its one target is the solid-angle median of the
/// polygons whose front half-space holds `surface_point`
/// ([`AREA_MEDIAN_SAMPLE`]), lifted off its polygon; the centroid only when
/// no polygon faces the point, where the light has no term.
pub(crate) fn hard_ray_target(surface_point: Vec3, light: &MapLight) -> Vec3 {
    match light.light_type {
        LightType::Area => light
            .area
            .as_ref()
            .and_then(|emitter| AreaSampler::new(emitter, surface_point.as_dvec3(), None))
            .map_or(light.origin.as_vec3(), |sampler| {
                sampler.sample(AREA_MEDIAN_SAMPLE).target.as_vec3()
            }),
        LightType::Point | LightType::Spot => Vec3::new(
            light.origin.x as f32,
            light.origin.y as f32,
            light.origin.z as f32,
        ),
        LightType::Directional => {
            let aim = Vec3::from(light.cone_direction.unwrap_or([0.0, -1.0, 0.0]));
            let to_light = (-aim).normalize_or_zero();
            surface_point + to_light * DIRECTIONAL_LIGHT_RAY_LENGTH_METERS
        }
    }
}

/// The lattice point an area light's single target maps from: the middle of
/// both axes, the median of the faced polygons' solid angle.
const AREA_MEDIAN_SAMPLE: DVec2 = DVec2::new(0.5, 0.5);

/// Stratified area-sample target for sample index `i` of `full_samples` (the
/// area-sample-count knob; the lattice's stratification denominator).
/// Point/Spot → a point on the emitter sphere of radius `light_size` at the light
/// origin. Directional → a far point along a direction jittered within the cone of
/// half-angle `angular_diameter/2` about `-cone_direction`, at the shared far
/// distance (`DIRECTIONAL_LIGHT_RAY_LENGTH_METERS`, same for every directional
/// sample). The lattice is rotated by `seed` so adjacent texels decorrelate.
pub(crate) fn area_sample_target(
    surface_point: Vec3,
    light: &MapLight,
    seed: u64,
    i: u32,
    full_samples: u32,
) -> Vec3 {
    match light.light_type {
        // An area light samples its polygon lattice instead
        // (`area_soft_visibility`, `texel_footprint`'s area arm); its
        // `light_size` is 0, so this would read its centroid.
        LightType::Point | LightType::Spot | LightType::Area => {
            let center = Vec3::new(
                light.origin.x as f32,
                light.origin.y as f32,
                light.origin.z as f32,
            );
            center + fibonacci_sphere_sample(i, full_samples, seed) * light.light_size
        }
        LightType::Directional => {
            let aim = Vec3::from(light.cone_direction.unwrap_or([0.0, -1.0, 0.0]));
            let to_light = (-aim).normalize_or_zero();
            let half_angle = light.angular_diameter.to_radians() * 0.5;
            let dir = cone_jittered_direction(to_light, half_angle, i, full_samples, seed);
            surface_point + dir * DIRECTIONAL_LIGHT_RAY_LENGTH_METERS
        }
    }
}

/// The fraction of a full turn `seed` rotates an emitter lattice by.
fn lattice_seed_turn(seed: u64) -> f32 {
    ((seed ^ SAMPLING_LATTICE_OFFSET) & 0xFFFF_FFFF) as f32 / u32::MAX as f32
}

/// The rotation `seed` applies to an emitter's whole lattice: the direction
/// [`area_sample_target`] uses for sample `i` is this rotation of
/// [`probe_sample_direction`]`(light, i, count)`. The sphere lattice turns
/// about +Y and a sun's cone about its axis, each by the azimuth between this
/// seed's turn and seed 0's (which the lattice offset makes non-zero).
pub(crate) fn emitter_lattice_spin(light: &MapLight, seed: u64) -> Quat {
    let angle = (lattice_seed_turn(seed) - lattice_seed_turn(0)) * std::f32::consts::TAU;
    match light.light_type {
        // `fibonacci_sphere_sample` adds the angle to an azimuth that runs
        // from +X toward +Z: a negative turn about +Y. An area light's
        // lattice shifts by its own seed (`area_lattice_point`), never this.
        LightType::Point | LightType::Spot | LightType::Area => {
            bake_math::quat_from_rotation_y(-angle)
        }
        LightType::Directional => {
            let aim = Vec3::from(light.cone_direction.unwrap_or([0.0, -1.0, 0.0]));
            bake_math::quat_from_axis_angle((-aim).normalize_or_zero(), angle)
        }
    }
}

/// Sample `i` of `count` on the unit sphere via the Fibonacci lattice, rotated by
/// `seed`. Mirrors `sh_bake.rs::sphere_directions` so both bakers share the same
/// low-discrepancy, RNG-free convention.
fn fibonacci_sphere_sample(i: u32, count: u32, seed: u64) -> Vec3 {
    let phi = std::f32::consts::PI * (3.0 - (5.0_f32).sqrt()); // golden angle
    let seed_offset = lattice_seed_turn(seed);
    let t = (i as f32 + 0.5) / count as f32;
    let y = 1.0 - 2.0 * t;
    let radius = (1.0 - y * y).max(0.0).sqrt();
    let theta = phi * i as f32 + seed_offset * std::f32::consts::TAU;
    Vec3::new(
        bake_math::cos(theta) * radius,
        y,
        bake_math::sin(theta) * radius,
    )
    .normalize_or_zero()
}

/// Direction jittered within a cone of half-angle `half_angle` about `axis`, using
/// the Fibonacci lattice mapped onto the spherical cap (equal-area in `cos(theta)`),
/// rotated by `seed`. Same RNG-free convention as `fibonacci_sphere_sample`.
fn cone_jittered_direction(axis: Vec3, half_angle: f32, i: u32, count: u32, seed: u64) -> Vec3 {
    let phi = std::f32::consts::PI * (3.0 - (5.0_f32).sqrt()); // golden angle
    let seed_offset = lattice_seed_turn(seed);
    let t = (i as f32 + 0.5) / count as f32;
    // Equal-area cap mapping: cos(theta) ramps linearly from the rim to the axis.
    let cos_theta = 1.0 - t * (1.0 - bake_math::cos(half_angle));
    let sin_theta = (1.0 - cos_theta * cos_theta).max(0.0).sqrt();
    let azimuth = phi * i as f32 + seed_offset * std::f32::consts::TAU;
    // Local sample around +Z, then rotate the +Z basis onto `axis`.
    let local = Vec3::new(
        bake_math::cos(azimuth) * sin_theta,
        bake_math::sin(azimuth) * sin_theta,
        cos_theta,
    );
    let (tangent, bitangent) = orthonormal_basis(axis);
    (tangent * local.x + bitangent * local.y + axis * local.z).normalize_or_zero()
}

/// Right-handed orthonormal basis whose third axis is `n`. Deterministic branch on
/// `n.z` avoids a degenerate cross product when `n` is near the world Z axis.
fn orthonormal_basis(n: Vec3) -> (Vec3, Vec3) {
    let helper = if n.z.abs() < 0.999 { Vec3::Z } else { Vec3::X };
    let tangent = helper.cross(n).normalize_or_zero();
    let bitangent = n.cross(tangent);
    (tangent, bitangent)
}
