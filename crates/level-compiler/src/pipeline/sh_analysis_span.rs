//! The SH analysis span, from the id-41 stage to billboard scatter: delta
//! finalisation, id 57's finish, base density and the id-34/35 encode,
//! served whole from its memo when what it reads is unchanged.
//! See: context/lib/build_pipeline.md §Compiler pipeline · §Build Cache (SH analysis)

mod memo;

use std::sync::Arc;
use std::time::Instant;

use postretro_level_format::animated_direct_sh_delta_volumes::AnimatedDirectShDeltaVolumesSection;
use postretro_level_format::delta_sh_volumes::DeltaShVolumesSection;
use postretro_level_format::direct_sh_delta_volumes::DirectShDeltaVolumesSection;
use postretro_level_format::direct_sh_volume::DirectShVolumeSection;
use postretro_level_format::entity_shadow_lights::EntityShadowLightsSection;
use postretro_level_format::mover_probe_channel::MoverProbeChannelSection;
use postretro_level_format::sh_volume::OctahedralShVolumeSection;

use self::memo::{AnalysisKeyInputs, AnalysisMemo, AnalysisOutputRefs, AnalysisSettings};
#[cfg(test)]
pub(crate) use self::memo::{SH_ANALYSIS_STAGE_ID, SH_ANALYSIS_STAGE_VERSION};
use super::mover_probe_stage::DirectHalf;
use super::sh_analysis_stage::{
    apply_coarsen_classification, combined_protect_aabbs, run_sh_analysis,
    run_sh_coarsening_if_enabled,
};
#[cfg(test)]
use super::window_ledger;
use crate::cache::StageCache;
use crate::delta_drop_policy::ScriptMutableDescriptorSlots;
use crate::governor::Governor;
use crate::lightmap_bake::LightmapConfig;
use crate::reporter::{Timings, WallSpan};
use crate::{
    Args, delta_sections, direct_sh_bake, map_data, pack, resolve_sh_density_fidelity, sh_analyze,
    sh_bake, sh_coarsen, sh_density,
};

/// What the SH analysis span reads: the baked SH sections, owned, and the
/// mover channel's direct half.
pub(super) struct ShAnalysisSpanInputs<'a> {
    pub(super) args: &'a Args,
    pub(super) map_data: &'a map_data::MapData,
    pub(super) sh_coarsening_enabled: bool,
    pub(super) retain_sh_analyze_dense_deltas: bool,
    pub(super) lightmap_config: &'a LightmapConfig,
    pub(super) script_mutable_descriptor_slots: &'a ScriptMutableDescriptorSlots,
    pub(super) governor: &'a Arc<Governor>,
    /// The build cache: the memo serves the span whole when it holds what
    /// the span reads. `None`, or analysis output requested, runs it.
    pub(super) stage_cache: &'a Option<StageCache>,
    /// Id 34 as the SH base baked it, before its stored-set pack.
    pub(super) sh_volume_section: OctahedralShVolumeSection,
    /// The dense RGBA16F indirect source id 34 packs from.
    pub(super) sh_analyze_base_indirect: Option<OctahedralShVolumeSection>,
    pub(super) direct_sh_volume_section: Option<DirectShVolumeSection>,
    /// The pre-BC6H base-direct capture id 35 packs from.
    pub(super) sh_analyze_base_direct: Option<DirectShVolumeSection>,
    pub(super) delta_sh_volumes_section: Option<DeltaShVolumesSection>,
    pub(super) entity_shadow_lights_section: Option<EntityShadowLightsSection>,
    pub(super) direct_sh_delta_volumes_section: Option<DirectShDeltaVolumesSection>,
    pub(super) animated_direct_sh_delta_volumes_section:
        Option<AnimatedDirectShDeltaVolumesSection>,
    pub(super) provisional_mover_channel: Option<MoverProbeChannelSection>,
    /// Finishes id 57 once ids 41 and 45 are final, then drops.
    pub(super) mover_direct_half: Option<DirectHalf>,
    pub(super) timings: &'a mut Timings,
    #[cfg(test)]
    pub(super) windows: window_ledger::Windows,
}

/// The SH analysis span's Build Summary row. The Mover Pose Light stage,
/// which runs before it, keeps its own row.
pub(super) const SH_ANALYSIS_ROW: &str = "SH Analysis";

