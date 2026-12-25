// SH base gate and stage: mover poses and both SH working-set gates, then id 34 and id 59 with the movers' bounce half.
// See: context/lib/build_pipeline.md §Compiler pipeline

use std::sync::Arc;

use postretro_level_format::sh_volume::OctahedralShVolumeSection;

use super::delta_plan::PlannedDeltaBakes;
use super::delta_working_set::DeltaWorkingSetProjection;
#[cfg(test)]
use super::window_ledger;
use super::{
    StageId, begin_stage, finish_stage, mover_bounce_stage, mover_fidelity_summary,
    sh_working_set_gates,
};
use crate::bake_control::BakeControl;
use crate::digest::LazyGeometryDigests;
use crate::governor::Governor;
use crate::light_namespaces::{AlphaLightsNs, AnimatedBakedLights, StaticBakedLights};
use crate::mover_light_gate::MoverPoses;
use crate::mover_probe_channel::{BounceBlocks, DepthReservation, PosedMovers};
use crate::reporter::{Reporter, Timings};
use crate::surface_classes::SurfaceClasses;
use crate::texel_footprint::EmbeddedEmitters;
use crate::{Args, cache, geometry, map_data, sh_bake, surface_radiance};

/// The entity-shadow selection's heap, by capacity.
fn planned_entity_shadow_bytes(
    selection: &Option<postretro_level_format::entity_shadow_lights::EntityShadowLightsSection>,
) -> u64 {
    selection.as_ref().map_or(0, |section| {
        (section.light_indices.capacity() * size_of::<u32>()) as u64
    })
}

/// What the SH base gate reads.
pub(super) struct ShBaseGateInputs<'a, 'l> {
    pub(super) args: &'a Args,
    pub(super) map_data: &'a map_data::MapData,
    pub(super) surface_classes: &'a SurfaceClasses,
    pub(super) geo_result: &'a geometry::GeometryResult,
    /// The build's probe grid.
    pub(super) probe_layout: &'a sh_bake::ProbeGridLayout,
    pub(super) sh_config: &'a sh_bake::ShConfig,
    pub(super) static_baked_lights: &'a StaticBakedLights<'l>,
    pub(super) animated_baked_lights: &'a AnimatedBakedLights<'l>,
    pub(super) planned_deltas: &'a PlannedDeltaBakes,
    /// The build cache, which the ray-record footprint is priced against.
    pub(super) stage_cache: &'a Option<cache::StageCache>,
    /// The SH-delta gate's projection, checked here beside the base's.
    pub(super) delta_working_set_projection: DeltaWorkingSetProjection,
}

/// What the SH base gate admits: the movers' poses and posed solids, the
/// mover channel's bounce plan, and the patch set the SH base bake shades.
pub(super) struct ShBaseGate {
    pub(super) mover_poses: MoverPoses,
    pub(super) posed_movers: PosedMovers,
    pub(super) probe_depth_tile_cap: u32,
    pub(super) bounce_plan: mover_bounce_stage::BounceHalfPlan,
    pub(super) sh_base_handoff: surface_radiance::ShBaseHandoff,
}

