//! The SH delta and direct-SH stages: ids 27, 35 and 45, the
//! EntityShadowLights row and id 41, each delta checked against its plan.
//! See: context/lib/build_pipeline.md §Compiler pipeline

use std::sync::Arc;

use postretro_level_format::animated_direct_sh_delta_volumes::AnimatedDirectShDeltaVolumesSection;
use postretro_level_format::delta_sh_volumes::DeltaShVolumesSection;
use postretro_level_format::direct_sh_delta_volumes::DirectShDeltaVolumesSection;
use postretro_level_format::direct_sh_volume::DirectShVolumeSection;
use postretro_level_format::entity_shadow_lights::EntityShadowLightsSection;

use super::delta_plan::{DeltaCsrPlan, ensure_bake_csr_matches_plan};
use super::runtime_cells::RuntimeCells;
use super::sh_analysis_stage::log_direct_sh_delta_stats;
use super::texture_stage::MaterialStageResult;
#[cfg(test)]
use super::window_ledger;
use super::{StageId, begin_stage, finish_stage, stage_units};
use crate::bake_control::BakeControl;
use crate::bvh_build::BvhPrimitive;
use crate::delta_drop_policy::ScriptMutableDescriptorSlots;
use crate::delta_sh_cache::ProbePointCacheCounts;
use crate::governor::Governor;
use crate::light_namespaces::{AlphaLightsNs, AnimatedBakedLights, StaticBakedLights};
use crate::lightmap_bake::LightmapConfig;
use crate::probe_grid::ProbeGrid;
use crate::reporter::{Reporter, Timings, UnitKind, WallSpan};
use crate::texel_footprint::EmbeddedEmitters;
use crate::{
    Args, animated_direct_sh_bake, cache, delta_sh_bake, direct_sh_bake, geometry, pack, sh_bake,
};

/// What the SH delta and direct-SH stages read.
pub(super) struct ShDeltaStagesInputs<'a, 'l> {
    pub(super) args: &'a Args,
    pub(super) material_stage: &'a MaterialStageResult,
    pub(super) bvh: &'a bvh::bvh::Bvh<f32, 3>,
    pub(super) bvh_primitives: &'a [BvhPrimitive],
    pub(super) geo_result: &'a geometry::GeometryResult,
    pub(super) runtime: &'a RuntimeCells,
    /// The build's probe grid and affinity flood.
    pub(super) probe_grid: &'a ProbeGrid<'a>,
    pub(super) sh_ctx: &'a sh_bake::ShBakeCtx<'l>,
    pub(super) sh_config: &'a sh_bake::ShConfig,
    pub(super) lightmap_config: &'a LightmapConfig,
    pub(super) static_baked_lights: &'a StaticBakedLights<'l>,
    pub(super) animated_baked_lights: &'a AnimatedBakedLights<'l>,
    pub(super) alpha_lights_ns: &'a AlphaLightsNs<'l>,
    pub(super) script_mutable_descriptor_slots: &'a ScriptMutableDescriptorSlots,
    pub(super) static_embedded_emitters: &'a EmbeddedEmitters,
    /// The plan phase's EntityShadowLights selection and its time.
    pub(super) raw_entity_shadow_lights_section: Option<EntityShadowLightsSection>,
    /// The selection's wall time, within the SH gates' plan.
    pub(super) entity_shadow_lights_span: WallSpan,
    pub(super) indirect_plan: &'a DeltaCsrPlan,
    pub(super) direct_plan: &'a DeltaCsrPlan,
    pub(super) animated_direct_plan: &'a DeltaCsrPlan,
    pub(super) stage_cache: &'a Option<cache::StageCache>,
    pub(super) governor: &'a Arc<Governor>,
    pub(super) reporter: &'a Arc<dyn Reporter>,
    pub(super) timings: &'a mut Timings,
    #[cfg(test)]
    pub(super) windows: &'a mut window_ledger::Windows,
}

/// The sections the SH delta and direct-SH stages bake.
pub(super) struct ShDeltaStages {
    pub(super) delta_sh_volumes_section: Option<DeltaShVolumesSection>,
    pub(super) direct_sh_volume_section: Option<DirectShVolumeSection>,
    /// Pre-BC6H base-direct capture for the final shared stored-set pack.
    pub(super) sh_analyze_base_direct: Option<DirectShVolumeSection>,
    pub(super) animated_embedded_emitters: EmbeddedEmitters,
    pub(super) animated_direct_sh_delta_volumes_section:
        Option<AnimatedDirectShDeltaVolumesSection>,
    pub(super) entity_shadow_lights_section: Option<EntityShadowLightsSection>,
    pub(super) direct_sh_delta_volumes_section: Option<DirectShDeltaVolumesSection>,
    pub(super) probe_point_counts: ProbePointCacheCounts,
}