/// The finalized SH sections: the delta sections with id 57, and ids 34 and
/// 35 both packed and encoded.
pub(super) struct ShAnalysisSpan {
    pub(super) delta_sections: delta_sections::PostBakeDeltaSections,
    pub(super) sh_volume_section: OctahedralShVolumeSection,
    pub(super) direct_sh_volume_section: Option<DirectShVolumeSection>,
    pub(super) packed_sh_volume: OctahedralShVolumeSection,
    pub(super) packed_direct: Option<DirectShVolumeSection>,
    pub(super) mover_placement_summary: Option<String>,
}

/// Finalize the delta sections and id 57, classify and pack the shared base
/// levels, and encode ids 34 and 35: served from the memo on a hit, and run
/// (then stored) on a miss. `--sh-analyze` bypasses the memo and runs the
/// pass as it always has, dense-delta retention included. The mover
/// channel's direct finish runs outside the memo on both paths.
pub(super) fn run_sh_analysis_span(
    inputs: ShAnalysisSpanInputs<'_>,
) -> anyhow::Result<ShAnalysisSpan> {
    let started = Instant::now();
    let settings = AnalysisSettings {
        coarsening_enabled: inputs.sh_coarsening_enabled,
        protect_aabbs: combined_protect_aabbs(
            &inputs.args.sh_protect_aabbs,
            &inputs.map_data.sh_protect_aabbs,
        ),
        cli_density_fidelity: inputs.args.sh_density_fidelity,
        map_density_fidelity: inputs.map_data.sh_density_fidelity,
        density_fidelity: resolve_sh_density_fidelity(
            inputs.args.sh_density_fidelity,
            inputs.map_data.sh_density_fidelity,
        ),
        force_level: inputs
            .args
            .sh_density_force_level
            .map(|level| level.to_u8()),
        force_scale: inputs.args.sh_density_force_scale,
        uncompressed_indirect: inputs.args.uncompressed_irradiance,
        uncompressed_direct: inputs.lightmap_config.uncompressed_irradiance,
        max_payload_bytes: inputs.args.delta_section_config.max_payload_bytes,
    };
    let memo = inputs
        .stage_cache
        .as_ref()
        .filter(|_| !inputs.args.sh_analyze)
        .and_then(|cache| {
            AnalysisMemo::open(
                cache,
                &AnalysisKeyInputs {
                    sh_volume: &inputs.sh_volume_section,
                    base_indirect: inputs.sh_analyze_base_indirect.as_ref(),
                    direct_volume: inputs.direct_sh_volume_section.as_ref(),
                    base_direct: inputs.sh_analyze_base_direct.as_ref(),
                    indirect_deltas: inputs.delta_sh_volumes_section.as_ref(),
                    entity_shadow_lights: inputs.entity_shadow_lights_section.as_ref(),
                    direct_deltas: inputs.direct_sh_delta_volumes_section.as_ref(),
                    animated_direct_deltas: inputs
                        .animated_direct_sh_delta_volumes_section
                        .as_ref(),
                    provisional_mover_channel: inputs.provisional_mover_channel.as_ref(),
                    mutable_descriptors: inputs.script_mutable_descriptor_slots,
                    settings: &settings,
                },
            )
        });
    let served = memo
        .as_ref()
        .and_then(|memo| memo.load(inputs.sh_volume_section.grid_dimensions));
    let (span, timings) = match served {
        Some(outputs) => serve_analysis(inputs, outputs)?,
        None => run_analysis(inputs, &settings, memo.as_ref())?,
    };
    // The key, the memo's read or the pass, the mover finish and, on a miss,
    // the memo's write.
    timings.row(SH_ANALYSIS_ROW, WallSpan::since(started));
    Ok(span)
}

/// A finished span, and the timings its Build Summary row goes in.
type FinishedSpan<'a> = (ShAnalysisSpan, &'a mut Timings);

