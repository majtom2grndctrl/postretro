// The static embedded-emitter sets the bounce and probe-point bakes read.
// See: context/lib/build_pipeline.md §Compiler pipeline step 12

use crate::bake_control::BakeControl;
use crate::light_namespaces::StaticBakedLights;
use crate::map_data::ShadowType;
use crate::texel_footprint::{EmbeddedEmitters, ProbeEarlyOut, has_emitter_sphere};

use bvh::bvh::Bvh;

use crate::bvh_build::BvhPrimitive;
use crate::geometry::GeometryResult;
#[cfg(test)]
use crate::sh_bake::ShBakeCtx;

/// The bounce family's emitter tests: every static point or spot light with
/// an emitter sphere, `sdf`-shadowed included, keyed by position in
/// `static_lights`, with the penumbra floor on; empty with it off. The
/// surface radiance cache's patch direct reads this set, since every static
/// light bounces whatever direct path it takes; the probe-point set is
/// filtered from it ([`probe_point_emitters`]).
pub(crate) fn bounce_embedded_emitters(
    scene: &EmitterScene<'_>,
    penumbra_floor: bool,
    control: &BakeControl,
) -> EmbeddedEmitters {
    if !penumbra_floor {
        return EmbeddedEmitters::default();
    }
    EmbeddedEmitters::classify_bounce(
        scene
            .static_lights
            .entries()
            .iter()
            .enumerate()
            .map(|(index, entry)| (index, entry.light)),
        scene.bvh,
        scene.primitives,
        scene.geometry,
        control,
    )
}

/// The probe-point bakes' static emitter flags (direct SH, its entity-shadow
/// deltas, billboard scatter), keyed by position in `static_lights`: the
/// bounce family's set ([`bounce_embedded_emitters`]) kept for the lights
/// those bakes test, `StaticLightMap` lights with an emitter sphere. A
/// light's fraction reads only the light and the pre-cut geometry, so the
/// kept flags, fractions and order, and so the
/// [`EmbeddedEmitters::hash_keys`] bytes, are what testing those lights
/// alone gives, and no light is traced twice. Empty when the bounce set is,
/// as with the penumbra floor off, so `--no-penumbra-floor` probes keep
/// their pre-floor bytes; the cached stages fold the flagged keys, so
/// toggling the floor re-keys only when a light is flagged. The lightmap
/// stage tests the same lights on the cut geometry, so the verdicts can
/// differ only where a face cut passes through a light's sphere. This set
/// does not warn: the lightmap stage takes it and warns once for each light
/// either test flags.
pub(crate) fn probe_point_emitters(
    bounce: &EmbeddedEmitters,
    static_lights: &StaticBakedLights<'_>,
) -> EmbeddedEmitters {
    let entries = static_lights.entries();
    bounce.filtered(|key| {
        entries.get(key).is_some_and(|entry| {
            entry.light.shadow_type == ShadowType::StaticLightMap && has_emitter_sphere(entry.light)
        })
    })
}

/// What the static emitter tests read: the static lights and the pre-cut
/// geometry they are tested against. No material or probe input, so the
/// pipeline classifies before the material stage.
pub(crate) struct EmitterScene<'a> {
    pub(crate) static_lights: &'a StaticBakedLights<'a>,
    pub(crate) bvh: &'a Bvh<f32, 3>,
    pub(crate) primitives: &'a [BvhPrimitive],
    pub(crate) geometry: &'a GeometryResult,
}

#[cfg(test)]
impl<'a> EmitterScene<'a> {
    pub(crate) fn of(ctx: &ShBakeCtx<'a>) -> Self {
        Self {
            static_lights: ctx.static_lights,
            bvh: ctx.bvh,
            primitives: ctx.primitives,
            geometry: ctx.geometry,
        }
    }
}

/// Each of the static-direct lights' probe early-outs, from its global
/// index's flag.
pub(crate) fn direct_early_outs(
    embedded_emitters: &EmbeddedEmitters,
    global_indices: &[u64],
) -> Vec<ProbeEarlyOut> {
    global_indices
        .iter()
        .map(|&index| ProbeEarlyOut::for_probe_point(embedded_emitters.is_embedded(index as usize)))
        .collect()
}
