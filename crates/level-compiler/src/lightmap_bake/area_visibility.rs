// Area-light visibility over the polygon lattice: the weighted texel estimator, probe-point samples and one-sample twin.
// See: context/lib/build_pipeline.md §Compiler pipeline (step 12)

use glam::{DVec2, DVec3, Vec3};

use super::RAY_EPSILON;
use super::soft_visibility::{SOFT_PROBE_SAMPLES, SoftProbes};
use crate::area_light::{
    AreaSampler, area_lattice_point, one_sample_visibility, weighted_visibility,
};
use crate::map_data::{LightType, MapLight};
use crate::texel_footprint::ProbeEarlyOut;

/// The centre-point sampler's area-light arm: the Heitz–Hill–McGuire ratio
/// estimator Σ w·V / Σ w over the polygon lattice
/// ([`area_lattice_point`]) that [`AreaSampler`] maps uniformly in solid
/// angle onto the polygons whose front half-space holds the receiver, each
/// sample weighted by its cosθ at the receiver (research.md §2). Every
/// target lies on a faced polygon, lifted off it by the tracer tolerance, so
/// no ray aims at the light's origin or ends on the face it targets.
///
/// The probe subset is traced first. Agreeing probes end the trace as for a
/// sphere, all blocked storing 0 and all clear 1, but agreement counts only
/// the probes that carry weight ([`ProbeEarlyOut::ends_weighted`]): the
/// lattice is not clipped to the receiver's horizon, so where the receiver's
/// plane cuts a polygon every probe can lie below it, blocked by the receiver
/// itself, on a lit texel. Probes with no weight between them escalate. A
/// texel no polygon faces, and one whose every lattice sample carries weight
/// 0, stores 0 (research.md O8). [`area_clear_visibility`] is what this
/// returns when every segment is clear.
pub(super) fn area_soft_visibility(
    surface_point: Vec3,
    surface_normal: Vec3,
    light: &MapLight,
    seed: u64,
    probes: SoftProbes,
    early_out: ProbeEarlyOut,
    trace: impl Fn(Vec3, Vec3) -> bool,
) -> f32 {
    let Some(sampler) = area_sampler(light, surface_point, surface_normal) else {
        return 0.0;
    };
    let origin = surface_point + surface_normal * RAY_EPSILON;
    let SoftProbes {
        full_samples,
        probes,
    } = probes;
    // (weight, clear) per traced sample, probes first.
    let trace_sample = |i: u32| -> (f64, bool) {
        let sample = sampler.sample(area_lattice_point(i, full_samples, seed));
        (sample.weight, trace(origin, sample.target.as_vec3()))
    };
    let mut traced: Vec<(f64, bool)> = Vec::with_capacity(full_samples as usize);
    traced.extend(probes.iter().map(|&i| trace_sample(i)));
    if early_out.ends_weighted(&traced) {
        return weighted_visibility(traced) as f32;
    }
    traced.extend(
        (0..full_samples)
            .filter(|i| !probes.contains(i))
            .map(trace_sample),
    );
    weighted_visibility(traced) as f32
}

/// The solid-angle sampler over `light`'s polygons as a texel at
/// `surface_point` facing `surface_normal` sees them; `None` for a light
/// that is not a resolved area light, or a receiver no polygon faces.
pub(crate) fn area_sampler(
    light: &MapLight,
    surface_point: Vec3,
    surface_normal: Vec3,
) -> Option<AreaSampler<'_>> {
    let emitter = light.area.as_ref()?;
    AreaSampler::new(
        emitter,
        surface_point.as_dvec3(),
        Some(surface_normal.as_dvec3()),
    )
}

/// What an area light's texel sampler stores when every segment it would
/// trace is clear: 1 when any of its `full_samples` lattice samples carries
/// weight, else 0 (research.md O8). The tile shaft cull stores this, so a
/// clear tile matches the traced walk byte for byte.
pub(crate) fn area_clear_visibility(
    light: &MapLight,
    surface_point: Vec3,
    surface_normal: Vec3,
    seed: u64,
    full_samples: u32,
) -> f32 {
    let Some(sampler) = area_sampler(light, surface_point, surface_normal) else {
        return 0.0;
    };
    let lit = (0..full_samples).any(|i| {
        sampler
            .sample(area_lattice_point(i, full_samples, seed))
            .weight
            > 0.0
    });
    if lit { 1.0 } else { 0.0 }
}