/// The served path: the memo's sections in place of the pass, its warnings
/// replayed, the payload cap's line logged again, then the mover finish.
fn serve_analysis(
    inputs: ShAnalysisSpanInputs<'_>,
    outputs: memo::AnalysisOutputs,
) -> anyhow::Result<FinishedSpan<'_>> {
    let ShAnalysisSpanInputs {
        args,
        sh_volume_section,
        sh_analyze_base_indirect,
        direct_sh_volume_section,
        sh_analyze_base_direct,
        delta_sh_volumes_section,
        entity_shadow_lights_section,
        direct_sh_delta_volumes_section,
        animated_direct_sh_delta_volumes_section,
        provisional_mover_channel,
        mover_direct_half,
        timings,
        #[cfg(test)]
        mut windows,
        ..
    } = inputs;
    // The served sections stand in for the pass's inputs, which go now
    // rather than at the span's end.
    drop((
        sh_volume_section,
        sh_analyze_base_indirect,
        direct_sh_volume_section,
        sh_analyze_base_direct,
    ));
    drop((
        delta_sh_volumes_section,
        entity_shadow_lights_section,
        direct_sh_delta_volumes_section,
        animated_direct_sh_delta_volumes_section,
    ));
    let memo::AnalysisOutputs {
        indirect_deltas,
        entity_shadow_lights,
        direct_deltas,
        animated_direct_deltas,
        packed_sh_volume,
        sh_volume,
        packed_direct,
        direct_volume,
        warnings,
    } = outputs;
    for warning in &warnings {
        log::warn!("{warning}");
    }
    let mut delta_sections = delta_sections::PostBakeDeltaSections::new(
        args.delta_section_config,
        indirect_deltas,
        entity_shadow_lights,
        direct_deltas,
        animated_direct_deltas,
    );
    delta_sections.mover_channel = provisional_mover_channel;
    #[cfg(test)]
    {
        windows.mover_channel("id-57 section", delta_sections.mover_channel.as_ref());
        windows.delta("id-27 section", delta_sections.indirect.as_ref());
        windows.direct_delta("id-41 section", delta_sections.direct.as_ref());
        windows.animated_delta("id-45 section", delta_sections.animated_direct.as_ref());
    }
    // The served sections passed the cap when they were stored; checking
    // again logs its line and authoring-budget warning as a cold build does.
    delta_sections.enforce_payload_cap()?;
    ensure_selection_covered(&delta_sections)?;
    let mover_placement_summary = finish_mover_channel(
        mover_direct_half,
        &mut delta_sections,
        #[cfg(test)]
        windows,
    )?;
    let span = ShAnalysisSpan {
        delta_sections,
        sh_volume_section: sh_volume,
        direct_sh_volume_section: direct_volume,
        packed_sh_volume,
        packed_direct,
        mover_placement_summary,
    };
    Ok((span, timings))
}

/// Id 41 still covers every EntityShadowLights selection after the drop.
fn ensure_selection_covered(
    delta_sections: &delta_sections::PostBakeDeltaSections,
) -> anyhow::Result<()> {
    if let (Some(selection), Some(deltas)) = (
        delta_sections.entity_shadow_lights.as_ref(),
        delta_sections.direct.as_ref(),
    ) {
        anyhow::ensure!(
            pack::direct_sh_delta_covers_selection(deltas, selection.light_indices.len()),
            "DirectShDeltaVolumes lost coverage for an EntityShadowLights selection after delta dropping"
        );
    }
    Ok(())
}

/// Settle id 57's own-tile flags against the final ids 41 and 45, then drop
/// the direct half. Runs where the pass always ran it, over served or fresh
/// sections alike. The Build Summary's placement line, when id 57 ships.
fn finish_mover_channel(
    mover_direct_half: Option<DirectHalf>,
    delta_sections: &mut delta_sections::PostBakeDeltaSections,
    #[cfg(test)] mut windows: window_ledger::Windows,
) -> anyhow::Result<Option<String>> {
    let mut mover_placement_summary = None;
    if let Some(half) = mover_direct_half.as_ref() {
        half.finish_section(delta_sections)?;
        #[cfg(test)]
        windows.mover_channel("id-57 section", delta_sections.mover_channel.as_ref());
        mover_placement_summary = delta_sections
            .mover_channel
            .as_ref()
            .map(|section| half.summary_line(section));
    }
    drop(mover_direct_half);
    // The direct half ends: what the SH base gate's direct phase prices.
    #[cfg(test)]
    {
        windows.release("mover direct entries");
        crate::live_bytes::phase("mover direct");
        drop(windows);
    }
    Ok(mover_placement_summary)
}

