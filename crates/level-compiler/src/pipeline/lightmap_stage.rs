//! Lightmap stage orchestration, isolated from the top-level compiler pipeline.
//! See: context/lib/build_pipeline.md §Compiler pipeline.

use std::time::Duration;

use bvh::bvh::Bvh;
use postretro_level_format::coded_plane::CodecIdentity;
use postretro_level_format::entity_shadow_lights::EntityShadowLightsSection;
use postretro_level_format::shadowmask_atlas::ShadowmaskAtlasSection;

use crate::Args;
use crate::bake_control::BakeControl;
use crate::bvh_build::BvhPrimitive;
use crate::cache::{CacheKey, StageCache};
use crate::chart_dump::capture::LightmapCapture;
use crate::chart_dump::{DumpKind, SharedDumpWriter};
use crate::geometry::GeometryResult;
use crate::light_namespaces::{AlphaLightsNs, StaticBakedLights};
use crate::lightmap_bake::{self, CutParent, LightmapBakeOutput, LightmapConfig, PreparedAtlas};
use crate::lightmap_layer::{self, SharedAtlas};
use crate::map_data::ShadowType;
use crate::mover_light_gate::{GateTally, MoverPoses};
use crate::shadowmask_bake;
use crate::texel_footprint::EmbeddedEmitters;
use crate::texel_step_detector::TEXEL_STEP_THRESHOLD;

mod cache;
mod metadata;
mod mover_gate;
mod partitions;
mod peak;
mod reach;
mod reach_verify;
mod texel_steps;
mod window;

#[cfg(test)]
use crate::lightmap_layer::chart_texel_bounds;
#[cfg(test)]
use crate::texel_step_detector::StepSite;
use crate::texel_step_detector::{CutSites, TexelStepReport};
pub(super) use metadata::MetadataCounts;
use mover_gate::MoverGateDetector;
use partitions::{LayerItems, LayerPartitions, layer_hashes, layer_key_prefixes};
pub(super) use peak::log_predicted_peak;
#[cfg(test)]
pub(super) use peak::predicted_peak;
pub(crate) use reach::ReachInputs;
use reach::StageReach;
#[cfg(test)]
pub(crate) use reach::{LAST_REACH_COUNTS, ReachCounts};
#[cfg(test)]
pub(crate) use reach_verify::with_reach_verify;
use texel_steps::StepDetector;
use window::LIGHTMAP_PARTITION_WINDOW;
#[cfg(test)]
pub(crate) use window::WindowProbe;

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
}

/// How the fused walk windows its (layer, light) partitions. Production uses
/// [`LIGHTMAP_PARTITION_WINDOW`]; tests pick a size and attach probes.
#[derive(Clone)]
pub(crate) struct PartitionWindow {
    pub(crate) size: usize,
    #[cfg(test)]
    pub(crate) probe: Option<WindowProbe>,
    #[cfg(test)]
    pub(crate) hooks: PartitionHooks,
    #[cfg(test)]
    pub(crate) raw_fill_probe: Option<shadowmask_bake::RawFillProbe>,
    /// Replaces [`TEXEL_STEP_THRESHOLD`] in the detector and the section key.
    #[cfg(test)]
    pub(crate) step_threshold: Option<f32>,
    /// Skips the embedded-emitter test, so every light keeps the probe
    /// early-out, to show a fixture's bytes depend on the flags. No key
    /// holds this; run it without a cache.
    #[cfg(test)]
    pub(crate) ignore_embedded_emitters: bool,
    /// The exact skips the stage takes, [`lightmap_layer::ExactSkips::ON`]
    /// outside tests. Skips leave bytes unchanged, so no key holds this.
    #[cfg(test)]
    pub(crate) exact_skips: lightmap_layer::ExactSkips,
}

impl Default for PartitionWindow {
    fn default() -> Self {
        Self {
            size: LIGHTMAP_PARTITION_WINDOW,
            #[cfg(test)]
            probe: None,
            #[cfg(test)]
            hooks: PartitionHooks::default(),
            #[cfg(test)]
            raw_fill_probe: None,
            #[cfg(test)]
            step_threshold: None,
            #[cfg(test)]
            ignore_embedded_emitters: false,
            #[cfg(test)]
            exact_skips: lightmap_layer::ExactSkips::ON,
        }
    }
}

