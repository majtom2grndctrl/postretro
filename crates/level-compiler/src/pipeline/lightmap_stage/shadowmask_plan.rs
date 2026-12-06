// The lightmap stage's side of the shadowmask plan: eligible lights keyed from the stage's partition keys, owner labels.
// See: context/lib/build_pipeline.md §Build Cache (ShadowmaskAtlas — per-layer output)

use std::collections::HashMap;

use bvh::bvh::Bvh;
use postretro_level_format::entity_shadow_lights::EntityShadowLightsSection;

use super::light_entries::StageKeys;
use super::light_tier::LayerLight;
use crate::Args;
use crate::bake_control::BakeControl;
use crate::bvh_build::BvhPrimitive;
use crate::cache::StageCache;
use crate::geometry::GeometryResult;
use crate::light_namespaces::{AlphaLightsNs, StaticBakedLights};
use crate::lightmap_bake::{LightmapConfig, PreparedAtlas};
use crate::lightmap_layer::{self, SharedAtlas};
use crate::shadowmask_bake;
use crate::texel_footprint::EmbeddedEmitters;

/// Resolve the shadowmask memo and plan the fill the fused walk feeds.
/// Returns the plan and each owner-eligible light's source index by spec
/// index, which names owners in its report.
#[allow(clippy::too_many_arguments)]
pub(super) fn plan_shadowmask<'a>(
    args: &Args,
    stage_cache: Option<&'a StageCache>,
    shadowmask_control: &'a BakeControl,
    geometry: &GeometryResult,
    static_lights: &StaticBakedLights<'a>,
    alpha_lights: &AlphaLightsNs<'a>,
    shadow_selection: Option<&EntityShadowLightsSection>,
    bvh: &Bvh<f32, 3>,
    primitives: &[BvhPrimitive],
    config: &LightmapConfig,
    prepared: &PreparedAtlas,
    shared: &SharedAtlas<'_>,
    layer_lights: &[LayerLight<'_>],
    keys: Option<&StageKeys>,
    live: &dyn Fn(usize, u32) -> bool,
    layer_prefixes: &[blake3::Hasher],
    static_spec_light_count: usize,
    embedded_emitters: &EmbeddedEmitters,
    bypass_section_memos: bool,
    read_layer_memos: bool,
) -> anyhow::Result<(
    shadowmask_bake::FusedShadowmaskPlan<'a>,
    HashMap<u16, usize>,
)> {
    let eligible =
        shadowmask_bake::owner_eligible_lights(static_lights, alpha_lights, shadow_selection);
    let label_source: HashMap<u16, usize> = eligible
        .iter()
        .map(|light| (light.spec_index, light.source_index))
        .collect();
    // Source indices are ascending in the static namespace. Derive eligible
    // hashes from the same prefixes without copying or reordering a matrix.
    let eligible_layer_hash = |source, layer| {
        let position = layer_lights
            .binary_search_by_key(&source, |entry| entry.source_index)
            .expect("an owner-eligible light is a layer light");
        lightmap_layer::LayerKeyContext::layer_hash(&layer_prefixes[position], layer)
    };
    // An owner-eligible light's partition key input on a layer, for the
    // per-layer and cut-face estimate memos.
    let eligible_partition = |source, layer: u32| {
        let keys = keys?;
        let position = layer_lights
            .binary_search_by_key(&source, |entry| entry.source_index)
            .ok()?;
        keys.lights[position].partitions[layer as usize]
            .as_ref()
            .map(|partition| partition.input)
    };
    let layer_inputs = keys.map(|keys| shadowmask_bake::LayerKeyInputs {
        context: &keys.context,
        partition: &eligible_partition,
        live,
    });
    // The shadowmask memo resolves before the lightmap memo can choose to skip
    // the walk; on a miss, ownership is decided inside the walk.
    let shadowmask = shadowmask_bake::prepare_fused_shadowmask(
        eligible,
        &eligible_layer_hash,
        layer_inputs.as_ref(),
        static_spec_light_count,
        prepared.layer_count,
        shared,
        &shadowmask_bake::EstimateScene {
            cut_parents: &prepared.cut_parents,
            bvh,
            primitives,
            geometry,
            area_sample_count: args.soft_shadow_samples,
            penumbra_floor: config.penumbra_floor,
            embedded_emitters,
        },
        config.section_codec,
        stage_cache,
        !bypass_section_memos,
        read_layer_memos,
        shadowmask_control,
    )?;
    Ok((shadowmask, label_source))
}

/// Log the cut-face estimate (verbose only) and the owner report, each
/// owner named by its light's source label.
pub(super) fn log_shadowmask_report(
    args: &Args,
    label_source: &HashMap<u16, usize>,
    light_source_labels: &[String],
    report: &shadowmask_bake::OwnerReport,
    estimate: &shadowmask_bake::EstimateStats,
) {
    if args.verbose && estimate.cut_faces > 0 {
        log::info!(
            "[ShadowmaskAtlas] cut-face estimate: {} cut face(s), {} sample(s), {} light \
             trace(s) in {:.1} ms",
            estimate.cut_faces,
            estimate.samples,
            estimate.traces,
            estimate.elapsed.as_secs_f64() * 1000.0,
        );
    }
    shadowmask_bake::log_owner_report(
        report,
        |spec_index| {
            label_source
                .get(&spec_index)
                .and_then(|&source| light_source_labels.get(source))
                .cloned()
                .unwrap_or_else(|| format!("static light {spec_index}"))
        },
        args.verbose,
    )
}