/// The pass: drop, coarsening, envelope, base levels, compaction, cap, the
/// mover finish, `--sh-analyze` when requested, then the packs and the
/// id-34/35 encode; stored in `memo` when one is open.
fn run_analysis<'a>(
    inputs: ShAnalysisSpanInputs<'a>,
    settings: &AnalysisSettings,
    memo: Option<&AnalysisMemo<'_>>,
) -> anyhow::Result<FinishedSpan<'a>> {
    let ShAnalysisSpanInputs {
        args,
        map_data: _,
        sh_coarsening_enabled,
        retain_sh_analyze_dense_deltas,
        lightmap_config,
        script_mutable_descriptor_slots,
        governor,
        stage_cache: _,
        mut sh_volume_section,
        mut sh_analyze_base_indirect,
        mut direct_sh_volume_section,
        mut sh_analyze_base_direct,
        delta_sh_volumes_section,
        entity_shadow_lights_section,
        direct_sh_delta_volumes_section,
        animated_direct_sh_delta_volumes_section,
        provisional_mover_channel,
        mover_direct_half,
        timings,
        #[cfg(test)]
        mut windows,
    } = inputs;
    #[cfg(test)]
    crate::bake_counters::bump(|counts| counts.sh_analyses += 1);
    let mut warnings = Vec::new();

    // The three delta bakes meet at one owned compiler-only seam. Exact-zero
    // drop observes the dense bake output; valid-probe compaction then rewrites
    // id 41 to the id-34-valid local tiles before the payload cap is applied.
    let mut delta_sections = delta_sections::PostBakeDeltaSections::new(
        args.delta_section_config,
        delta_sh_volumes_section,
        entity_shadow_lights_section,
        direct_sh_delta_volumes_section,
        animated_direct_sh_delta_volumes_section,
    );
    delta_sections.mover_channel = provisional_mover_channel;
    #[cfg(test)]
    windows.mover_channel("id-57 section", delta_sections.mover_channel.as_ref());
    debug_assert_eq!(
        delta_sections.config, args.delta_section_config,
        "the post-bake delta handoff must retain the resolved compiler configuration"
    );
    delta_sections.apply_exact_zero_drop_policy(script_mutable_descriptor_slots)?;
    // The emitted-reconstruction diagnostic compares final compact bytes with
    // their post-drop dense source. Retain this measurement-only snapshot only
    // for an explicit coarsened analysis; normal and uniform-L0 bakes do not
    // pay the additional memory cost.
    let sh_analyze_dense_deltas = retain_sh_analyze_dense_deltas.then(|| {
        (
            delta_sections.indirect.clone(),
            delta_sections.direct.clone(),
            delta_sections.animated_direct.clone(),
        )
    });
    #[cfg(test)]
    if let Some((indirect, direct, animated)) = sh_analyze_dense_deltas.as_ref() {
        windows.delta("id-27 analysis clone", indirect.as_ref());
        windows.direct_delta("id-41 analysis clone", direct.as_ref());
        windows.animated_delta("id-45 analysis clone", animated.as_ref());
    }
    // Production id-41 coarsening classifies each 4×4×4 brick while payloads
    // are still dense, before the single valid-probe compaction. The map-level
    // opt-out is checked here, before classification, so its untouched all-L0
    // path remains byte-identical to the pre-activation uniform bake.
    run_sh_coarsening_if_enabled(sh_coarsening_enabled, || {
        apply_coarsen_classification(
            &settings.protect_aabbs,
            sh_analyze_base_indirect.as_ref(),
            sh_analyze_base_direct.as_ref(),
            &mut delta_sections,
            script_mutable_descriptor_slots,
            governor,
            &mut warnings,
        )
    })?;
    for warning in &warnings {
        log::warn!("{warning}");
    }

    // The base stored-density classifier consumes the same dense composed
    // receiver tiles as id 41, but it runs only after that classifier and its
    // runtime-safe envelope have finalized every delta level. Crucially this is
    // still before valid-probe compaction: DeltaView walks dense 64-probe
    // payloads here. The map opt-out is a hard all-L0 short-circuit even when a
    // measurement force flag is present.
    let protect_aabbs: &[[f32; 6]] = &settings.protect_aabbs;
    let mut density_params = sh_coarsen::CoarsenParams::default();
    density_params.rel_p95_max *= settings.density_fidelity;
    density_params.rel_max_max *= settings.density_fidelity;
    let all_deltas = delta_sections.refs();
    let density_classification = if !sh_coarsening_enabled {
        let levels = sh_density::uniform_l0_levels(sh_volume_section.grid_dimensions)
            .map_err(|error| anyhow::anyhow!("base SH uniform levels failed: {error}"))?;
        let scales = vec![0; levels.len()];
        sh_density::DensityClassification {
            levels,
            scales,
            ..Default::default()
        }
    } else if let Some(force_level) = args.sh_density_force_level {
        let validity: Vec<bool> = sh_volume_section
            .probes
            .iter()
            .map(|probe| probe.validity != 0)
            .collect();
        let mut levels = sh_density::force_levels(
            sh_volume_section.grid_dimensions,
            &validity,
            Some(force_level),
        )
        .map_err(|error| anyhow::anyhow!("base SH force-level selection failed: {error}"))?;
        let ceilings =
            sh_density::storage_level_ceilings(sh_volume_section.grid_dimensions, all_deltas)
                .map_err(|error| anyhow::anyhow!("base SH delta ceiling failed: {error}"))?;
        let delta_pins =
            sh_density::delta_pin_counts(&levels, sh_volume_section.grid_dimensions, all_deltas)
                .map_err(|error| {
                    anyhow::anyhow!("base SH delta pin attribution failed: {error}")
                })?;
        let protection_pins =
            sh_density::protection_pin_count(&levels, &sh_volume_section, protect_aabbs).map_err(
                |error| anyhow::anyhow!("base SH protection pin attribution failed: {error}"),
            )?;
        sh_density::apply_forced_level_constraints(
            &mut levels,
            &sh_volume_section,
            &ceilings,
            protect_aabbs,
        )
        .map_err(|error| anyhow::anyhow!("base SH forced-level constraints failed: {error}"))?;
        let forced_scale = args
            .sh_density_force_scale
            .filter(|_| !args.sh_analyze)
            .unwrap_or(0);
        let forced = sh_density::apply_forced_scale_constraints(
            &mut levels,
            &sh_volume_section,
            all_deltas,
            protect_aabbs,
            forced_scale,
        )
        .map_err(|error| anyhow::anyhow!("base SH forced-scale constraints failed: {error}"))?;
        sh_density::DensityClassification {
            levels,
            scales: forced.scales,
            delta_pins,
            protection_pins,
            hierarchy_blocks: forced.blocks,
        }
    } else {
        let mut classification = sh_density::classify_base_levels(
            &sh_volume_section,
            direct_sh_volume_section.as_ref(),
            all_deltas,
            protect_aabbs,
            &density_params,
            governor,
        )
        .map_err(|error| anyhow::anyhow!("base SH density classification failed: {error}"))?;
        // Phase-1 analysis owns the scale override when `--sh-analyze` is
        // present, preserving that mode's byte-for-byte output contract. The
        // same flag without analysis is the Phase-2 emitted R-FORCE path.
        if let Some(forced_scale) = args.sh_density_force_scale.filter(|_| !args.sh_analyze) {
            let forced = sh_density::apply_forced_scale_constraints(
                &mut classification.levels,
                &sh_volume_section,
                all_deltas,
                protect_aabbs,
                forced_scale,
            )
            .map_err(|error| anyhow::anyhow!("base SH forced-scale constraints failed: {error}"))?;
            classification.scales = forced.scales;
            classification.hierarchy_blocks = forced.blocks;
        }
        classification
    };
    delta_sections.apply_valid_probe_compaction(&sh_volume_section)?;
    #[cfg(test)]
    {
        windows.delta("id-27 section", delta_sections.indirect.as_ref());
        windows.direct_delta("id-41 section", delta_sections.direct.as_ref());
        windows.animated_delta("id-45 section", delta_sections.animated_direct.as_ref());
    }
    delta_sections.enforce_payload_cap()?;
    ensure_selection_covered(&delta_sections)?;
    let mover_placement_summary = finish_mover_channel(
        mover_direct_half,
        &mut delta_sections,
        #[cfg(test)]
        windows,
    )?;

    // Output-preserving SH coarsenability analysis (`--sh-analyze`). Runs AFTER
    // the delta sections are finalized — post EntityShadowLights static-light
    // selection AND post exact-zero-drop policy (and post payload-cap enforcement,
    // which either passed above or failed the build) — so both the delta byte
    // accounting and the composed-receiver error reflect the EMITTED delta set
    // rather than a pre-filter superset. The dense pre-BC6H base tiles were
    // captured earlier (before base compaction / BC6H re-encode) and are threaded
    // in unchanged. Measurement only — it reads the finalized owned sections,
    // never mutates, so the emitted `.prl` stays byte-identical to a run without
    // the flag.
    if args.sh_analyze {
        run_sh_analysis(
            args,
            protect_aabbs,
            &density_params,
            sh_analyze_base_indirect.as_ref(),
            sh_analyze_base_direct.as_ref(),
            &density_classification,
            sh_analyze_dense_deltas
                .as_ref()
                .map(|dense| sh_analyze::DenseDeltaSections {
                    indirect: dense.0.as_ref(),
                    direct: dense.1.as_ref(),
                    animated_direct: dense.2.as_ref(),
                }),
            delta_sections.indirect.as_ref(),
            delta_sections.direct.as_ref(),
            delta_sections.animated_direct.as_ref(),
            delta_sections.mover_channel.as_ref(),
        );
    }

    // P16/P17: only now that all delta levels are final do we stamp the one
    // shared base level map and pack id 34/id 35 from their dense RGBA16F
    // captures. Both sections therefore derive their slots and geometry from
    // exactly the same prefix scheme.
    let dense_indirect = sh_analyze_base_indirect
        .take()
        .expect("every v11 bake retains its dense RGBA16F indirect source");
    let (packed_sh_volume, sh_density_stats) = sh_density::pack_indirect_section_with_levels(
        dense_indirect,
        &density_classification.levels,
        &density_classification.scales,
    )
    .map_err(|error| anyhow::anyhow!("indirect SH stored-set packing failed: {error}"))?;
    sh_volume_section = sh_bake::encode_sh_volume_section_bc6h(
        &packed_sh_volume,
        args.uncompressed_irradiance,
        governor,
    );
    let packed_direct = sh_analyze_base_direct
        .take()
        .map(|raw_direct| {
            sh_density::pack_direct_section(raw_direct, &sh_volume_section)
                .map_err(|error| anyhow::anyhow!("direct SH stored-set packing failed: {error}"))
        })
        .transpose()?;
    direct_sh_volume_section = packed_direct.as_ref().map(|section| {
        direct_sh_bake::encode_direct_section_bc6h(
            section,
            lightmap_config.uncompressed_irradiance,
            governor,
        )
    });
    let indirect_section_bytes = sh_volume_section
        .try_byte_len()
        .map_err(|error| anyhow::anyhow!("OctahedralShVolume v11 serialization failed: {error}"))?;
    let direct_section_bytes = direct_sh_volume_section
        .as_ref()
        .map(|section| section.try_byte_len())
        .transpose()
        .map_err(|error| anyhow::anyhow!("DirectShVolume v4 serialization failed: {error}"))?;
    sh_density::log_density_summary(
        sh_density_stats,
        &density_classification,
        indirect_section_bytes,
        direct_section_bytes,
        sh_volume_section.irradiance_format,
    );
    if let Some(memo) = memo {
        memo.store(&AnalysisOutputRefs {
            indirect_deltas: delta_sections.indirect.as_ref(),
            entity_shadow_lights: delta_sections.entity_shadow_lights.as_ref(),
            direct_deltas: delta_sections.direct.as_ref(),
            animated_direct_deltas: delta_sections.animated_direct.as_ref(),
            packed_sh_volume: &packed_sh_volume,
            sh_volume: &sh_volume_section,
            packed_direct: packed_direct.as_ref(),
            direct_volume: direct_sh_volume_section.as_ref(),
            warnings: &warnings,
        });
    }

    let span = ShAnalysisSpan {
        delta_sections,
        sh_volume_section,
        direct_sh_volume_section,
        packed_sh_volume,
        packed_direct,
        mover_placement_summary,
    };
    Ok((span, timings))
}

#[cfg(test)]
mod tests;