impl PartitionWindow {
    /// Whether the stage tests its lights' emitters: always, outside tests.
    #[cfg(not(test))]
    fn tests_embedded_emitters(&self) -> bool {
        true
    }

    #[cfg(test)]
    fn tests_embedded_emitters(&self) -> bool {
        !self.ignore_embedded_emitters
    }
}

/// A test hold at one chart bake: (light position, layer, chart index).
#[cfg(test)]
pub(crate) type ChartHook = std::sync::Arc<dyn Fn(usize, u32, usize) + Send + Sync>;

/// A test hold at one partition cache get or put: (light position, layer).
#[cfg(test)]
pub(crate) type PartitionIoHook = std::sync::Arc<dyn Fn(usize, u32) + Send + Sync>;

/// A test hold inside the consumer's permit, before it folds: (item index).
#[cfg(test)]
pub(crate) type ConsumeHook = std::sync::Arc<dyn Fn(usize) + Send + Sync>;

/// Test holds at a partition's chart bake and cache I/O, and in the consumer.
/// The chart and I/O hooks receive the light's position in the stage's
/// layer-light list and the target layer.
#[cfg(test)]
#[derive(Clone, Default)]
pub(crate) struct PartitionHooks {
    pub(crate) before_chart: Option<ChartHook>,
    pub(crate) before_get: Option<PartitionIoHook>,
    pub(crate) before_put: Option<PartitionIoHook>,
    pub(crate) in_consume: Option<ConsumeHook>,
}

/// Warn each static light flagged by this stage's emitter test (`texels`,
/// keyed by source index) or by the probe-point bakes' test (`probes`, keyed
/// by position in `static_lights`,
/// [`crate::direct_sh_bake::probe_point_emitters`]), once, on the caller
/// thread. The probe stages run first and do not warn, so
/// a light only they flag still warns here.
fn warn_embedded_emitters(
    texels: &EmbeddedEmitters,
    probes: &EmbeddedEmitters,
    static_lights: &StaticBakedLights<'_>,
    light_source_labels: &[String],
) {
    let entries = static_lights.entries();
    // Source indices ascend with position in the static namespace.
    let probes = probes.rekeyed(|position| entries[position].source_index);
    EmbeddedEmitters::warn(
        "static",
        texels,
        &probes,
        |source| {
            entries
                .binary_search_by_key(&source, |entry| entry.source_index)
                .ok()
                .map(|at| entries[at].light)
        },
        |source| light_source_labels.get(source).map(String::as_str),
    );
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn bake_fused_prepared(
    args: &Args,
    stage_cache: Option<&StageCache>,
    lightmap_control: &BakeControl,
    shadowmask_control: &BakeControl,
    geometry: &mut GeometryResult,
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
        &PartitionWindow::default(),
    )
}

