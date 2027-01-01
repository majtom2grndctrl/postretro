//! Lightmap stage orchestration, isolated from the top-level compiler pipeline.
//! See: context/lib/build_pipeline.md §Compiler pipeline.

use std::time::Duration;

use bvh::bvh::Bvh;
use postretro_level_format::entity_shadow_lights::EntityShadowLightsSection;
use postretro_level_format::shadowmask_atlas::ShadowmaskAtlasSection;

use crate::Args;
use crate::bake_control::BakeControl;
use crate::bvh_build::BvhPrimitive;
#[cfg(test)]
use crate::cache::CacheKey;
use crate::cache::StageCache;
use crate::chart_dump::{DumpKind, SharedDumpWriter};
use crate::geometry::GeometryResult;
use crate::light_namespaces::{AlphaLightsNs, StaticBakedLights};
use crate::lightmap_bake::{CutParent, LightmapBakeOutput, LightmapConfig, PreparedAtlas};
use crate::lightmap_layer::SharedAtlas;
#[cfg(test)]
use crate::map_data::ShadowType;
use crate::mover_light_gate::{GateTally, MoverPoses};
use crate::seam_lights::SeamFaceWatch;
use crate::shadowmask_bake;
use crate::texel_footprint::EmbeddedEmitters;
use crate::texel_step_detector::TEXEL_STEP_THRESHOLD;

mod block_memo;
mod cache;
mod close_path;
mod compose;
mod emitter_warnings;
mod inert_verdicts;
mod layer_close;
mod layer_items;
mod layer_memo;
mod light_entries;
mod light_tier;
mod metadata;
mod mover_gate;
mod partition_window;
mod partitions;
mod pass_items;
mod peak;
mod reach;
mod reach_verify;
mod section_memo;
mod shadowmask_pass;
mod shadowmask_plan;
mod texel_steps;
mod window;
mod window_admission;

#[cfg(test)]
use crate::lightmap_bake;
#[cfg(test)]
use crate::lightmap_layer::{self, chart_texel_bounds};
#[cfg(test)]
use crate::texel_step_detector::StepSite;
use crate::texel_step_detector::TexelStepReport;
#[cfg(test)]
pub(crate) use block_memo::BLOCK_MEMO_VERSION;
use emitter_warnings::warn_embedded_emitters;
#[cfg(test)]
pub(crate) use inert_verdicts::INERT_VERDICT_VERSION;
use inert_verdicts::InertVerdicts;
#[cfg(test)]
use layer_items::LayerItems;
#[cfg(test)]
use layer_items::layer_hashes;
#[cfg(test)]
pub(crate) use light_entries::LightLocality;
pub(crate) use light_entries::LightmapLocality;
use light_entries::{LightEntries, stage_keys};
pub(super) use metadata::MetadataCounts;
use mover_gate::MoverGateDetector;
pub(crate) use partition_window::PartitionWindow;
#[cfg(test)]
pub(crate) use partition_window::{CloseOracle, PartitionHooks, RetraceProbe};
use pass_items::PartitionReaders;
pub(super) use peak::log_predicted_peak;
#[cfg(test)]
pub(super) use peak::{predicted_close_peak, predicted_other_terms, predicted_peak};
pub(crate) use reach::ReachInputs;
use reach::StageReach;
#[cfg(test)]
pub(crate) use reach::{LAST_REACH_COUNTS, ReachCounts};
#[cfg(test)]
pub(crate) use reach_verify::with_reach_verify;
use shadowmask_plan::{log_shadowmask_report, plan_shadowmask};
#[cfg(test)]
pub(crate) use window::{WindowEvent, WindowProbe};
#[cfg(test)]
pub(crate) use window_admission::WindowReport;

