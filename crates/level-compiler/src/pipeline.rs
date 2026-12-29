//! Owns ordered level-compilation stage orchestration.
//! Governing contracts: `context/lib/build_pipeline.md`.

use std::sync::Arc;
use std::time::Instant;

use crate::bake_control::BakeControl;
use crate::digest::{Digested, GeometryState, LazyGeometryDigests};
use crate::governor::Governor;
use crate::reporter::{ProgressLedger, Reporter, Timings, UnitKind, WallSpan};
use crate::seam_sight::{self, SeamSightInputs};
use crate::seam_windows::{SeamWindowInputs, plan_seam_windows};
use crate::{Args, lightmap_config, resolve_data_script_source};

mod animated_atlas_stage;
mod atlas_stage;
mod billboard_scatter_stage;
mod cell_partition;
mod chunk_light_list_stage;
mod coverage_proof_stage;
mod delta_plan;
mod delta_working_set;
mod emissive_stage;
#[cfg(test)]
pub(crate) mod face_removal_seam;
mod finalized_publication;
mod fused_lighting_stage;
mod light_setup_stage;
mod lightmap_pool_gate;
pub(crate) mod lightmap_stage;
mod mover_bounce_stage;
mod mover_fidelity_summary;
mod mover_light_stage;
mod mover_probe_stage;
#[cfg(test)]
#[path = "pipeline/mover_window_tests.rs"]
mod mover_window_tests;
mod packing_stage;
mod partition_stage;
mod probe_grid_stage;
pub(crate) mod runtime_cells;
mod sdf_stage;
mod seam_light_stage;
mod sh_analysis_span;
mod sh_analysis_stage;
mod sh_base_stage;
mod sh_delta_stages;
mod sh_gates_stage;
mod sh_working_set_gates;
mod sky_stage;
mod stage_costs;
mod stage_registry;
mod stage_units;
mod stamp_encode_stage;
#[cfg(test)]
mod summary_rows_tests;
mod surface_class_stage;
mod texture_stage;
#[cfg(test)]
mod window_ledger;
mod world_stages;
use crate::{
    cache, chunk_light_list_bake, fog_cell_masks, map_data, pack, parse, reflection_probes, sh_bake,
};
use delta_working_set::retains_sh_analyze_dense_deltas;
use finalized_publication::{
    FinalizedClusterMetadataInputs, FinalizedPrlPackInputs, build_finalized_cluster_metadata,
};
pub(crate) use partition_stage::watertight_open_edge_provenance;
#[cfg(test)]
pub(crate) use sh_analysis_span::{SH_ANALYSIS_STAGE_ID, SH_ANALYSIS_STAGE_VERSION};
#[cfg(test)]
pub(crate) use sh_analysis_stage::log_direct_sh_delta_stats_for_test;
pub(crate) use stage_registry::ORDERED_STAGES;
#[cfg(test)]
use stage_registry::planned_stages_for;
pub use stage_registry::{StageDescriptor, StageId, planned_stages};

/// The build-start cache prune and use journal, before Parsing.
const CACHE_OPEN_ROW: &str = "Cache Open";

/// Encoding the runtime lights, their influence and tags, the map entities,
/// the fog volumes and the fog cell masks, after the lightmap.
const LIGHT_FOG_ENCODE_ROW: &str = "Light & Fog Encode";

/// The texel-step detector's sub-row, under the lightmap and weight-map
/// bakes: its time summed over workers, not wall time, so it can exceed its
/// parent's and takes no share of Total.
const TEXEL_STEPS_ROW: &str = "TexelSteps (CPU sum)";

fn begin_stage(reporter: &dyn Reporter, id: StageId) -> Instant {
    reporter.begin_stage(id);
    Instant::now()
}

fn finish_stage(
    timings: &mut Timings,
    reporter: &dyn Reporter,
    id: StageId,
    started: Instant,
    produced_output: bool,
) {
    timings.row(id.label(), WallSpan::since(started));
    if produced_output {
        reporter.finish_stage(id);
    } else {
        reporter.skip_stage(id);
    }
}

/// A map parsed once on the main thread so the TUI can derive its planned
/// content-dependent stage list before starting the bake worker.
pub(crate) struct PreparedMap {
    pub(crate) map_data: map_data::MapData,
    parsing_span: WallSpan,
}

pub(crate) fn prepare(args: &Args) -> anyhow::Result<PreparedMap> {
    let started = Instant::now();
    let map_data = parse::parse_map_file(&args.input, args.format)?;
    Ok(PreparedMap {
        map_data,
        parsing_span: WallSpan::since(started),
    })
}

/// Execute the compiler stages in their stable order and print the Build Summary.
pub(crate) fn run(
    args: &Args,
    stage_cache: Option<cache::StageCache>,
    started: Instant,
    reporter: Arc<dyn Reporter>,
    governor: Arc<Governor>,
) -> anyhow::Result<()> {
    let reporter = ProgressLedger::wrap(reporter);
    let stage_start = begin_stage(reporter.as_ref(), StageId::Parsing);
    let map_data = parse::parse_map_file(&args.input, args.format)?;
    let parsing_span = WallSpan::since(stage_start);
    run_after_parsing(
        args,
        stage_cache,
        started,
        reporter,
        governor,
        map_data,
        parsing_span,
    )
}