/// The fused bake under `window`, without the mover light gate.
#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub(crate) fn bake_fused_windowed(
    args: &Args,
    stage_cache: Option<&StageCache>,
    lightmap_control: &BakeControl,
    shadowmask_control: &BakeControl,
    geometry: &mut GeometryResult,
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
        window,
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn bake_fused_with_movers(
    args: &Args,
    stage_cache: Option<&StageCache>,
    lightmap_control: &BakeControl,
    shadowmask_control: &BakeControl,
    geometry: &mut GeometryResult,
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
    window: &PartitionWindow,
) -> anyhow::Result<FusedLightingOutput> {
    peak::gate_working_set(
        &prepared,
        MetadataCounts::new(static_lights, alpha_lights, primitives.len())
            .with_movers(mover_poses.map_or(0, |poses| poses.analysed.len())),
        config.uncompressed_irradiance,
        window.size,
        args.working_set_max_bytes,
    )?;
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
    let layer_lights: Vec<_> = static_lights
        .entries()
        .iter()
        .filter(|entry| entry.light.shadow_type != ShadowType::Sdf)
        .collect();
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
    // Partition keys feed only the cache, so an uncached bake hashes nothing.
    let layer_prefixes = if stage_cache.is_some() && !prepared.placements.is_empty() {
        layer_key_prefixes(
            &layer_lights,
            &shared,
            primitives,
            geometry,
            density,
            args.soft_shadow_samples,
            config.penumbra_floor,
            window.size,
            lightmap_control,
        )
    } else {
        Vec::new()
    };
    let eligible =
        shadowmask_bake::owner_eligible_lights(static_lights, alpha_lights, shadow_selection);
    let label_source: std::collections::HashMap<u16, usize> = eligible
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
    // The shadowmask memo resolves before the lightmap memo can choose to skip
    // the walk; on a miss, ownership is decided inside the walk.
    let mut shadowmask = shadowmask_bake::prepare_fused_shadowmask(
        eligible,
        &eligible_layer_hash,
        static_spec_light_count,
        prepared.layer_count,
        &shared,
        &shadowmask_bake::EstimateScene {
            cut_parents: &prepared.cut_parents,
            bvh,
            primitives,
            geometry,
            area_sample_count: args.soft_shadow_samples,
            penumbra_floor: config.penumbra_floor,
            embedded_emitters: &embedded_emitters,
        },
        config.section_codec,
        stage_cache,
        !bypass_section_memos,
        shadowmask_control,
    )?;
    #[cfg(test)]
    shadowmask.set_raw_fill_probe(window.raw_fill_probe.clone());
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
    let log_report = |report: &shadowmask_bake::OwnerReport,
                      estimate: &shadowmask_bake::EstimateStats| {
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
    };

    let total = prepared.placements.len().saturating_mul(layer_lights.len());
    lightmap_control.publish_total(total);

    #[cfg(not(test))]
    let step_threshold = TEXEL_STEP_THRESHOLD;
    #[cfg(test)]
    let step_threshold = window.step_threshold.unwrap_or(TEXEL_STEP_THRESHOLD);
    let section_key = stage_cache.map(|_| {
        let input_hash = lightmap_layer::section_input_hash(
            layer_hashes(&layer_prefixes, prepared.layer_count),
            &shared,
            density,
            config.uncompressed_irradiance,
            config.direction_texel_scale,
            step_threshold,
            &prepared.cut_parents,
            crate::ray_traversal::TRACER_EPOCH,
            CodecIdentity::current(config.section_codec),
        );
        CacheKey::new(
            "lightmap_section",
            lightmap_layer::LIGHTMAP_SECTION_VERSION,
            &input_hash,
        )
    });
    let cached_section = stage_cache
        .filter(|_| !bypass_reads && !bypass_section_memos)
        .zip(section_key.as_ref())
        .and_then(|(cache, key)| cache.get(key))
        .and_then(|bytes| {
            let sites = CutSites::new(&prepared.cut_parents, &prepared.charts);
            let Some((report, section_bytes)) =
                TexelStepReport::parse(&bytes, layer_lights.len(), &sites)
            else {
                log::warn!(
                    "[Compiler] corrupt lightmap section, recomposing: malformed texel-step report"
                );
                return None;
            };
            match postretro_level_format::lightmap::LightmapSection::from_bytes(section_bytes) {
                Ok(section) => match lightmap_layer::validate_cached_lightmap_section(
                    &section,
                    &shared,
                    config.uncompressed_irradiance,
                ) {
                    Ok(()) => Some((section, report)),
                    Err(reason) => {
                        log::warn!(
                            "[Compiler] lightmap_section cache entry does not match current atlas ({reason}), recomposing"
                        );
                        None
                    }
                },
                Err(err) => {
                    log::warn!("[Compiler] corrupt lightmap section, recomposing: {err}");
                    None
                }
            }
        });
    let compose_lightmap = cached_section.is_none();
    if let Some(cache) = stage_cache {
        let outcome = if bypass_reads {
            "bypassed (reach verify)"
        } else if bypass_section_memos {
            "bypassed (chart dump)"
        } else if compose_lightmap {
            "miss"
        } else {
            "hit"
        };
        log::info!("[cache] lightmap_section {outcome}");
        if !compose_lightmap {
            // The memo stands in for every partition it summarizes; the next
            // prune must keep them as the recompose fallback for a light edit.
            for hash in layer_hashes(&layer_prefixes, prepared.layer_count) {
                cache.mark_used(&CacheKey::new(
                    "lightmap_layer",
                    lightmap_layer::LAYER_FORMAT_VERSION,
                    &hash,
                ));
            }
        }
    }

    // The gate's memo resolves before either pass, so a pass walks only the
    // partitions of lights it did not serve.
    let mut gate = MoverGateDetector::new(mover_poses, &shared, &layer_lights);
    if let (Some(gate), Some(cache)) = (gate.as_mut(), stage_cache) {
        gate.consult_memo(cache, !bypass_reads, &layer_prefixes, prepared.layer_count);
    }

    let mut texel_step_elapsed = Duration::ZERO;
    let (section, texel_steps) = if let Some(cached) = cached_section {
        cached
    } else {
        // Every bake layer is folded, dilated, encoded, and sliced into its
        // blocks before the next layer's first partition is folded (that
        // layer's partitions may already be baking). With no direct
        // layer-bearing light (all static lights resolve through the SDF) the
        // fold is empty and every block encodes zero irradiance and neutral
        // direction.
        let mut builder = lightmap_bake::BlockSectionBuilder::new(
            &prepared.layout,
            config.uncompressed_irradiance,
            config.section_codec,
        );
        if let Some((lightmap, _)) = &chart_dump {
            builder.attach_chart_dump(LightmapCapture::new(
                lightmap.clone(),
                &prepared.charts,
                &prepared.placements,
            ));
        }
        let mut texel_steps = TexelStepReport::default();
        if layer_lights.is_empty() {
            for target_layer in 0..prepared.layer_count {
                // Dilate and whole-layer encode are CPU work bounded by `-j`,
                // like every other layer close.
                let _permit = lightmap_control.governor().enter();
                let mut plane =
                    lightmap_layer::empty_composite(prepared.atlas_width, prepared.atlas_height);
                plane.dilate();
                builder.push_layer(target_layer, &plane);
            }
        } else {
            // Items run layer-major in global light order, the fold order
            // `IncrementalLayerAccumulator::fold_partition` requires. One layer
            // plane is live: the consumer closes a layer when the first item of
            // the next one arrives.
            let items = LayerItems::all(prepared.layer_count, layer_lights.len());
            // Every partition this pass bakes or loads is checked, so a layer
            // cache hit reports what its bake found.
            let detector = StepDetector::new(
                step_threshold,
                &shared,
                bvh,
                primitives,
                geometry,
                &prepared.cut_parents,
            );
            if let Some(reach) = stage_reach.as_mut() {
                reach.build_index(
                    &prepared.charts,
                    config.penumbra_floor,
                    window,
                    lightmap_control,
                );
            }
            let source = LayerPartitions::new(
                args,
                stage_cache,
                lightmap_control,
                geometry,
                bvh,
                primitives,
                &shared,
                &layer_lights,
                &layer_prefixes,
                items,
                config.penumbra_floor,
                &embedded_emitters,
                Some(&detector),
                gate.as_ref(),
                stage_reach.as_ref(),
                window,
            );
            let mut open: Option<(u32, lightmap_layer::IncrementalLayerAccumulator)> = None;
            let mut close_layer =
                |(layer, accumulator): (u32, lightmap_layer::IncrementalLayerAccumulator)| {
                    let mut plane = accumulator.finish();
                    plane.dilate();
                    builder.push_layer(layer, &plane);
                };
            window::consume_in_order(
                &source,
                lightmap_control.governor(),
                items.len(),
                window.size,
                |item, partition| {
                    // The consumer runs on whichever worker holds its lock, beside
                    // up to `permits` chart tasks. Its fold, dilate, and
                    // whole-layer encode are CPU work bounded by `-j`, not ray
                    // work; without a permit, `-j 1` would run two busy cores.
                    // It waits only for a free permit, never on a chart task, and
                    // no chart task waits on it; the permit drops on return,
                    // before the window admits new items.
                    let _permit = lightmap_control.governor().enter();
                    #[cfg(test)]
                    if let Some(hook) = &window.hooks.in_consume {
                        hook(item);
                    }
                    let (layer, light) = items.get(item);
                    if open
                        .as_ref()
                        .is_none_or(|(open_layer, _)| *open_layer != layer)
                    {
                        if let Some(done) = open.take() {
                            close_layer(done);
                        }
                        open = Some((
                            layer,
                            lightmap_layer::IncrementalLayerAccumulator::for_atlas_layer(
                                &shared, layer,
                            ),
                        ));
                    }
                    let entry = layer_lights[light];
                    let (_, accumulator) = open.as_mut().expect("a layer accumulator is open");
                    accumulator.fold_partition(entry.light, &partition, &shared);
                    shadowmask.consume_partition(entry.source_index, &partition, &shared);
                },
                #[cfg(test)]
                window.probe.clone(),
            );
            if let Some(done) = open.take() {
                // The last layer closes after the window drains: one permit,
                // as for every close the consumer runs.
                let _permit = lightmap_control.governor().enter();
                close_layer(done);
            }
            drop(source);
            (texel_steps, texel_step_elapsed) = detector.finish();
        }
        (builder.finish(), texel_steps)
    };
    // Cold, warm or replayed, the same report logs once, here, on the
    // caller's thread.
    texel_steps.log("static", |light| {
        let entry = layer_lights.get(light as usize)?;
        light_source_labels
            .get(entry.source_index)
            .map(String::as_str)
    });

    // After a lightmap memo hit, read the partitions the shadowmask memo or the
    // gate's memo still needs: the owner-eligible lights on a shadowmask miss,
    // and the lights the gate did not serve. Each partition is read (or, with
    // its layer entry gone, baked) once here, feeds both, and is never read by
    // a later pipeline stage. The shadowmask ignores a source that cannot own.
    if !compose_lightmap {
        let selected: Vec<usize> = layer_lights
            .iter()
            .enumerate()
            .filter_map(|(light, entry)| {
                (shadowmask.needs_source(entry.source_index)
                    || gate.as_ref().is_some_and(|gate| gate.wants(light)))
                .then_some(light)
            })
            .collect();
        let items = LayerItems::selected(prepared.layer_count, &selected);
        if let Some(reach) = stage_reach.as_mut().filter(|_| !selected.is_empty()) {
            reach.build_index(
                &prepared.charts,
                config.penumbra_floor,
                window,
                lightmap_control,
            );
        }
        let source = LayerPartitions::new(
            args,
            stage_cache,
            lightmap_control,
            geometry,
            bvh,
            primitives,
            &shared,
            &layer_lights,
            &layer_prefixes,
            items,
            config.penumbra_floor,
            &embedded_emitters,
            None,
            gate.as_ref(),
            stage_reach.as_ref(),
            window,
        );
        let completed_work = prepared.placements.len().saturating_mul(selected.len());
        window::consume_in_order(
            &source,
            lightmap_control.governor(),
            items.len(),
            window.size,
            |item, partition| {
                // Permitted for the same reason as the compose pass's consumer.
                let _permit = lightmap_control.governor().enter();
                #[cfg(test)]
                if let Some(hook) = &window.hooks.in_consume {
                    hook(item);
                }
                let (_, light) = items.get(item);
                shadowmask.consume_partition(layer_lights[light].source_index, &partition, &shared);
            },
            #[cfg(test)]
            window.probe.clone(),
        );
        // Each selected light advanced one unit per chart, so the rest of
        // the published `total` is completed here to leave progress at 100%.
        if completed_work < total {
            lightmap_control.advance(total - completed_work);
        }
    }

    // The stage line, then a verify mismatch fails the bake before the
    // section and gate memos are written.
    if let Some(reach) = &stage_reach {
        reach.finish(light_source_labels, !compose_lightmap)?;
    }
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
        cache::cache_lightmap_section(cache, key, &section, &texel_steps);
    }
    let shadowmask_bake::FusedShadowmaskOutput {
        section: shadowmask,
        report: shadowmask_report,
        estimate: shadowmask_estimate,
        elapsed: shadowmask_elapsed,
    } = shadowmask.finish(&shared);
    log_report(&shadowmask_report, &shadowmask_estimate);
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
    })
}

#[cfg(test)]
mod tests;

#[cfg(test)]
thread_local! {
    pub(crate) static RAW_FILL_AT_LIGHTMAP_CACHE_WRITE: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
}