/// Resolve and place the movers' poses, plan the mover channel's bounce
/// half, then price the SH base stage and check both SH working-set gates,
/// before the material stage and any SH ray.
pub(super) fn gate_sh_base(inputs: ShBaseGateInputs<'_, '_>) -> anyhow::Result<ShBaseGate> {
    let ShBaseGateInputs {
        args,
        map_data,
        surface_classes,
        geo_result,
        probe_layout,
        sh_config,
        static_baked_lights,
        animated_baked_lights,
        planned_deltas,
        stage_cache,
        mut delta_working_set_projection,
    } = inputs;
    // The gate and the channel see the movers light sees: a posed solid zips
    // its mover's brushes with the pose's, so all of these read one list.
    let movers = surface_classes.light_blocking_movers(&map_data.kinematic_movers);
    // Mover poses depend on map data, its textures' classes and the probe
    // grid's layout, never on a ray. They resolve ahead of the SH gates and
    // every SH bake, so the probe channel's bakes, and the storage classifiers
    // its cells cap, all read one set.
    let mut mover_poses = crate::mover_light_gate::MoverPoses::resolve_blocking(
        &map_data.kinematic_movers,
        &movers,
        &map_data.kinematic_waypoints,
    );
    // An authored `light_poses` too large to place, or authored counts whose
    // poses together hold more than the working-set budget before the SH
    // base gate, fail by the movers' names before placement allocates for
    // them.
    mover_poses.admit_pose_counts(
        &movers,
        &geo_result.texture_names,
        args.working_set_max_bytes,
    )?;
    // The probe grid is laid out from geometry, the BSP and the spacing
    // alone, with no ray, so placement reads it ahead of the SH gates:
    // geometry knots sit where a mover's brushes start or stop enclosing a
    // near-field probe. The bounce half reads the same layout.
    mover_poses.place_poses(&movers, sh_config.probe_spacing, probe_layout)?;
    // Geometry poses first have a count here: every mover's placed poses,
    // automatic ones included, are admitted before each is posed as a solid
    // and a scene, by the movers' names.
    mover_poses.admit_placed_poses(
        &movers,
        &geo_result.texture_names,
        args.working_set_max_bytes,
    )?;
    // Every analysed mover posed at each of its poses, once: the bounce
    // half's scenes and the direct half's occluders share these solids.
    let posed_movers = crate::mover_probe_channel::PosedMovers::resolve(
        &mover_poses,
        &movers,
        &geo_result.texture_names,
    )?;
    // The probe channel's bounce half poses every analysed mover at each of
    // its poses, so the SH base gate prices its scenes, one mover's states
    // at a time, the blocks at the payload cap and the direct half's
    // entries before any SH ray.
    let probe_depth_tile_cap = args.probe_depth_tile_cap;
    let bounce_plan = {
        let direct_lights: Vec<&crate::map_data::MapLight> = static_baked_lights
            .entries()
            .iter()
            .map(|entry| entry.light)
            .chain(
                animated_baked_lights
                    .entries()
                    .iter()
                    .map(|entry| entry.light),
            )
            .collect();
        mover_bounce_stage::plan_bounce_half(mover_bounce_stage::BouncePlanInputs {
            poses: &mover_poses,
            posed: &posed_movers,
            movers: &movers,
            layout: probe_layout,
            probe_spacing: sh_config.probe_spacing,
            bounce_fill: map_data.bounce_fill,
            direct_lights: &direct_lights,
            uncompressed: args.uncompressed_irradiance,
            tile_cap: probe_depth_tile_cap,
            payload_cap: args.mover_payload_max_bytes,
            mode: args.bake_mode(),
        })?
    };
    // The build's one grid, which the SH bake and every later SH reader
    // read too.
    let valid_probes = probe_layout
        .validity
        .iter()
        .filter(|&&valid| valid != 0)
        .count() as u64;
    // The SH base gate prices the patch cache, the later bounces at the
    // map's `_bounce_fill` and the id-34 volume from the patch set, the
    // static lights' ranges and the probe grid's dimensions, and the mover
    // probe channel beside them. Its patch set and fill move whole into the
    // SH base bake.
    let (mut sh_base_handoff, mut sh_base_projection) = surface_radiance::plan_sh_base(
        geo_result,
        &static_baked_lights
            .entries()
            .iter()
            .map(|entry| entry.light)
            .collect::<Vec<_>>(),
        sh_bake::animation_table_bytes(animated_baked_lights, map_data.lights.len()),
        sh_config.probe_spacing,
        map_data.bounce_fill,
        args.working_set_max_bytes,
    )?;
    // The mover channel's direct half runs after the delta and direct-SH
    // stages, beside every SH section alive there: the dense deltas at the
    // SH-delta gate's bound, id 35 and its analysis clone from the probe
    // grid, and the entity-shadow selection.
    let direct_window = surface_radiance::DirectWindow {
        // Dense and compaction residency, and the analysis clone when kept:
        // the copy chain less its base-copy share, priced apart below.
        dense_delta_bytes: delta_working_set_projection
            .cumulative_dense_bytes
            .saturating_mul(delta_working_set_projection.copy_chain_factor - 1),
        direct_volume_bytes: if static_baked_lights.is_empty() {
            0
        } else {
            2 * sh_bake::sh_volume_bytes(sh_bake::probe_grid_dims(
                geo_result,
                sh_config.probe_spacing,
            ))
            .map_or(0, |bytes| bytes.section)
        },
        entity_shadow_bytes: planned_entity_shadow_bytes(&planned_deltas.entity_shadow_lights),
        delta_metadata_bytes: [
            &planned_deltas.indirect,
            &planned_deltas.direct,
            &planned_deltas.animated_direct,
        ]
        .into_iter()
        .map(|plan| plan.metadata_bytes())
        .sum::<u64>()
        .saturating_mul(delta_working_set_projection.copy_chain_factor - 1),
    };
    sh_base_projection.price_movers(&bounce_plan.cost, &direct_window)?;
    // The SH ray records are priced before any SH ray, against the cache
    // budget less every map's spared set: past that ceiling a bake that
    // misses the id-34 volume traces SH whole, keeps no record and warns by
    // name. A volume hit traces nothing and warns of nothing.
    if let Some(cache) = stage_cache.as_ref() {
        let footprint = cache.price_ray_records(
            args.cache_max_bytes,
            surface_radiance::ray_record_price(&sh_base_handoff, valid_probes),
        );
        sh_base_handoff.ray_records = footprint.verdict;
    }
    delta_working_set_projection.carry(sh_base_projection.carried_bytes(&bounce_plan.cost)?);
    sh_working_set_gates::admit_sh_working_sets(
        delta_working_set_projection,
        &sh_base_projection,
        args.verbose,
    )?;

    Ok(ShBaseGate {
        mover_poses,
        posed_movers,
        probe_depth_tile_cap,
        bounce_plan,
        sh_base_handoff,
    })
}