/// One shadow sample of an area light at a probe point: the unit direction
/// toward the sampled (unlifted) point and whether its segment is clear.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct AreaProbeSample {
    pub(crate) direction: DVec3,
    pub(crate) clear: bool,
}

/// An area light's shadow samples at a probe point, as the probe-point bakes
/// read them.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum AreaProbeVisibility {
    /// Every traced sample is clear: the unshadowed term, exactly.
    Clear,
    /// Every traced sample is blocked: nothing.
    Blocked,
    /// The full lattice, clear and blocked mixed, in lattice order.
    Partial(Vec<AreaProbeSample>),
}

/// The probe-point twin of `area_soft_visibility`: an area light's polygon
/// lattice mapped uniformly in solid angle onto the polygons whose front
/// half-space holds `point`, every sample weighing alike, since a probe has
/// no receiver normal. Each segment leaves `point` lifted along `lift` (the
/// light's probe direction,
/// [`AreaEmitter::probe_direction`](crate::area_light::AreaEmitter::probe_direction)) and ends on a
/// polygon, lifted off it by the tracer tolerance. The probe subset
/// ([`area_probe_indices`]) is traced first and ends the trace where
/// `early_out` says, as for a sphere; otherwise the full set is traced.
/// `None` for a light that is not a resolved area light, or a point no
/// polygon faces.
pub(crate) fn area_probe_visibility(
    point: Vec3,
    lift: Vec3,
    light: &MapLight,
    seed: u64,
    full_samples: u32,
    early_out: ProbeEarlyOut,
    trace: impl Fn(Vec3, Vec3) -> bool,
) -> Option<AreaProbeVisibility> {
    if light.light_type != LightType::Area {
        return None;
    }
    let emitter = light.area.as_ref()?;
    let sampler = AreaSampler::new(emitter, point.as_dvec3(), None)?;
    let origin = point + lift * RAY_EPSILON;
    let SoftProbes {
        full_samples,
        probes,
    } = SoftProbes::new(light, full_samples);
    let trace_sample = |i: u32| {
        let sample = sampler.sample(area_lattice_point(i, full_samples, seed));
        AreaProbeSample {
            direction: sample.direction,
            clear: trace(origin, sample.target.as_vec3()),
        }
    };
    let probe_samples = probes.map(trace_sample);
    let clear = probe_samples.iter().filter(|sample| sample.clear).count() as u32;
    if early_out.ends(clear, SOFT_PROBE_SAMPLES) {
        return Some(if clear == 0 {
            AreaProbeVisibility::Blocked
        } else {
            AreaProbeVisibility::Clear
        });
    }
    let samples: Vec<AreaProbeSample> = (0..full_samples)
        .map(|i| match probes.iter().position(|&probe| probe == i) {
            Some(k) => probe_samples[k],
            None => trace_sample(i),
        })
        .collect();
    Some(if samples.iter().all(|sample| sample.clear) {
        AreaProbeVisibility::Clear
    } else if samples.iter().all(|sample| !sample.clear) {
        AreaProbeVisibility::Blocked
    } else {
        AreaProbeVisibility::Partial(samples)
    })
}

/// The animated bounce's polygon arm (research.md O23): one solid-angle
/// sample at lattice point `u` on the polygons whose front half-space holds
/// the receiver, its visibility w·V·Ω / ∫w dω. w is the sample's cosθ at the
/// receiver, Ω the faced polygons' solid angle and ∫w dω their clipped
/// projected solid angle, the unwindowed irradiance per unit radiance. Given
/// a uniformly random `u`, the sample is uniform in solid angle, so the
/// expectation is Σ w·V / Σ w over the polygons: the ratio of the shadowed
/// to the unshadowed term, 1 when open, whatever the receiver. A sample
/// with no weight traces nothing; a receiver no polygon faces reads 0.
pub(super) fn area_visibility_one_sample(
    surface_point: Vec3,
    surface_normal: Vec3,
    light: &MapLight,
    u: DVec2,
    trace: impl FnOnce(Vec3) -> bool,
) -> f32 {
    let Some(sampler) = area_sampler(light, surface_point, surface_normal) else {
        return 0.0;
    };
    let sample = sampler.sample(u);
    if sample.weight <= 0.0 || !trace(sample.target.as_vec3()) {
        return 0.0;
    }
    let Some(emitter) = light.area.as_ref() else {
        return 0.0;
    };
    let (projected, _) = emitter.irradiance(surface_point.as_dvec3(), surface_normal.as_dvec3());
    one_sample_visibility(sample.weight, true, sampler.total_solid_angle(), projected) as f32
}
