// Fluid reflection live lighting: the CPU reference for the probe term's live-lighting ratio and the sums pass that replaces it per fragment.
// See: context/lib/rendering_pipeline.md §7.3a · context/lib/resource_management.md §5

use glam::Vec3;
use postretro_level_format::reflection_probes::{
    REFLECTION_PROBE_LIGHTS_PER_PROBE, REFLECTION_PROBE_LOBE_COUNT, REFLECTION_PROBE_NO_LIGHT,
    WATER_PROBE_CEILING, reflection_probe_lobe_weights,
};

use super::reflection::{FLUID_REFLECTION_REFERENCE_FLOOR, FLUID_REFLECTION_UNORM10_MAX};
use super::reflection_probe_table::{FLUID_PROBE_SHARE_WORDS, FluidProbeLightGpu};
use crate::sh_compose::{AnimatedLightScaleDescriptor, animated_light_scale};

// The fluid and sums shaders mirror each reference function below;
// `render/fluid_surface_tests.rs` pins them.

/// The animated lights' compose descriptors as the fluid pass binds them
/// (group 3 binding 11, `anim_descriptors`), roster-indexed, and the frame's
/// animation clock (`uniforms.time`).
#[derive(Debug, Clone, Copy)]
pub struct FluidReflectionLights<'a> {
    pub descriptors: &'a [AnimatedLightScaleDescriptor<'a>],
    pub time: f32,
}

impl FluidReflectionLights<'_> {
    /// No animated lights: every share entry indexes nothing.
    pub const NONE: FluidReflectionLights<'static> = FluidReflectionLights {
        descriptors: &[],
        time: 0.0,
    };
}

/// Whether a share entry's roster index names a descriptor: the reserved
/// value, and any index past the bound descriptors, indexes nothing, so the
/// entry adds no term.
pub fn reflection_light_present(lights: &FluidReflectionLights<'_>, roster_index: u32) -> bool {
    roster_index != REFLECTION_PROBE_NO_LIGHT && (roster_index as usize) < lights.descriptors.len()
}

/// A present light's live RGB value, as SH compose evaluates it:
/// `sh_compose.wgsl`'s `animated_light_scale` read straight from descriptor
/// `roster_index`, the roster→descriptor table being identity whenever
/// section 54 loads. Clamped colour × clamped brightness, 0 while
/// inactive; no promotion weight, lighting mask or debug override.
pub fn reflection_light_value(lights: &FluidReflectionLights<'_>, roster_index: u32) -> Vec3 {
    Vec3::from(animated_light_scale(
        Some(lights.descriptors[roster_index as usize]),
        lights.time,
    ))
}

/// One lobe word's RGB share: three 10-bit unorm fields, red lowest.
pub fn reflection_unpack_unorm10x3(word: u32) -> Vec3 {
    let field = FLUID_REFLECTION_UNORM10_MAX;
    Vec3::new(
        (word & field) as f32,
        ((word >> 10) & field) as f32,
        ((word >> 20) & field) as f32,
    ) / field as f32
}

/// A stored light's RGB share toward a lookup direction: its lobe shares
/// blended by that direction's lobe weights (`reflection_probe_lobe_weights`,
/// the function the compiler split the capture's light by).
pub fn reflection_light_share(
    shares: &[u32; FLUID_PROBE_SHARE_WORDS],
    lobes: &[f32; REFLECTION_PROBE_LOBE_COUNT],
) -> Vec3 {
    let mut share = Vec3::ZERO;
    for (word, weight) in shares.iter().zip(lobes) {
        share += reflection_unpack_unorm10x3(*word) * *weight;
    }
    share
}

/// A light's live change against the reference its share entry stores, per
/// channel: `current / reference − 1`. A channel the reference holds no
/// light in adds no term, so a pure-red light's green never divides by zero.
pub fn reflection_light_change(current: Vec3, reference: Vec3) -> Vec3 {
    Vec3::select(
        reference.cmpgt(Vec3::ZERO),
        current / reference.max(Vec3::splat(FLUID_REFLECTION_REFERENCE_FLOOR)) - Vec3::ONE,
        Vec3::ZERO,
    )
}

/// The capture's live-lighting scale toward `direction`, the tile lookup
/// direction, per RGB channel: `1 + Σ share(direction) × change`, clamped at
/// 0, over the probe's stored lights. A light past the stored K has no entry,
/// so it holds its reference. Reads no SH and no promotion weight: a function
/// of the probe, the direction and the live descriptors alone. The
/// per-fragment form the sums replace ([`reflection_probe_sums`],
/// [`reflection_ratio_from_sums`]), kept as the sums' parity oracle and as
/// the fallback for a reflector the IP rules return to per-fragment.
pub fn reflection_ratio(
    probe_lights: &[FluidProbeLightGpu; REFLECTION_PROBE_LIGHTS_PER_PROBE],
    direction: Vec3,
    lights: &FluidReflectionLights<'_>,
) -> Vec3 {
    let lobes = reflection_probe_lobe_weights(direction.to_array());
    let mut ratio = Vec3::ONE;
    for light in probe_lights {
        if !reflection_light_present(lights, light.roster_index) {
            continue;
        }
        let current = reflection_light_value(lights, light.roster_index);
        ratio += reflection_light_share(&light.shares, &lobes)
            * reflection_light_change(current, Vec3::from(light.reference));
    }
    ratio.max(Vec3::ZERO)
}