/// What the SH base stage reads.
pub(super) struct ShBaseStageInputs<'a, 'c> {
    pub(super) args: &'a Args,
    pub(super) reporter: &'a Arc<dyn Reporter>,
    pub(super) governor: &'a Arc<Governor>,
    pub(super) timings: &'a mut Timings,
    pub(super) sh_ctx: &'a sh_bake::ShBakeCtx<'c>,
    pub(super) sh_config: &'a sh_bake::ShConfig,
    /// The build's probe grid.
    pub(super) probe_layout: &'a sh_bake::ProbeGridLayout,
    pub(super) sh_base_handoff: surface_radiance::ShBaseHandoff,
    pub(super) bounce_embedded_emitters: &'a EmbeddedEmitters,
    pub(super) stage_cache: &'a Option<cache::StageCache>,
    /// The pre-atlas geometry's digests, held exactly when `stage_cache` is.
    pub(super) pre_atlas_geometry: Option<&'a LazyGeometryDigests<'a>>,
    pub(super) probe_depth_tile_cap: u32,
    pub(super) bounce_plan: mover_bounce_stage::BounceHalfPlan,
    #[cfg(test)]
    pub(super) posed_movers: &'a PosedMovers,
    pub(super) mover_poses: &'a MoverPoses,
    pub(super) alpha_lights_ns: &'a AlphaLightsNs<'c>,
    pub(super) raw_slot_for_map_light: &'a [u32],
}

/// What the SH base stage hands on: id 34 and id 59, the mover channel's
/// bounce blocks, depth reservation and summary lines, and id 34's dense
/// copy for the final pack and `--sh-analyze`.
pub(super) struct ShBaseStage {
    pub(super) sh_volume_section: OctahedralShVolumeSection,
    pub(super) probe_depth_tiles: sh_bake::ProbeDepthTiles,
    pub(super) mover_bounce_blocks: BounceBlocks,
    pub(super) mover_depth_reservation: DepthReservation,
    pub(super) mover_bounce_summary: Vec<String>,
    pub(super) sh_analyze_base_indirect: Option<OctahedralShVolumeSection>,
    /// Id 34's patch-direct layers and ray records against their
    /// baselines: the Build Summary's SH cost causes.
    pub(super) patch_direct: surface_radiance::PatchDirectLocality,
    pub(super) ray_records: surface_radiance::RayRecordLocality,
    /// What the mover channel's windows hold, for the test ledger.
    #[cfg(test)]
    pub(super) windows: window_ledger::Windows,
}