pub(crate) fn run_prepared(
    args: &Args,
    stage_cache: Option<cache::StageCache>,
    started: Instant,
    reporter: Arc<dyn Reporter>,
    governor: Arc<Governor>,
    prepared: PreparedMap,
) -> anyhow::Result<()> {
    let reporter = ProgressLedger::wrap(reporter);
    reporter.begin_stage(StageId::Parsing);
    run_after_parsing(
        args,
        stage_cache,
        started,
        reporter,
        governor,
        prepared.map_data,
        prepared.parsing_span,
    )
}

fn run_after_parsing(
    args: &Args,
    stage_cache: Option<cache::StageCache>,
    started: Instant,
    reporter: Arc<dyn Reporter>,
    governor: Arc<Governor>,
    mut map_data: map_data::MapData,
    parsing_span: WallSpan,
) -> anyhow::Result<()> {
    let mut timings = Timings::new();
    // A cache opened before this build's clock began is not this build's
    // work: a test can reuse one handle.
    if let Some((start, end)) = stage_cache.as_ref().and_then(|cache| cache.opened())
        && start >= started
    {
        timings.row(CACHE_OPEN_ROW, WallSpan { start, end });
    }
    timings.row(StageId::Parsing.label(), parsing_span);
    if let Some(dump) = &args.chart_dump {
        crate::chart_dump::prepare_dir(dump)?;
    }
    // DataScript runs after Partitioning (buried-light classification needs
    // the BSP), but a missing or unsupported script path needs no BSP, so it
    // still fails before any bake work.
    resolve_data_script_source(&args.input, map_data.data_script.as_deref())?;
    stage_units::whole_stage(reporter.as_ref(), StageId::Parsing, UnitKind::Fresh);
    reporter.finish_stage(StageId::Parsing);
    let sh_coarsening_enabled = !map_data.uniform_grid_optout;
    let retain_sh_analyze_dense_deltas =
        retains_sh_analyze_dense_deltas(args.sh_analyze, sh_coarsening_enabled);
    if !sh_coarsening_enabled {
        log::info!(
            "[sh-coarsen] disabled by worldspawn `_sh_coarsen \"0\"`; id 41 remains uniform L0"
        );
    }

    // Which brushes seal is a fact of their textures, so the tree waits on it.
    let surface_class_stage::ClassPass {
        materials_toml,
        texture_index,
        surface_classes,
        see_through_brushes,
    } = surface_class_stage::run_class_pass(args, &map_data, stage_cache.as_ref(), &mut timings);

    let runtime_cells::OccluderPartition {
        result,
        tier,
        full_exterior: full_exterior_leaves,
        full_tree_portal_count,
        void_reach: _,
        doors,
        seams: seam_brushes,
        split_hints,
        pitch_m,
    } = partition_stage::run_partitioning(
        &map_data,
        &see_through_brushes,
        &surface_classes,
        args,
        &reporter,
        &mut timings,
    )?;

    let (buried_lights, light_setup_span) =
        light_setup_stage::resolve_area_and_buried_lights(&mut map_data, &result, &texture_index)?;
    let light_setup_stage::DataScriptStage {
        data_script_section,
        membership_manifest,
    } = light_setup_stage::run_data_script(
        args,
        &mut map_data,
        &buried_lights,
        &reporter,
        &mut timings,
    )?;
    let light_setup_stage::LightNamespaces {
        static_baked_lights,
        animated_baked_lights,
        alpha_lights_ns,
        raw_slot_for_map_light,
        script_mutable_descriptor_slots,
    } = light_setup_stage::form_light_namespaces(
        &map_data,
        &buried_lights,
        membership_manifest.as_ref(),
        light_setup_span,
        &mut timings,
    )?;

    partition_stage::log_watertightness(&result.faces, &map_data, args.verbose, &mut timings);

    let (runtime, mut vis_result) = world_stages::run_visibility(
        world_stages::VisibilityInputs {
            tree: &result.tree,
            tier,
            full_exterior_leaves: &full_exterior_leaves,
            doors: &doors,
            seams: &seam_brushes,
            split_hints: &split_hints,
            pitch_m,
            full_tree_portal_count,
            verbose: args.verbose,
        },
        &reporter,
        &mut timings,
    )?;
    let world_stages::GeometryStage {
        mut geo_result,
        mut face_brushes,
        kinematic_geometry_section,
        trigger_volumes_section,
        assemblies_section,
    } = world_stages::run_geometry(
        &result.faces,
        &see_through_brushes,
        &surface_classes,
        &runtime,
        &map_data,
        &alpha_lights_ns,
        args.verbose,
        &reporter,
        &mut timings,
    );
    let mut level_skies = sky_stage::run_sky_stage(
        args,
        &geo_result,
        &surface_classes,
        stage_cache.as_ref(),
        &mut timings,
    );
    level_skies.flag_faces(
        &mut geo_result,
        &map_data.lights,
        &map_data.light_source_labels,
    );
    // Geometry state 0, pre-atlas, is final here. A keyed build digests it in
    // the row of its first reader: the navmesh, the SH base or the chunk list.
    let pre_atlas_geometry = stage_cache
        .as_ref()
        .map(|_| LazyGeometryDigests::new(&geo_result, GeometryState::PreAtlas));
    let world_stages::BvhStage {
        mut bvh,
        primitives: mut bvh_primitives,
        section: mut bvh_section,
        cell_draw_index: mut cell_draw_index_section,
    } = world_stages::run_bvh_build(
        &geo_result,
        &vis_result.leaves_section.leaves,
        args.verbose,
        &reporter,
        &mut timings,
    )?;
    let cell_visibility_section = world_stages::run_cell_visibility(
        &runtime,
        &stage_cache,
        &governor,
        &reporter,
        &mut timings,
    )?;

    let navmesh_section = world_stages::run_navmesh(
        &geo_result,
        pre_atlas_geometry.as_ref(),
        &map_data,
        &see_through_brushes,
        &stage_cache,
        &reporter,
        &mut timings,
    )?;

    let static_light_count = map_data
        .lights
        .iter()
        .enumerate()
        .filter(|(index, light)| !light.is_dynamic && !buried_lights.is_buried(*index))
        .count();
    let lightmap_config = lightmap_config(args, map_data.lightmap_density);
    let sh_config = sh_bake::ShConfig {
        probe_spacing: args.probe_spacing,
    };
    if let Err(msg) = sh_bake::validate_light_animations(&map_data.lights) {
        anyhow::bail!("light animation validation failed: {msg}");
    }

    // The probe grid and affinity flood every SH reader below shares, laid
    // out once.
    let probe_grid =
        probe_grid_stage::lay_out_probe_grid(&geo_result, &runtime, &sh_config, &mut timings);

    let sh_gates_stage::ShGates {
        mover_poses,
        posed_movers,
        probe_depth_tile_cap,
        bounce_plan,
        sh_base_handoff,
        bounce_embedded_emitters,
        static_embedded_emitters,
        raw_entity_shadow_lights_section,
        entity_shadow_lights_span,
        indirect_plan,
        direct_plan,
        animated_direct_plan,
    } = sh_gates_stage::run_sh_gates(sh_gates_stage::ShGatesInputs {
        args,
        map_data: &map_data,
        surface_classes: &surface_classes,
        bvh: &bvh,
        bvh_primitives: &bvh_primitives,
        geo_result: &geo_result,
        probe_grid: &probe_grid,
        sh_config: &sh_config,
        lightmap_config: &lightmap_config,
        static_baked_lights: &static_baked_lights,
        animated_baked_lights: &animated_baked_lights,
        alpha_lights_ns: &alpha_lights_ns,
        script_mutable_descriptor_slots: &script_mutable_descriptor_slots,
        retain_sh_analyze_dense_deltas,
        stage_cache: &stage_cache,
        governor: &governor,
        timings: &mut timings,
    })?;

    let texture_root = texture_stage::run_texture_validation(args, &reporter, &mut timings)?;
    let (prm_root, material_stage) = texture_stage::run_materials(
        args,
        &geo_result.texture_names.names,
        &texture_index,
        &surface_classes,
        materials_toml,
        &reporter,
        &mut timings,
    )?;
    // Built only once the material table exists, so no SH bake can see a
    // colour-blind context by accident.
    let sh_ctx = sh_bake::ShBakeCtx {
        bounce_materials: Some(&material_stage.bounce_materials),
        bvh: &bvh,
        primitives: &bvh_primitives,
        geometry: &geo_result,
        tree: &runtime.cells.tree,
        exterior_leaves: &runtime.cells.exterior_cells,
        static_lights: &static_baked_lights,
        animated_lights: &animated_baked_lights,
        total_light_count: map_data.lights.len(),
    };

    let sh_base_stage::ShBaseStage {
        sh_volume_section,
        probe_depth_tiles,
        mover_bounce_blocks,
        mover_depth_reservation,
        mover_bounce_summary,
        sh_analyze_base_indirect,
        patch_direct: sh_patch_direct,
        ray_records: sh_ray_records,
        #[cfg(test)]
        mut windows,
    } = sh_base_stage::bake_sh_base_stage(sh_base_stage::ShBaseStageInputs {
        args,
        reporter: &reporter,
        governor: &governor,
        timings: &mut timings,
        sh_ctx: &sh_ctx,
        sh_config: &sh_config,
        probe_layout: &probe_grid.layout,
        sh_base_handoff,
        bounce_embedded_emitters: &bounce_embedded_emitters,
        stage_cache: &stage_cache,
        pre_atlas_geometry: pre_atlas_geometry.as_ref(),
        probe_depth_tile_cap,
        bounce_plan,
        #[cfg(test)]
        posed_movers: &posed_movers,
        mover_poses: &mover_poses,
        alpha_lights_ns: &alpha_lights_ns,
        raw_slot_for_map_light: &raw_slot_for_map_light,
    })?;
    // Final sections pair with their digests where they become final. A
    // digest is taken when a stage key first reads it.
    let digested_depth_tiles = Digested::new(&probe_depth_tiles.section);

    let (brush_sources, mut cost_causes) = stage_costs::sh_base_causes(
        &stage_cache,
        &map_data,
        sh_patch_direct,
        sh_ray_records,
        &static_baked_lights,
        &geo_result,
        &face_brushes,
        &mut timings,
    );

    let sh_delta_stages::ShDeltaStages {
        delta_sh_volumes_section,
        direct_sh_volume_section,
        sh_analyze_base_direct,
        animated_embedded_emitters,
        animated_direct_sh_delta_volumes_section,
        entity_shadow_lights_section,
        direct_sh_delta_volumes_section,
        probe_point_counts,
    } = sh_delta_stages::run_sh_delta_stages(sh_delta_stages::ShDeltaStagesInputs {
        args,
        material_stage: &material_stage,
        bvh: &bvh,
        bvh_primitives: &bvh_primitives,
        geo_result: &geo_result,
        runtime: &runtime,
        probe_grid: &probe_grid,
        sh_ctx: &sh_ctx,
        sh_config: &sh_config,
        lightmap_config: &lightmap_config,
        static_baked_lights: &static_baked_lights,
        animated_baked_lights: &animated_baked_lights,
        alpha_lights_ns: &alpha_lights_ns,
        script_mutable_descriptor_slots: &script_mutable_descriptor_slots,
        static_embedded_emitters: &static_embedded_emitters,
        raw_entity_shadow_lights_section,
        entity_shadow_lights_span,
        indirect_plan: &indirect_plan,
        direct_plan: &direct_plan,
        animated_direct_plan: &animated_direct_plan,
        stage_cache: &stage_cache,
        governor: &governor,
        reporter: &reporter,
        timings: &mut timings,
        #[cfg(test)]
        windows: &mut windows,
    })?;

    let has_movers = !map_data.kinematic_movers.is_empty();
    let mover_probe_stage::MoverPoseLight {
        mover_direct_half,
        mover_mid_pose_only,
        provisional_mover_channel,
    } = mover_probe_stage::run_mover_pose_light(mover_probe_stage::MoverPoseLightInputs {
        args,
        map_data: &map_data,
        has_movers,
        posed_movers,
        mover_poses: &mover_poses,
        sh_ctx: &sh_ctx,
        probe_grid: &probe_grid,
        alpha_lights_ns: &alpha_lights_ns,
        animated_baked_lights: &animated_baked_lights,
        static_embedded_emitters: &static_embedded_emitters,
        animated_embedded_emitters: &animated_embedded_emitters,
        script_mutable_descriptor_slots: &script_mutable_descriptor_slots,
        mover_bounce_blocks,
        sh_volume_section: &sh_volume_section,
        stage_cache: &stage_cache,
        governor: &governor,
        reporter: &reporter,
        timings: &mut timings,
        #[cfg(test)]
        windows: &mut windows,
    })?;

    let mut seam_lights = seam_light_stage::find_seam_lights(seam_light_stage::SeamProbeInputs {
        map_data: &map_data,
        runtime: &runtime,
        leaves: &vis_result.leaves_section,
        movers: kinematic_geometry_section.as_ref(),
        sh_ctx: &sh_ctx,
        probe_layout: &probe_grid.layout,
        alpha_lights: &alpha_lights_ns,
        static_embedded: &static_embedded_emitters,
        animated_embedded: &animated_embedded_emitters,
        mutable_descriptors: &script_mutable_descriptor_slots,
        direct_half: mover_direct_half.as_ref(),
        governor: &governor,
        timings: &mut timings,
    })?;

    let sh_analysis_span::ShAnalysisSpan {
        delta_sections,
        sh_volume_section,
        direct_sh_volume_section,
        packed_sh_volume,
        packed_direct,
        mover_placement_summary,
    } = sh_analysis_span::run_sh_analysis_span(sh_analysis_span::ShAnalysisSpanInputs {
        args,
        map_data: &map_data,
        sh_coarsening_enabled,
        retain_sh_analyze_dense_deltas,
        lightmap_config: &lightmap_config,
        script_mutable_descriptor_slots: &script_mutable_descriptor_slots,
        governor: &governor,
        stage_cache: &stage_cache,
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
        timings: &mut timings,
        #[cfg(test)]
        windows,
    })?;
    let digested_delta_sh = Digested::new(&delta_sections.indirect);
    let digested_sh_volume = Digested::new(&packed_sh_volume);

    let (
        billboard_direct_scatter_volume_section,
        animated_billboard_direct_scatter_delta_volumes_section,
    ) = billboard_scatter_stage::run_billboard_scatter(
        billboard_scatter_stage::BillboardScatterInputs {
            args,
            sh_ctx: &sh_ctx,
            sh_config: &sh_config,
            runtime: &runtime,
            probe_grid: &probe_grid,
            animated_baked_lights: &animated_baked_lights,
            static_embedded_emitters: &static_embedded_emitters,
            animated_embedded_emitters: &animated_embedded_emitters,
            delta_sections: &delta_sections,
            probe_point_counts,
            stage_cache: &stage_cache,
            governor: &governor,
            reporter: &reporter,
            timings: &mut timings,
        },
    );

    let chunk_light_list_section = chunk_light_list_stage::run_chunk_light_list(
        &chunk_light_list_bake::ChunkLightListInputs {
            bvh: &bvh,
            primitives: &bvh_primitives,
            geometry: &geo_result,
            lights: &alpha_lights_ns,
            tree: &runtime.cells.tree,
            portals: &runtime.portals,
            exterior_leaves: &runtime.cells.exterior_cells,
        },
        &stage_cache,
        pre_atlas_geometry.as_ref(),
        &reporter,
        &mut timings,
    )?;

    let (mover_gate_lights, mover_light_probes) =
        mover_light_stage::run_probe_shadows(mover_light_stage::ProbeShadowsInputs {
            has_movers,
            mover_poses: &mover_poses,
            static_baked_lights: &static_baked_lights,
            animated_baked_lights: &animated_baked_lights,
            sh_ctx: &sh_ctx,
            probe_layout: &probe_grid.layout,
            stage_cache: &stage_cache,
            governor: &governor,
            reporter: &reporter,
            timings: &mut timings,
        });
    // The mover light gate was the probe grid's last reader.
    drop(probe_grid);

    let (mut fragment_centroids, centroids_span) =
        emissive_stage::fragment_centroids(&map_data, &geo_result);

    let atlas_stage::AtlasPreparation {
        prepared_atlas,
        cell_partition,
        pre_cut_geometry,
    } = atlas_stage::run_atlas_preparation(atlas_stage::AtlasPreparationInputs {
        args,
        map_data: &map_data,
        static_baked_lights: &static_baked_lights,
        animated_baked_lights: &animated_baked_lights,
        alpha_lights_ns: &alpha_lights_ns,
        lightmap_config: &lightmap_config,
        runtime: &runtime,
        mover_poses: &mover_poses,
        geo_result: &mut geo_result,
        face_brushes: &mut face_brushes,
        leaves_section: &mut vis_result.leaves_section,
        bvh: &mut bvh,
        bvh_primitives: &mut bvh_primitives,
        bvh_section: &mut bvh_section,
        cell_draw_index_section: &mut cell_draw_index_section,
        fragment_centroids: &mut fragment_centroids,
        governor: &governor,
        reporter: &reporter,
        timings: &mut timings,
    })?;
    // Geometry state 1, prepared, is final here. A keyed build digests it in
    // the row of the first key that reads it: the weight maps, or the SDF
    // when no face was cut. Its borrow holds the state until the SDF.
    let prepared_geometry = stage_cache
        .as_ref()
        .map(|_| LazyGeometryDigests::new(&geo_result, GeometryState::Prepared));
    let final_lightmap_density = lightmap_config.lightmap_density;
    let coverage_start = Instant::now();
    let coverage = coverage_proof_stage::run_coverage_proof(&geo_result, &face_brushes, &governor);
    coverage_proof_stage::warn_coverage_holes(
        &coverage,
        &map_data.brush_assembly,
        &map_data.assemblies,
    );
    timings.row(
        coverage_proof_stage::COVERAGE_PROOF_ROW,
        WallSpan::since(coverage_start),
    );

    let cell_residency_set_section = world_stages::run_cell_residency_set(
        &cell_partition,
        &runtime,
        &map_data,
        &stage_cache,
        &governor,
        &reporter,
        &mut timings,
    )?;

    let fused_lighting_stage::FusedLighting {
        lightmap_section,
        face_charts,
        face_placements,
        atlas_width,
        atlas_height,
        static_atlas_layer_count,
        lightmap_layout,
        shadowmask_atlas_section,
        cut_parents,
        mover_light,
    } = fused_lighting_stage::run_fused_lighting(fused_lighting_stage::FusedLightingInputs {
        args,
        map_data: &map_data,
        geo_result: &geo_result,
        face_brushes: &face_brushes,
        static_baked_lights: &static_baked_lights,
        alpha_lights_ns: &alpha_lights_ns,
        delta_sections: &delta_sections,
        static_embedded_emitters: &static_embedded_emitters,
        bvh: &bvh,
        bvh_primitives: &bvh_primitives,
        lightmap_config: &lightmap_config,
        prepared_atlas,
        tree: &result.tree,
        full_exterior_leaves: &full_exterior_leaves,
        coverage: &coverage,
        mover_poses: &mover_poses,
        seam_lights: &mut seam_lights,
        cell_residency_set_section: &cell_residency_set_section,
        static_light_count,
        final_lightmap_density,
        brush_sources: &brush_sources,
        cost_causes: &mut cost_causes,
        stage_cache: &stage_cache,
        governor: &governor,
        reporter: &reporter,
        timings: &mut timings,
    })?;

    let digested_lightmap = Digested::new(&lightmap_section);

    let encode_start = Instant::now();
    let alpha_lights_section = pack::encode_alpha_lights(&alpha_lights_ns, &runtime.cells.tree);
    let light_influence_section = pack::encode_light_influence(&alpha_lights_ns);
    let light_tags_section = pack::encode_light_tags(&alpha_lights_ns);
    let map_entities_section = pack::encode_map_entities(&map_data.map_entities);
    let fog_volumes_section =
        pack::encode_fog_volumes(&map_data.fog_volumes, map_data.fog_pixel_scale);
    let fog_cell_masks_section = fog_cell_masks::bake_fog_cell_masks(
        &runtime.cells.tree,
        &runtime.cells.hulls,
        &map_data.fog_volumes,
    );
    timings.row(LIGHT_FOG_ENCODE_ROW, WallSpan::since(encode_start));

    let animated_atlas_stage::AnimatedLighting {
        animated_light_chunks_section,
        animated_light_weight_maps_section,
        bvh_chunk_ranges,
        animated_face_blocks,
    } = animated_atlas_stage::run_animated_light_stages(
        animated_atlas_stage::AnimatedLightInputs {
            args,
            map_data: &map_data,
            geo_result: &geo_result,
            bvh: &bvh,
            bvh_primitives: &bvh_primitives,
            bvh_section: &bvh_section,
            animated_baked_lights: &animated_baked_lights,
            animated_embedded_emitters: &animated_embedded_emitters,
            lightmap_section: &lightmap_section,
            face_charts: &face_charts,
            face_placements: &face_placements,
            lightmap_layout: &lightmap_layout,
            atlas_width,
            atlas_height,
            static_atlas_layer_count,
            cut_parents: &cut_parents,
            lightmap_config: &lightmap_config,
            final_lightmap_density,
            stage_cache: &stage_cache,
            prepared_geometry: prepared_geometry.as_ref(),
            governor: &governor,
            reporter: &reporter,
            timings: &mut timings,
        },
    )?;

    let digested_chunks = Digested::new(&animated_light_chunks_section);
    let digested_weight_maps = Digested::new(&animated_light_weight_maps_section);

    let mover_light_summary =
        mover_light_stage::run_animated_shadows(mover_light_stage::AnimatedShadowsInputs {
            has_movers,
            map_data: &map_data,
            mover_poses: &mover_poses,
            mover_gate_lights: &mover_gate_lights,
            mover_light,
            mover_light_probes,
            mover_mid_pose_only: &mover_mid_pose_only,
            animated: mover_light_stage::AnimatedInputs {
                lights: &animated_baked_lights,
                chunks: &digested_chunks,
                weight_maps: &digested_weight_maps,
                face_charts: &face_charts,
                placements: &face_placements,
                atlas_width,
                atlas_height,
                layout: &lightmap_layout,
            },
            stage_cache: &stage_cache,
            governor: &governor,
            reporter: &reporter,
            timings: &mut timings,
        })?;

    let sdf_atlas_section = sdf_stage::run_sdf_atlas(sdf_stage::SdfStageInputs {
        args,
        map_data: &map_data,
        pre_cut_geometry,
        geo_result: &geo_result,
        prepared_geometry: prepared_geometry.as_ref(),
        tree: &result.tree,
        stage_cache: &stage_cache,
        reporter: &reporter,
        timings: &mut timings,
    })?;

    // Geometry state 2, stamped, is final after this; the reflection-probe
    // key digests it in its own row, when the map places a probe.
    let stamp_encode_stage::VolumeSections {
        push_forces: push_forces_section,
        environment_volumes: environment_volumes_section,
    } = stamp_encode_stage::stamp_and_encode(
        &mut geo_result,
        animated_face_blocks.as_ref(),
        &map_data,
        &see_through_brushes,
        &mut timings,
    );
    let digested_environment_volumes = Digested::new(&environment_volumes_section);

    let texture_stage::TextureTail {
        emissive_textures,
        has_emissive_map,
        name_to_key,
    } = texture_stage::run_texture_mips(texture_stage::TextureMipsInputs {
        args,
        texture_names: &geo_result.texture_names.names,
        map_entities: &map_data.map_entities,
        texture_root: &texture_root,
        textures: &texture_index,
        classes: &surface_classes,
        prm_root: &prm_root,
        material_stage,
        reporter: &reporter,
        timings: &mut timings,
    })?;

    // TextureNames is complete here: fluid-only names are appended, and a
    // name no brush side wears is opaque.
    let mut surface_class_section = surface_classes.section(&geo_result.texture_names.names);
    let sky_lines = level_skies.lines().to_vec();
    let sky_section =
        level_skies.settle(&geo_result.texture_names.names, &mut surface_class_section);

    let (emissive_section, area_glow_section) =
        emissive_stage::resolve_membership(emissive_stage::MembershipInputs {
            map_data: &map_data,
            geo_result: &geo_result,
            face_brushes: &face_brushes,
            fragment_centroids: &fragment_centroids,
            centroids_span,
            emissive_textures,
            has_emissive_map: &has_emissive_map,
            raw_slot_for_map_light: &raw_slot_for_map_light,
            timings: &mut timings,
        })?;

    // Reflection probes read the encoded id 52 and id 22, the packed base SH,
    // ids 25 and 27 as they ship (culled, repacked, dropped and compacted),
    // id 45's descriptor table (checked for identity), the runtime lights
    // (id 18) and their chunk windows (id 23), and the baked `.prm`
    // sidecars, with the BVH still in scope; the full BSP and its exterior
    // leaves drop capture points in solid or outside the hull. The per-cell
    // fit reads id 51, the runtime cells and the partition's pins; id 49 is
    // built after, so the pins come from the partition plan.
    let stage_start = begin_stage(reporter.as_ref(), StageId::ReflectionProbes);
    let reflection_progress = stage_units::declare(reporter.as_ref(), StageId::ReflectionProbes);
    let reflection_control = BakeControl::new(Arc::clone(&governor), &reflection_progress);
    let reflection_probes = reflection_probes::bake_or_load_reflection_probes(
        &reflection_probes::ReflectionProbeInputs {
            bvh: &bvh,
            primitives: &bvh_primitives,
            geometry: &geo_result,
            geometry_digests: None,
            environment_volumes: &digested_environment_volumes,
            reflection_volumes: &map_data.reflection_volumes,
            brush_volumes: &map_data.brush_volumes,
            face_brushes: &face_brushes,
            see_through_brushes: &see_through_brushes,
            capture_override: &map_data.brush_capture_override,
            tree: &result.tree,
            exterior_leaves: &full_exterior_leaves,
            lightmap: &digested_lightmap,
            sh_volume: &digested_sh_volume,
            depth_tiles: &digested_depth_tiles,
            delta_sh: &digested_delta_sh,
            animated_weight_maps: &digested_weight_maps,
            animated_direct_sh: delta_sections.animated_direct.as_ref(),
            alpha_lights: &alpha_lights_section,
            chunk_light_list: &chunk_light_list_section,
            texture_keys: &name_to_key,
            surface_classes: &surface_class_section,
            emissive_textures: &emissive_section.textures,
            emissive_volumes: &emissive_section.volumes,
            area_glow: area_glow_section.as_ref(),
            prm_root: &prm_root,
            glossy_reflections: args.glossy_reflections,
            probe_cap: args.reflection_probe_cap,
            fit: reflection_probes::ProbeFitInputs {
                residency: cell_residency_set_section.as_ref(),
                cells: &cell_partition.cells,
                partition: &cell_partition.partition,
                pinned_cell_ids: &cell_partition.streaming_hints.pinned_cell_ids,
                reflection_distance: args.reflection_distance,
                ceilings: args.reflection_probe_ceilings,
            },
            tile: args.reflection_probe_tile,
        },
        stage_cache.as_ref(),
        &reflection_control,
    )?;
    #[cfg(test)]
    reflection_probes::tap_section(reflection_probes.section.as_ref());
    #[cfg(test)]
    reflection_probes::file_fit_census_world(reflection_probes::CensusWorld {
        residency: cell_residency_set_section.as_ref(),
        cells: &cell_partition.cells,
        pinned_cell_ids: &cell_partition.streaming_hints.pinned_cell_ids,
        partition: &cell_partition.partition,
        geometry: &geo_result,
        environment: &environment_volumes_section,
    })?;
    finish_stage(
        &mut timings,
        reporter.as_ref(),
        StageId::ReflectionProbes,
        stage_start,
        reflection_probes.section.is_some(),
    );
    // Summed over workers, so they can exceed the stage's own row; listed
    // only when the stage captured.
    let phases = reflection_probes.phase_times;
    if phases != reflection_probes::CapturePhaseTimes::default() {
        let label = StageId::ReflectionProbes.label();
        timings.sub_row(label, "Capture", phases.capture);
        timings.sub_row(label, "Judge", phases.judge);
        timings.sub_row(label, "Re-shade", phases.reshade);
        timings.sub_row(label, "Prefilter", phases.prefilter);
        timings.sub_row(label, "Encode", phases.encode);
    }

    let stage_start = begin_stage(reporter.as_ref(), StageId::ClusterDirectory);
    let seam_windows = plan_seam_windows(SeamWindowInputs {
        seams: &map_data.seams,
        authored: &map_data.seam_prefetch_regions,
        cells: &cell_partition.cells,
        portals: &cell_partition.portals,
        hulls: &runtime.cells.hulls,
    })?;
    let seam_sight = SeamSightInputs {
        seams: &map_data.seams,
        windows: &seam_windows,
        cells: &cell_partition.cells,
        portals: &cell_partition.portals,
        tree: &runtime.cells.tree,
        movers: kinematic_geometry_section.as_ref(),
    };
    seam_sight::warn(&seam_sight::check(&seam_sight)?, &seam_sight, args.format);
    seam_light_stage::warn(
        seam_lights,
        &seam_light_stage::SeamWarningInputs {
            map_data: &map_data,
            static_lights: &static_baked_lights,
            animated_lights: &animated_baked_lights,
            animated_chunks: animated_light_chunks_section.as_ref(),
            animated_weights: animated_light_weight_maps_section.as_ref(),
            charts: &face_charts,
            bvh: &bvh,
            primitives: &bvh_primitives,
            geometry: &geo_result,
            governor: &governor,
        },
    );
    let finalized_cluster_metadata =
        build_finalized_cluster_metadata(FinalizedClusterMetadataInputs {
            partition: cell_partition,
            tree: &runtime.cells.tree,
            bvh: &bvh_section,
            bvh_chunk_ranges: &bvh_chunk_ranges,
            packed_sh_volume: &packed_sh_volume,
            packed_direct: packed_direct.as_ref(),
            sh_volume: &sh_volume_section,
            direct_sh_volume: direct_sh_volume_section.as_ref(),
            delta_sh_volumes: delta_sections.indirect.as_ref(),
            entity_shadow_lights: delta_sections.entity_shadow_lights.as_ref(),
            direct_sh_delta_volumes: delta_sections.direct.as_ref(),
            animated_direct_sh_delta_volumes: delta_sections.animated_direct.as_ref(),
            billboard_direct_scatter_volume: billboard_direct_scatter_volume_section.as_ref(),
            animated_billboard_direct_scatter_delta_volumes:
                animated_billboard_direct_scatter_delta_volumes_section.as_ref(),
            mover_probe_channel: delta_sections.mover_channel.as_ref(),
        })?;
    stage_units::whole_stage(
        reporter.as_ref(),
        StageId::ClusterDirectory,
        UnitKind::Fresh,
    );
    finish_stage(
        &mut timings,
        reporter.as_ref(),
        StageId::ClusterDirectory,
        stage_start,
        true,
    );

    let content_root = crate::content_root_for_map(&args.input);
    let pack = FinalizedPrlPackInputs {
        output: &args.output,
        geo_result: &geo_result,
        texture_cache_keys: &name_to_key,
        leaves: &vis_result.leaves_section,
        tree: &runtime.cells.tree,
        exterior_leaves: &runtime.cells.exterior_cells,
        bvh: &bvh_section,
        bvh_chunk_ranges: &bvh_chunk_ranges,
        alpha_lights: &alpha_lights_section,
        light_influence: &light_influence_section,
        sh_volume: &sh_volume_section,
        probe_depth_tiles: &probe_depth_tiles.section,
        direct_sh_volume: direct_sh_volume_section.as_ref(),
        entity_shadow_lights: delta_sections.entity_shadow_lights.as_ref(),
        direct_sh_delta_volumes: delta_sections.direct.as_ref(),
        shadowmask_atlas: shadowmask_atlas_section.as_ref(),
        lightmap: &lightmap_section,
        chunk_light_list: &chunk_light_list_section,
        animated_light_chunks: animated_light_chunks_section.as_ref(),
        animated_light_weight_maps: animated_light_weight_maps_section.as_ref(),
        light_tags: light_tags_section.as_ref(),
        delta_sh_volumes: delta_sections.indirect.as_ref(),
        data_script: data_script_section.as_ref(),
        map_entities: map_entities_section.as_ref(),
        fog_volumes: &fog_volumes_section,
        fog_cell_masks: fog_cell_masks_section.as_ref(),
        emissive: &emissive_section,
        area_glow: area_glow_section.as_ref(),
        surface_classes: &surface_class_section,
        sky: sky_section,
        sdf_atlas: sdf_atlas_section.as_ref(),
        navmesh: navmesh_section.as_ref(),
        kinematic_geometry: kinematic_geometry_section.as_ref(),
        trigger_volumes: trigger_volumes_section.as_ref(),
        environment_volumes: &environment_volumes_section,
        teleporters: &map_data.teleporters,
        ghost_links: &map_data.ghost_links,
        seams: &map_data.seams,
        seam_windows: &seam_windows,
        blocking_volumes: &map_data.blocking_volumes,
        assemblies: assemblies_section.as_ref(),
        mover_probe_channel: delta_sections.mover_channel.as_ref(),
        push_forces: push_forces_section.as_ref(),
        reflection_probes: reflection_probes.section.as_ref(),
        cell_draw_index: cell_draw_index_section.as_ref(),
        cell_visibility: Some(&cell_visibility_section),
        cell_residency_set: cell_residency_set_section.as_ref(),
        section_codec: args.section_codec,
        animated_direct_sh_delta_volumes: delta_sections.animated_direct.as_ref(),
        billboard_direct_scatter_volume: billboard_direct_scatter_volume_section.as_ref(),
        animated_billboard_direct_scatter_delta_volumes:
            animated_billboard_direct_scatter_delta_volumes_section.as_ref(),
        whole_load_sh: args.whole_load_sh,
        asset_roots: pack::LevelAssetRoots {
            materials: &prm_root,
            content: &content_root,
        },
        metadata: finalized_cluster_metadata,
        work: pack::PackWork {
            cache: stage_cache.as_ref(),
            governor: &governor,
        },
    };
    packing_stage::pack_and_summarize(packing_stage::PackingInputs {
        args,
        started,
        pack,
        stage_cache: &stage_cache,
        brush_sources: &brush_sources,
        surface_classes: &surface_classes,
        sky_lines,
        mover_light_summary: &mover_light_summary,
        probe_depth_tiles: &probe_depth_tiles,
        mover_depth_reservation: &mover_depth_reservation,
        mover_bounce_summary,
        mover_placement_summary,
        cost_causes,
        timings,
        reporter: &reporter,
    })
}

#[cfg(test)]
mod tests;