pub(crate) struct FusedLightingOutput {
    pub lightmap: LightmapBakeOutput,
    pub shadowmask: Option<ShadowmaskAtlasSection>,
    pub shadowmask_elapsed: Duration,
    /// Every stepped (light, face) the texel-step detector found, already
    /// logged; replayed from the `lightmap_section` memo on a hit.
    #[cfg(test)]
    pub texel_steps: TexelStepReport,
    /// Detector time summed over workers; zero on a memo hit. Never keyed.
    pub texel_step_elapsed: Duration,
    /// The atlas's cut faces, for the weight-map bake's texel-step detector.
    pub cut_parents: Vec<CutParent>,
    /// The mover light gate's static rows, gated this build or served by its
    /// memo; `None` when no mover is analysed or the stage bakes no texel.
    pub mover_light: Option<GateTally>,
    /// Per light, the partitions served, copied and re-traced and the
    /// texels re-traced: what the warm diff left fresh.
    pub locality: LightmapLocality,
    /// What the working-set gate predicted and reported.
    #[cfg(test)]
    pub working_set: WindowReport,
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn bake_fused_prepared(
    args: &Args,
    stage_cache: Option<&StageCache>,
    lightmap_control: &BakeControl,
    shadowmask_control: &BakeControl,
    geometry: &GeometryResult,
    static_lights: &StaticBakedLights<'_>,
    alpha_lights: &AlphaLightsNs<'_>,
    shadow_selection: Option<&EntityShadowLightsSection>,
    light_source_labels: &[String],
    probe_embedded_emitters: &EmbeddedEmitters,
    bvh: &Bvh<f32, 3>,
    primitives: &[BvhPrimitive],
    config: &LightmapConfig,
    prepared: PreparedAtlas,
    reach: Option<ReachInputs<'_>>,
    mover_poses: Option<&MoverPoses>,
    seam_faces: Option<&SeamFaceWatch>,
) -> anyhow::Result<FusedLightingOutput> {
    bake_fused_with_movers(
        args,
        stage_cache,
        lightmap_control,
        shadowmask_control,
        geometry,
        static_lights,
        alpha_lights,
        shadow_selection,
        light_source_labels,
        probe_embedded_emitters,
        bvh,
        primitives,
        config,
        prepared,
        reach,
        mover_poses,
        seam_faces,
        &PartitionWindow::default(),
    )
}

/// The fused bake under `window`, without the mover light gate or a seam.
#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub(crate) fn bake_fused_windowed(
    args: &Args,
    stage_cache: Option<&StageCache>,
    lightmap_control: &BakeControl,
    shadowmask_control: &BakeControl,
    geometry: &GeometryResult,
    static_lights: &StaticBakedLights<'_>,
    alpha_lights: &AlphaLightsNs<'_>,
    shadow_selection: Option<&EntityShadowLightsSection>,
    light_source_labels: &[String],
    probe_embedded_emitters: &EmbeddedEmitters,
    bvh: &Bvh<f32, 3>,
    primitives: &[BvhPrimitive],
    config: &LightmapConfig,
    prepared: PreparedAtlas,
    reach: Option<ReachInputs<'_>>,
    window: &PartitionWindow,
) -> anyhow::Result<FusedLightingOutput> {
    bake_fused_with_movers(
        args,
        stage_cache,
        lightmap_control,
        shadowmask_control,
        geometry,
        static_lights,
        alpha_lights,
        shadow_selection,
        light_source_labels,
        probe_embedded_emitters,
        bvh,
        primitives,
        config,
        prepared,
        reach,
        None,
        None,
        window,
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn bake_fused_with_movers(
    args: &Args,
    stage_cache: Option<&StageCache>,
    lightmap_control: &BakeControl,
    shadowmask_control: &BakeControl,
    geometry: &GeometryResult,
    static_lights: &StaticBakedLights<'_>,
    alpha_lights: &AlphaLightsNs<'_>,
    shadow_selection: Option<&EntityShadowLightsSection>,
    light_source_labels: &[String],
    probe_embedded_emitters: &EmbeddedEmitters,
    bvh: &Bvh<f32, 3>,
    primitives: &[BvhPrimitive],
    config: &LightmapConfig,
    prepared: PreparedAtlas,
    reach: Option<ReachInputs<'_>>,
    mover_poses: Option<&MoverPoses>,
    seam_faces: Option<&SeamFaceWatch>,
    window: &PartitionWindow,
) -> anyhow::Result<FusedLightingOutput> {
    let layer_lights = peak::layer_lights(static_lights);
    let label = |source: usize| {
        light_source_labels
            .get(source)
            .cloned()
            .unwrap_or_else(|| format!("static light {source}"))
    };
    // Reports a predicted overrun by name and never refuses: the window
    // admits by bytes within the share the stage's other terms leave.
    let admission = peak::gate_working_set(
        &prepared,
        MetadataCounts::new(static_lights, alpha_lights, primitives.len())
            .with_movers(mover_poses.map_or(0, |poses| poses.analysed.len())),
        config.uncompressed_irradiance,
        &layer_lights,
        label,
        args.working_set_max_bytes,
    );
    #[cfg(test)]
    let working_set = admission.report;
    // An owner index past u16 fails before any lightmap work. The pipeline
    // checks first, before any bake stage; this guards direct callers.
    let static_spec_light_count = shadowmask_bake::static_spec_light_count(alpha_lights);
    shadowmask_bake::check_owner_index_capacity(static_spec_light_count)?;
    // No consumer can use these charts, so zero admission also means no
    // layer/owner/key metadata allocation, even with many authored lights.
    if static_lights.is_empty() || prepared.placements.is_empty() {
        // No texel to bake, so only the probe-point bakes' flags warn.
        warn_embedded_emitters(
            &EmbeddedEmitters::default(),
            probe_embedded_emitters,
            static_lights,
            light_source_labels,
        );
        return Ok(FusedLightingOutput {
            lightmap: LightmapBakeOutput {
                section: postretro_level_format::lightmap::LightmapSection::empty(
                    prepared.layout.direction_texel_scale,
                ),
                charts: prepared.charts,
                placements: prepared.placements,
                atlas_width: prepared.atlas_width,
                atlas_height: prepared.atlas_height,
                layer_count: prepared.layer_count,
                layout: prepared.layout,
            },
            shadowmask: None,
            shadowmask_elapsed: Duration::ZERO,
            #[cfg(test)]
            texel_steps: TexelStepReport::default(),
            texel_step_elapsed: Duration::ZERO,
            cut_parents: prepared.cut_parents,
            mover_light: None,
            locality: LightmapLocality::default(),
            #[cfg(test)]
            working_set,
        });
    }
    let density = config.lightmap_density;
    let shared = SharedAtlas {
        charts: &prepared.charts,
        placements: &prepared.placements,
        atlas_width: prepared.atlas_width,
        atlas_height: prepared.atlas_height,
        layout: &prepared.layout,
    };
    // Lights whose emitter sphere reaches into geometry skip the all-clear
    // probe early-out. Tested once per light, warm or cold, on the cut
    // geometry this stage bakes: the test reads only the light and geometry
    // inside its layer key's bound (`lightmap_layer::layer_influence_aabb`),
    // so a cached partition was baked under the same verdict, and the
    // warning never rides a memo.
    let embedded_emitters = if config.penumbra_floor && window.tests_embedded_emitters() {
        EmbeddedEmitters::classify(
            layer_lights
                .iter()
                .map(|entry| (entry.source_index, entry.light)),
            bvh,
            primitives,
            geometry,
            lightmap_control,
        )
    } else {
        EmbeddedEmitters::default()
    };
    warn_embedded_emitters(
        &embedded_emitters,
        probe_embedded_emitters,
        static_lights,
        light_source_labels,
    );
    let mut stage_reach =
        reach.map(|inputs| StageReach::new(inputs, &layer_lights, &embedded_emitters));
    // Reach verify mode re-walks every culled pair, warm or cold, so it reads
    // neither the section memo nor a layer; writes stay.
    let bypass_reads = stage_reach.as_ref().is_some_and(|reach| reach.verify);
    // A chart dump reads the encoders' input, so a cached build with one
    // composes the lightmap and shadow-mask sections from their per-light
    // layers, served warm, instead of replaying the section memos: the warm
    // path's pre-encode charts. Writes stay; the bytes are the memos' own.
    let bypass_section_memos = args.chart_dump.is_some();
    // The per-layer memos stand in for the same encoder input, so the same
    // bypasses skip their reads; their writes stay too.
    let read_layer_memos = !bypass_reads && !bypass_section_memos && window.reads_layer_memos();
    // Partition keys feed only the cache, so an uncached bake hashes nothing.
    let keys = (stage_cache.is_some() && !prepared.placements.is_empty()).then(|| {
        stage_keys(
            &layer_lights,
            &shared,
            primitives,
            geometry,
            density,
            args.soft_shadow_samples,
            config.penumbra_floor,
            &embedded_emitters,
            lightmap_control,
        )
    });
    let layer_prefixes: &[blake3::Hasher] = keys.as_ref().map_or(&[], |keys| &keys.prefixes);
    let entries = LightEntries::new(layer_lights.len());
    // Every partition's inert verdict, read before any layer key: the
    // lightmap and shadowmask layer keys fold only live lights.
    let verdicts = stage_cache.zip(keys.as_ref()).map(|(cache, keys)| {
        let verdicts = InertVerdicts::probe(cache, keys, &layer_lights, prepared.layer_count);
        #[cfg(test)]
        let verdicts = verdicts.with_write_hook(window.hooks.after_verdict_write.clone());
        verdicts
    });
    // Whether an owner-eligible light, by source index, is live on a layer
    // under the verdicts read or settled so far.
    let owner_live = |source: usize, layer: u32| {
        let light = layer_lights.binary_search_by_key(&source, |entry| entry.source_index);
        match (&verdicts, light) {
            (Some(verdicts), Ok(light)) => verdicts.is_live(light, layer),
            _ => true,
        }
    };
    let (mut shadowmask, label_source) = plan_shadowmask(
        args,
        stage_cache,
        shadowmask_control,
        geometry,
        static_lights,
        alpha_lights,
        shadow_selection,
        bvh,
        primitives,
        config,
        &prepared,
        &shared,
        &layer_lights,
        keys.as_ref(),
        &owner_live,
        layer_prefixes,
        static_spec_light_count,
        &embedded_emitters,
        bypass_section_memos,
        read_layer_memos,
    )?;
    #[cfg(test)]
    shadowmask.set_raw_fill_probe(window.raw_fill_probe.clone());
    #[cfg(test)]
    shadowmask.set_consume_probe(window.consume_probe.clone());
    // `--dump-chart-texels`: one writer per record kind, fed at the encode
    // points and finished once both bakes have closed their last layer.
    let chart_dump = args
        .chart_dump
        .as_ref()
        .map(|config| -> anyhow::Result<_> {
            Ok((
                SharedDumpWriter::create(config, DumpKind::Lightmap)?,
                SharedDumpWriter::create(config, DumpKind::Mask)?,
            ))
        })
        .transpose()?;
    if let Some((_, mask)) = &chart_dump {
        shadowmask.attach_chart_dump(mask.clone());
    }

    let layer_tiles = pass_items::publish_progress(&prepared, layer_lights.len(), lightmap_control);

    #[cfg(not(test))]
    let step_threshold = TEXEL_STEP_THRESHOLD;
    #[cfg(test)]
    let step_threshold = window.step_threshold.unwrap_or(TEXEL_STEP_THRESHOLD);
    let section_memo::SectionMemo {
        key: section_key,
        cached: cached_section,
    } = section_memo::resolve_section_memo(
        stage_cache,
        layer_prefixes,
        &prepared,
        &shared,
        config,
        step_threshold,
        layer_lights.len(),
        bypass_reads,
        bypass_section_memos,
    );
    let compose_lightmap = cached_section.is_none();

    // Per-layer encode memos, keyed with a cache and a layer light. A
    // section hit stands in for every one of them; a miss probes each.
    let layer_memo = keys
        .as_ref()
        .zip(verdicts.as_ref())
        .filter(|_| stage_cache.is_some() && !layer_lights.is_empty())
        .map(|(keys, verdicts)| {
            layer_memo::layer_encode_keys(
                keys,
                &shared,
                &prepared.cut_parents,
                &layer_lights,
                config,
                step_threshold,
                prepared.layer_count,
                verdicts,
            )
        });

    // The gate's memo resolves before either pass, so a pass walks only the
    // partitions of lights it did not serve.
    let mut gate = MoverGateDetector::new(mover_poses, &shared, &layer_lights);
    if let (Some(gate), Some(cache)) = (gate.as_mut(), stage_cache) {
        gate.consult_memo(cache, !bypass_reads, layer_prefixes, prepared.layer_count);
    }

    let readers = PartitionReaders {
        gate: gate.as_ref(),
        seam_faces,
    };

    let mut texel_step_elapsed = Duration::ZERO;
    let mut block_inputs = Vec::new();
    let (section, texel_steps) = if let Some(cached) = cached_section {
        if let (Some(cache), Some(memo)) = (stage_cache, &layer_memo) {
            memo.mark_used(cache);
        }
        if let Some(cache) = stage_cache {
            block_memo::mark_listed(cache, &cached.block_inputs);
        }
        (cached.section, cached.report)
    } else {
        let composed = compose::compose_section(
            args,
            stage_cache,
            lightmap_control,
            geometry,
            bvh,
            primitives,
            config,
            &prepared,
            &shared,
            &layer_lights,
            keys.as_ref(),
            &entries,
            verdicts.as_ref(),
            &embedded_emitters,
            window,
            &admission,
            step_threshold,
            chart_dump.as_ref().map(|(lightmap, _)| lightmap),
            layer_memo.as_ref(),
            read_layer_memos,
            readers,
            &mut stage_reach,
            &mut shadowmask,
            &layer_tiles,
        )?;
        texel_step_elapsed = composed.texel_step_elapsed;
        block_inputs = composed.block_inputs;
        (composed.section, composed.texel_steps)
    };
    // Cold, warm or replayed, the same report logs once, here, on the
    // caller's thread.
    texel_steps.log("static", |light| {
        let entry = layer_lights.get(light as usize)?;
        light_source_labels
            .get(entry.source_index)
            .map(String::as_str)
    });

    // After a lightmap memo hit, the shadowmask and the gate still read the
    // partitions their memos did not serve.
    if !compose_lightmap {
        shadowmask_pass::feed_after_lightmap_hit(
            args,
            stage_cache,
            lightmap_control,
            geometry,
            bvh,
            primitives,
            config,
            &prepared,
            &shared,
            &layer_lights,
            keys.as_ref(),
            &entries,
            verdicts.as_ref(),
            &embedded_emitters,
            window,
            &admission,
            readers,
            &mut stage_reach,
            &mut shadowmask,
            &layer_tiles,
        );
    }

    // The stage line, then a verify mismatch fails the bake before the
    // section and gate memos are written.
    if let Some(reach) = &stage_reach {
        reach.finish(light_source_labels, !compose_lightmap)?;
    }
    // Every partition is written: each light's directory files now, its
    // entries stay this build's, and each diffed light reports its re-trace.
    let locality = match (stage_cache, keys.as_ref()) {
        (Some(cache), Some(keys)) => entries.settle(
            cache,
            keys,
            &layer_lights,
            primitives,
            geometry,
            lightmap_control,
            label,
        ),
        _ => entries.report(&layer_lights),
    };
    let mover_light = gate.map(|gate| {
        let (tally, elapsed) = gate.finish(stage_cache, prepared.layer_count);
        log::debug!(
            "[Compiler] mover light gate: static tier {:.1} ms summed over workers",
            elapsed.as_secs_f64() * 1000.0
        );
        tally
    });
    if compose_lightmap && let (Some(cache), Some(key)) = (stage_cache, section_key.as_ref()) {
        #[cfg(test)]
        RAW_FILL_AT_LIGHTMAP_CACHE_WRITE
            .with(|sample| sample.set(Some(shadowmask.raw_fill_live_bytes())));
        cache::cache_lightmap_section(cache, key, &section, &texel_steps, &block_inputs);
    }
    // A shadowmask layer files under the verdicts this build settled.
    let shadowmask_bake::FusedShadowmaskOutput {
        section: shadowmask,
        report: shadowmask_report,
        estimate: shadowmask_estimate,
        elapsed: shadowmask_elapsed,
    } = shadowmask.finish(&shared, &owner_live);
    if let Some(verdicts) = &verdicts {
        log::debug!("[cache] lightmap inert verdict: {} filed", verdicts.filed());
    }
    log_shadowmask_report(
        args,
        &label_source,
        light_source_labels,
        &shadowmask_report,
        &shadowmask_estimate,
    );
    if let Some((lightmap, mask)) = &chart_dump {
        lightmap.finish()?;
        mask.finish()?;
    }
    Ok(FusedLightingOutput {
        lightmap: LightmapBakeOutput {
            section,
            charts: prepared.charts,
            placements: prepared.placements,
            atlas_width: prepared.atlas_width,
            atlas_height: prepared.atlas_height,
            layer_count: prepared.layer_count,
            layout: prepared.layout,
        },
        shadowmask,
        shadowmask_elapsed,
        #[cfg(test)]
        texel_steps,
        texel_step_elapsed,
        cut_parents: prepared.cut_parents,
        mover_light,
        locality,
        #[cfg(test)]
        working_set,
    })
}

#[cfg(test)]
mod tests;

#[cfg(test)]
thread_local! {
    pub(crate) static RAW_FILL_AT_LIGHTMAP_CACHE_WRITE: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
}