/// The SH bake stage: id 34 through the surface radiance cache, its depth
/// tiles, and the mover probe channel's bounce half.
pub(super) fn bake_sh_base_stage(inputs: ShBaseStageInputs<'_, '_>) -> anyhow::Result<ShBaseStage> {
    let ShBaseStageInputs {
        args,
        reporter,
        governor,
        timings,
        sh_ctx,
        sh_config,
        probe_layout,
        sh_base_handoff,
        bounce_embedded_emitters,
        stage_cache,
        pre_atlas_geometry,
        probe_depth_tile_cap,
        bounce_plan,
        #[cfg(test)]
        posed_movers,
        mover_poses,
        alpha_lights_ns,
        raw_slot_for_map_light,
    } = inputs;
    let stage_start = begin_stage(reporter.as_ref(), StageId::ShBake);
    let pre_atlas_geometry = pre_atlas_geometry
        .map(LazyGeometryDigests::get)
        .transpose()?;
    let sh_progress = super::stage_units::declare(reporter.as_ref(), StageId::ShBake);
    let sh_control = BakeControl::new(Arc::clone(governor), &sh_progress);
    // Warm and cold bake id 34 through one path: the whole volume gathers
    // from the surface radiance cache over the gate's patch set, so a warm
    // build ships the cold bytes. Warm builds cache the gathered volume as
    // one entry keyed on everything the gather reads; on a miss they read
    // and write each light's patch layer, so a light edit re-shades only its
    // layer and a `_bounce_fill` edit re-shades none. The patch cache is
    // freed inside the bake; only id 34 and the probe depth tiles (id 59),
    // binned from the same gather rays, leave the stage.
    let (
        surface_radiance::ShBase {
            section: mut sh_volume_section,
            depth_tiles: mut probe_depth_tiles,
        },
        mut mover_bounce,
    ) = surface_radiance::bake_sh_base_with_movers(
        sh_ctx,
        sh_config,
        probe_layout,
        sh_base_handoff,
        bounce_embedded_emitters,
        surface_radiance::ShBaseCache::of(stage_cache.as_ref(), pre_atlas_geometry),
        &sh_control,
        probe_depth_tile_cap,
        &bounce_plan.request,
    );
    // Every mover finished into its blocks inside the bake, judged against
    // the tile range before it skipped and the payload cap before its
    // blocks joined: a bake past either fails here by name.
    if let Some(refused) = mover_bounce.refused.take() {
        return Err(refused.into());
    }
    let mover_bounce_blocks = std::mem::take(&mut mover_bounce.blocks);
    let mover_skips = std::mem::take(&mut mover_bounce.skips);
    let mover_depth_reservation = mover_bounce_stage::finish_bounce_half(
        &mover_bounce_blocks,
        !bounce_plan.request.jobs.is_empty(),
        &sh_volume_section,
        &mut probe_depth_tiles,
        probe_depth_tile_cap,
    )?;
    // What the mover channel's windows hold, for the test ledger: the SH
    // delta and direct-SH stages, then the direct half.
    #[cfg(test)]
    let mut windows = window_ledger::Windows::default();
    #[cfg(test)]
    {
        windows.hold(
            "id-34 section",
            sh_bake::section_heap_bytes(&sh_volume_section),
        );
        windows.hold("probe depth tiles", probe_depth_tiles.heap_bytes());
        windows.hold("posed solids", posed_movers.heap_bytes());
    }
    let mut mover_bounce_summary: Vec<String> = (mover_bounce_blocks
        != crate::mover_probe_channel::BounceBlocks::default())
    .then(|| {
        mover_bounce_stage::summary_line(
            &mover_bounce_blocks,
            &mover_depth_reservation,
            args.mover_payload_max_bytes,
        )
    })
    .into_iter()
    .collect();
    let mover_knots: Vec<_> = mover_poses
        .analysed
        .iter()
        .map(|mover| (mover.mover_id, mover.knot_counts))
        .collect();
    mover_bounce_summary.extend(mover_fidelity_summary::fidelity_lines(
        args.bake_mode(),
        &mover_bounce.pose_bounces,
        &mover_knots,
        &mover_skips,
        mover_bounce.sh_base_bake_time,
    ));
    let patch_direct = std::mem::take(&mut mover_bounce.patch_direct);
    let ray_records = std::mem::take(&mut mover_bounce.ray_records);
    drop(mover_bounce);
    drop(bounce_plan);
    // SH bake stages use raw MapData source indices so bake-only animated
    // lights can own descriptors. Runtime map lights come from compact
    // AlphaLights (`_bake_only` and buried lights omitted), so remap the
    // lookup table exactly once at the PRL boundary.
    sh_volume_section.slot_for_map_light =
        alpha_lights_ns.compact_source_table(raw_slot_for_map_light);
    // The SH base bake reaches this packaging seam as a lossless RGBA16F
    // valid-probe-order intermediate; final v11 packing/BC6H encoding happens
    // only after the delta envelope and base-density classifier settle.
    let compact_atlas_bytes = sh_volume_section.compact_atlas.len();
    // Base stored-set packing now happens only after all delta classifiers have
    // finalized their cell levels. Retain this dense RGBA16F source for every
    // v11 bake — including `_sh_coarsen "0"` — so both the final pack and an
    // optional analysis have the same pre-BC6H tiles.
    let sh_analyze_base_indirect: Option<
        postretro_level_format::sh_volume::OctahedralShVolumeSection,
    > = Some(sh_volume_section.clone());
    #[cfg(test)]
    windows.hold(
        "id-34 analysis clone",
        sh_bake::section_heap_bytes(&sh_volume_section),
    );
    let total_probes = sh_volume_section.total_probes();
    let valid_probes = sh_volume_section
        .probes
        .iter()
        .filter(|probe| probe.validity != 0)
        .count();
    log::info!(
        "[Compiler] OctahedralShVolume compact atlas: {valid_probes}/{total_probes} valid probes, \
         dense RGBA16F source {compact_atlas_bytes} bytes",
    );
    finish_stage(
        timings,
        reporter.as_ref(),
        StageId::ShBake,
        stage_start,
        sh_volume_section.grid_dimensions != [0, 0, 0],
    );
    if args.verbose {
        sh_bake::log_stats(&sh_volume_section);
    }

    Ok(ShBaseStage {
        sh_volume_section,
        probe_depth_tiles,
        mover_bounce_blocks,
        mover_depth_reservation,
        mover_bounce_summary,
        sh_analyze_base_indirect,
        patch_direct,
        ray_records,
        #[cfg(test)]
        windows,
    })
}