/// Run DeltaShBake, DirectShBake, AnimatedDirectShBake, EntityShadowLights
/// and DirectShDeltaBake in order.
pub(super) fn run_sh_delta_stages(
    inputs: ShDeltaStagesInputs<'_, '_>,
) -> anyhow::Result<ShDeltaStages> {
    let ShDeltaStagesInputs {
        args,
        material_stage,
        bvh,
        bvh_primitives,
        geo_result,
        runtime,
        probe_grid,
        sh_ctx,
        sh_config,
        lightmap_config,
        static_baked_lights,
        animated_baked_lights,
        alpha_lights_ns,
        script_mutable_descriptor_slots,
        static_embedded_emitters,
        raw_entity_shadow_lights_section,
        entity_shadow_lights_span,
        indirect_plan,
        direct_plan,
        animated_direct_plan,
        stage_cache,
        governor,
        reporter,
        timings,
        #[cfg(test)]
        windows,
    } = inputs;
    let stage_start = begin_stage(reporter.as_ref(), StageId::DeltaShBake);
    let delta_sh_progress = stage_units::declare(reporter.as_ref(), StageId::DeltaShBake);
    let delta_sh_control = BakeControl::new(Arc::clone(governor), &delta_sh_progress);
    // Per-entry cache outcomes of the probe-point stages, for the build's
    // one summary line; each stage's progress advances in its bake.
    let mut probe_point_counts = crate::delta_sh_cache::ProbePointCacheCounts::default();
    let delta_sh_volumes_section = {
        let inputs = delta_sh_bake::DeltaBakeInputs {
            bounce_materials: Some(&material_stage.bounce_materials),
            bvh,
            primitives: bvh_primitives,
            geometry: geo_result,
            tree: &runtime.cells.tree,
            exterior_leaves: &runtime.cells.exterior_cells,
            portals: &runtime.portals,
            animated_lights: animated_baked_lights,
        };
        let (section, tally) = delta_sh_bake::bake_delta_sh_volumes_controlled_with_tally(
            &inputs,
            &probe_grid.flood,
            sh_config,
            stage_cache.as_ref(),
            &delta_sh_control,
        );
        probe_point_counts.indirect_delta = tally;
        stage_units::close(&delta_sh_progress);
        section
    };
    #[cfg(test)]
    windows.delta("id-27 section", delta_sh_volumes_section.as_ref());
    match delta_sh_volumes_section.as_ref() {
        Some(section) => ensure_bake_csr_matches_plan(
            "DeltaShVolumes (id 27)",
            indirect_plan,
            &section.affinity_offsets,
            &section.affinity_lights,
        )?,
        None if indirect_plan.affinity_lights.is_empty() => {}
        None => anyhow::bail!(
            "DeltaShVolumes (id 27) plan/bake CSR divergence: plan has {} entries but the bake emitted no section",
            indirect_plan.affinity_lights.len(),
        ),
    }
    finish_stage(
        timings,
        reporter.as_ref(),
        StageId::DeltaShBake,
        stage_start,
        delta_sh_volumes_section.is_some(),
    );
    if args.verbose {
        if let Some(ref section) = delta_sh_volumes_section {
            delta_sh_bake::log_stats(section);
        } else {
            log::info!("DeltaShVolumes: skipped (no animated lights)");
        }
    }

    let stage_start = begin_stage(reporter.as_ref(), StageId::DirectShBake);
    let direct_sh_progress = stage_units::declare(reporter.as_ref(), StageId::DirectShBake);
    let direct_sh_control = BakeControl::new(Arc::clone(governor), &direct_sh_progress);
    // `static_embedded_emitters` (classified after the SH gates) makes a
    // flagged light trace its full set at every probe: direct SH here, its
    // deltas and the billboard scatter below.
    // Baked static-direct octahedral SH for dynamic objects. Emitted IFF there are
    // static (baked) lights — a map whose only lights are animated produces NO
    // direct section (absence; the loader treats it as direct = 0), so animated
    // direct never double-counts against animated-light weight maps.
    // Display-only: the reporter renders DirectShBake as skipped for a degenerate
    // (empty) probe grid, but the section is still produced unconditionally when
    // static lights exist — preserving byte-identity with the baseline and keeping
    // the downstream EntityShadowLights selection running exactly as before.
    let mut direct_sh_present = false;
    // Pre-BC6H base-direct capture for the final shared stored-set pack and
    // optional analysis. Every id-35 bake retains it, including an opt-out map.
    let mut sh_analyze_base_direct: Option<
        postretro_level_format::direct_sh_volume::DirectShVolumeSection,
    > = None;
    let direct_sh_volume_section = if static_baked_lights.is_empty() {
        if args.verbose {
            log::info!("DirectShVolume: skipped (no static lights)");
        }
        None
    } else {
        let inputs = direct_sh_bake::DirectBakeInputs {
            sh_ctx,
            portals: &runtime.portals,
            embedded_emitters: static_embedded_emitters,
        };
        // Warm path passes the shared `StageCache`; cold (`--no-cache`/`--release`)
        // passes `None`. The direct bake caches each light's terms over its
        // reach with the provably-zero light-reach cull in both modes — output
        // is byte-identical regardless of path.
        let (raw, tally) = direct_sh_bake::bake_direct_sh_volume_with_tally(
            &inputs,
            probe_grid,
            sh_config,
            stage_cache.as_ref(),
            &direct_sh_control,
        );
        probe_point_counts.direct_volume = tally;
        if args.verbose {
            direct_sh_bake::log_cull_savings(&inputs, probe_grid);
        }
        direct_sh_present = raw.grid_dimensions != [0, 0, 0];
        sh_analyze_base_direct = Some(raw.clone());
        Some(raw)
    };
    stage_units::close(&direct_sh_progress);

    finish_stage(
        timings,
        reporter.as_ref(),
        StageId::DirectShBake,
        stage_start,
        direct_sh_present,
    );
    let stage_start = begin_stage(reporter.as_ref(), StageId::AnimatedDirectShBake);
    let animated_direct_sh_progress =
        stage_units::declare(reporter.as_ref(), StageId::AnimatedDirectShBake);
    let animated_direct_sh_control =
        BakeControl::new(Arc::clone(governor), &animated_direct_sh_progress);
    // As for static lights; shared with the animated billboard scatter, and
    // warned with the weight-map stage's own flags, or alone when that stage
    // has no chunk to bake.
    let animated_embedded_emitters = animated_direct_sh_bake::embedded_emitters(
        sh_ctx,
        animated_baked_lights,
        lightmap_config.penumbra_floor,
        &animated_direct_sh_control,
    );
    let animated_direct_sh_delta_volumes_section = if animated_baked_lights.is_empty() {
        None
    } else {
        let inputs = animated_direct_sh_bake::AnimatedDirectShBakeInputs {
            sh_ctx,
            portals: &runtime.portals,
            animated_lights: animated_baked_lights,
            mutable_descriptors: script_mutable_descriptor_slots,
            embedded_emitters: &animated_embedded_emitters,
        };
        let (section, tally) =
            animated_direct_sh_bake::bake_animated_direct_sh_delta_volumes_controlled_with_tally(
                &inputs,
                probe_grid,
                sh_config,
                stage_cache.as_ref(),
                &animated_direct_sh_control,
            );
        probe_point_counts.animated_direct_delta = tally;
        section
    };
    stage_units::close(&animated_direct_sh_progress);
    #[cfg(test)]
    windows.animated_delta(
        "id-45 section",
        animated_direct_sh_delta_volumes_section.as_ref(),
    );
    match animated_direct_sh_delta_volumes_section.as_ref() {
        Some(section) => ensure_bake_csr_matches_plan(
            "AnimatedDirectShDeltaVolumes (id 45)",
            animated_direct_plan,
            &section.affinity_offsets,
            &section.affinity_lights,
        )?,
        None if animated_direct_plan.affinity_lights.is_empty() => {}
        None => anyhow::bail!(
            "AnimatedDirectShDeltaVolumes (id 45) plan/bake CSR divergence: plan has {} entries but the bake emitted no section",
            animated_direct_plan.affinity_lights.len(),
        ),
    }
    finish_stage(
        timings,
        reporter.as_ref(),
        StageId::AnimatedDirectShBake,
        stage_start,
        animated_direct_sh_delta_volumes_section.is_some(),
    );
    if args.verbose {
        if let Some(ref section) = animated_direct_sh_delta_volumes_section {
            animated_direct_sh_bake::log_stats(section);
        } else {
            log::info!("AnimatedDirectShDeltaVolumes: skipped (no animated lights or probe grid)");
        }
    }

    // Selection already ran in the pre-bake plan phase. Begin the reporter
    // stage here to preserve the established visible stage order.
    reporter.begin_stage(StageId::EntityShadowLights);
    if args.verbose {
        if let Some(ref section) = raw_entity_shadow_lights_section {
            log::info!(
                "EntityShadowLights: selected {} static light candidate(s)",
                section.light_indices.len()
            );
        } else {
            log::info!("EntityShadowLights: skipped (no DirectShVolume selection)");
        }
    }

    let stage_start = begin_stage(reporter.as_ref(), StageId::DirectShDeltaBake);
    let direct_sh_delta_progress =
        stage_units::declare(reporter.as_ref(), StageId::DirectShDeltaBake);
    let direct_sh_delta_control = BakeControl::new(Arc::clone(governor), &direct_sh_delta_progress);
    let raw_direct_sh_delta_volumes_section =
        raw_entity_shadow_lights_section
            .as_ref()
            .and_then(|section| {
                let inputs = direct_sh_bake::DirectBakeInputs {
                    sh_ctx,
                    portals: &runtime.portals,
                    embedded_emitters: static_embedded_emitters,
                };
                let (section, tally) =
                    direct_sh_bake::bake_direct_sh_delta_volumes_controlled_with_tally(
                        &inputs,
                        probe_grid,
                        sh_config,
                        alpha_lights_ns,
                        section,
                        stage_cache.as_ref(),
                        &direct_sh_delta_control,
                    );
                probe_point_counts.direct_delta = tally;
                section
            });
    match raw_direct_sh_delta_volumes_section.as_ref() {
        Some((section, _)) => ensure_bake_csr_matches_plan(
            "DirectShDeltaVolumes (id 41)",
            direct_plan,
            &section.affinity_offsets,
            &section.affinity_lights,
        )?,
        None if direct_plan.affinity_lights.is_empty() => {}
        None => anyhow::bail!(
            "DirectShDeltaVolumes (id 41) plan/bake CSR divergence: plan has {} entries but the bake emitted no section",
            direct_plan.affinity_lights.len(),
        ),
    }
    stage_units::close(&direct_sh_delta_progress);
    let direct_sh_delta_span = WallSpan::since(stage_start);

    let (entity_shadow_lights_section, direct_sh_delta_volumes_section, direct_sh_delta_stats) =
        match raw_entity_shadow_lights_section {
            Some(selection) => match raw_direct_sh_delta_volumes_section {
                Some((deltas, stats))
                    if direct_sh_volume_section.as_ref().is_some_and(|direct| {
                        pack::direct_sh_delta_is_usable_for_selection(
                            &deltas,
                            direct,
                            selection.light_indices.len(),
                        )
                    }) =>
                {
                    (Some(selection), Some(deltas), Some(stats))
                }
                Some(_) => {
                    log::warn!(
                        "EntityShadowLights: clearing {} selected static light candidate(s) because DirectShDeltaVolumes is unusable for the DirectShVolume base",
                        selection.light_indices.len()
                    );
                    (None, None, None)
                }
                None => {
                    log::warn!(
                        "EntityShadowLights: clearing {} selected static light candidate(s) because DirectShDeltaVolumes is absent",
                        selection.light_indices.len()
                    );
                    (None, None, None)
                }
            },
            None => (None, None, None),
        };
    timings.row(
        StageId::EntityShadowLights.label(),
        entity_shadow_lights_span,
    );
    // Selection ran in the plan phase, every build.
    stage_units::whole_stage(
        reporter.as_ref(),
        StageId::EntityShadowLights,
        UnitKind::Fresh,
    );
    if entity_shadow_lights_section.is_some() {
        reporter.finish_stage(StageId::EntityShadowLights);
    } else {
        reporter.skip_stage(StageId::EntityShadowLights);
    }
    #[cfg(test)]
    windows.direct_delta("id-41 section", direct_sh_delta_volumes_section.as_ref());
    timings.row(StageId::DirectShDeltaBake.label(), direct_sh_delta_span);
    if direct_sh_delta_volumes_section.is_some() {
        reporter.finish_stage(StageId::DirectShDeltaBake);
    } else {
        reporter.skip_stage(StageId::DirectShDeltaBake);
    }
    log_direct_sh_delta_stats(direct_sh_delta_stats.as_ref(), args.verbose);
    // The SH delta and direct-SH stages end: what the SH-delta gate's
    // projection prices, with what the mover channel carries through them.
    #[cfg(test)]
    crate::live_bytes::phase("sh delta stages");
    // The direct window prices the other SH sections alive beside it, which
    // the SH-delta gate's base-copy share covers before it.
    #[cfg(test)]
    {
        windows.direct_volume("id-35 section", direct_sh_volume_section.as_ref());
        windows.direct_volume("id-35 analysis clone", sh_analyze_base_direct.as_ref());
        windows.entity_shadow(entity_shadow_lights_section.as_ref());
    }

    Ok(ShDeltaStages {
        delta_sh_volumes_section,
        direct_sh_volume_section,
        sh_analyze_base_direct,
        animated_embedded_emitters,
        animated_direct_sh_delta_volumes_section,
        entity_shadow_lights_section,
        direct_sh_delta_volumes_section,
        probe_point_counts,
    })
}