/// Bytes of one per-probe, per-lobe live-lighting sum: RGB in a `vec4`.
pub const FLUID_PROBE_SUM_STRIDE: usize = 16;
/// The water pool's live-lighting sums at the water ceiling: one RGB sum per
/// lobe per slot, slot-major, in one uniform binding fluid fragments read.
pub const FLUID_PROBE_SUMS_BYTES: usize =
    WATER_PROBE_CEILING * REFLECTION_PROBE_LOBE_COUNT * FLUID_PROBE_SUM_STRIDE;
/// Probes one workgroup of the sums pass evaluates, one per invocation.
pub const FLUID_PROBE_SUMS_WORKGROUP_WIDTH: u32 = 64;
/// The largest change one light adds to the sums ([`reflection_probe_sums`]):
/// f16's largest finite value, the capture's and the target's format.
pub const FLUID_REFLECTION_CHANGE_CEILING: f32 = 65504.0;

const _: () = assert!(FLUID_PROBE_SUMS_BYTES <= 64 * 1024);
// D3D binds a uniform as a constant buffer in whole 256-byte rows.
const _: () = assert!(FLUID_PROBE_SUMS_BYTES.is_multiple_of(256));

/// The world pool's live-lighting sums over `slots` slots, slot-major, in
/// one storage binding the glossy overlay reads; one slot at least, so a
/// pool of none still binds.
pub fn world_probe_sums_bytes(slots: usize) -> usize {
    slots.max(1) * REFLECTION_PROBE_LOBE_COUNT * FLUID_PROBE_SUM_STRIDE
}

/// Workgroups the sums pass dispatches over a pool of `slot_count` slots:
/// its work follows the pool, never the level's probe count.
pub fn reflection_probe_sums_workgroups(slot_count: u32) -> u32 {
    slot_count.div_ceil(FLUID_PROBE_SUMS_WORKGROUP_WIDTH)
}

/// A probe's live-lighting sums: per lobe k, `Σ share_k × change` over its
/// stored lights, the part of [`reflection_ratio`] that does not depend on
/// the lookup direction. The sums pass writes these for every resident slot
/// of both pools once per dispatching frame. Each change is capped at
/// [`FLUID_REFLECTION_CHANGE_CEILING`]: a live value overflowing its
/// reference to +Inf would turn a zero share, and then a zero lobe weight,
/// into NaN and blank the whole probe, where the per-fragment ratio blows
/// out only the directions the light reaches. IP rule (owner review to
/// change, rendering_pipeline.md §7.3a): the coefficient stays
/// `current / ref − 1` per light, with no SH basis, transform or
/// virtual-light projection.
pub fn reflection_probe_sums(
    probe_lights: &[FluidProbeLightGpu; REFLECTION_PROBE_LIGHTS_PER_PROBE],
    lights: &FluidReflectionLights<'_>,
) -> [Vec3; REFLECTION_PROBE_LOBE_COUNT] {
    let mut sums = [Vec3::ZERO; REFLECTION_PROBE_LOBE_COUNT];
    for light in probe_lights {
        if !reflection_light_present(lights, light.roster_index) {
            continue;
        }
        let change = reflection_light_change(
            reflection_light_value(lights, light.roster_index),
            Vec3::from(light.reference),
        )
        .min(Vec3::splat(FLUID_REFLECTION_CHANGE_CEILING));
        for (sum, word) in sums.iter_mut().zip(&light.shares) {
            *sum += reflection_unpack_unorm10x3(*word) * change;
        }
    }
    sums
}

/// The capture's live-lighting scale toward `direction` from its probe's
/// sums: `1 + Σ weight_k × S_k`, clamped at 0. Equal to [`reflection_ratio`]
/// over the same lights up to float reassociation.
pub fn reflection_ratio_from_sums(
    sums: &[Vec3; REFLECTION_PROBE_LOBE_COUNT],
    direction: Vec3,
) -> Vec3 {
    let lobes = reflection_probe_lobe_weights(direction.to_array());
    let mut ratio = Vec3::ONE;
    for (sum, weight) in sums.iter().zip(lobes) {
        ratio += *sum * weight;
    }
    ratio.max(Vec3::ZERO)
}

/// Water's live-lighting scale: [`reflection_ratio_from_sums`] over the first
/// five lobes, at the six-lobe stride. Water binds only up-facing probes,
/// whose −Y share the compiler leaves 0, so the −Y sum is exactly 0 and its
/// term adds exactly 0: the two return the same bits whenever `sums`' last
/// lobe is 0.
pub fn reflection_ratio_from_up_sums(
    sums: &[Vec3; REFLECTION_PROBE_LOBE_COUNT],
    direction: Vec3,
) -> Vec3 {
    let lobes = reflection_probe_lobe_weights(direction.to_array());
    let mut ratio = Vec3::ONE;
    for (sum, weight) in sums.iter().zip(lobes).take(REFLECTION_PROBE_LOBE_COUNT - 1) {
        ratio += *sum * weight;
    }
    ratio.max(Vec3::ZERO)
}

/// One probe's sums as the sums buffer stores them: each lobe's RGB in a
/// `vec4`, the fourth lane 0.
pub fn pack_probe_sums(
    sums: &[Vec3; REFLECTION_PROBE_LOBE_COUNT],
) -> [[f32; 4]; REFLECTION_PROBE_LOBE_COUNT] {
    sums.map(|sum| sum.extend(0.0).to_array())
}
