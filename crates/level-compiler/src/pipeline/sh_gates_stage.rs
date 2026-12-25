//! The SH gates span: the delta CSR plan, both SH working-set gates and the
//! static embedded-emitter classification, before any SH ray.
//! See: context/lib/build_pipeline.md §Compiler pipeline (working-set gate)

use std::sync::Arc;

use postretro_level_format::delta_sh_volumes::{PROBES_PER_CELL, delta_probe_f16_stride};
use postretro_level_format::entity_shadow_lights::EntityShadowLightsSection;
use postretro_level_format::octahedral::DEFAULT_IRRADIANCE_TILE_DIMENSION;

use super::delta_plan::{DeltaBakePlanInputs, DeltaCsrPlan, plan_delta_bakes};
use super::delta_working_set::{
    DeltaCsrProjectionInput, delta_working_set_copy_chain_factor, project_delta_working_set,
};
use super::{mover_bounce_stage, sh_base_stage};
use crate::bake_control::BakeControl;
use crate::bvh_build::BvhPrimitive;
use crate::delta_drop_policy::ScriptMutableDescriptorSlots;
use crate::governor::Governor;
use crate::light_namespaces::{AlphaLightsNs, AnimatedBakedLights, StaticBakedLights};
use crate::lightmap_bake::LightmapConfig;
use crate::mover_light_gate::MoverPoses;
use crate::mover_probe_channel::PosedMovers;
use crate::probe_grid::ProbeGrid;
use crate::reporter::{Timings, WallSpan};
use crate::surface_classes::SurfaceClasses;
use crate::texel_footprint::EmbeddedEmitters;
use crate::{Args, cache, direct_sh_bake, geometry, map_data, sh_bake, surface_radiance};

/// What the SH gates read.
pub(super) struct ShGatesInputs<'a, 'l> {
    pub(super) args: &'a Args,
    pub(super) map_data: &'a map_data::MapData,
    pub(super) surface_classes: &'a SurfaceClasses,
    pub(super) bvh: &'a bvh::bvh::Bvh<f32, 3>,
    pub(super) bvh_primitives: &'a [BvhPrimitive],
    pub(super) geo_result: &'a geometry::GeometryResult,
    /// The build's probe grid and affinity flood.
    pub(super) probe_grid: &'a ProbeGrid<'a>,
    pub(super) sh_config: &'a sh_bake::ShConfig,
    pub(super) lightmap_config: &'a LightmapConfig,
    pub(super) static_baked_lights: &'a StaticBakedLights<'l>,
    pub(super) animated_baked_lights: &'a AnimatedBakedLights<'l>,
    pub(super) alpha_lights_ns: &'a AlphaLightsNs<'l>,
    pub(super) script_mutable_descriptor_slots: &'a ScriptMutableDescriptorSlots,
    pub(super) retain_sh_analyze_dense_deltas: bool,
    pub(super) stage_cache: &'a Option<cache::StageCache>,
    pub(super) governor: &'a Arc<Governor>,
    pub(super) timings: &'a mut Timings,
}

/// The SH gates' Build Summary row: every gate's wall time after the
/// EntityShadowLights selection, which has its own row.
pub(super) const SH_GATES_ROW: &str = "SH Gates";

/// What the SH gates admit: the delta bakes' plans, the SH base gate's
/// handoff, and both embedded-emitter sets.
pub(super) struct ShGates {
    pub(super) mover_poses: MoverPoses,
    pub(super) posed_movers: PosedMovers,
    pub(super) probe_depth_tile_cap: u32,
    pub(super) bounce_plan: mover_bounce_stage::BounceHalfPlan,
    pub(super) sh_base_handoff: surface_radiance::ShBaseHandoff,
    pub(super) bounce_embedded_emitters: EmbeddedEmitters,
    pub(super) static_embedded_emitters: EmbeddedEmitters,
    pub(super) raw_entity_shadow_lights_section: Option<EntityShadowLightsSection>,
    pub(super) entity_shadow_lights_span: WallSpan,
    pub(super) indirect_plan: DeltaCsrPlan,
    pub(super) direct_plan: DeltaCsrPlan,
    pub(super) animated_direct_plan: DeltaCsrPlan,
}

/// Plan every delta CSR, check both SH working-set gates, then classify the
/// static embedded emitters.
pub(super) fn run_sh_gates(inputs: ShGatesInputs<'_, '_>) -> anyhow::Result<ShGates> {
    let ShGatesInputs {
        args,
        map_data,
        surface_classes,
        bvh,
        bvh_primitives,
        geo_result,
        probe_grid,
        sh_config,
        lightmap_config,
        static_baked_lights,
        animated_baked_lights,
        alpha_lights_ns,
        script_mutable_descriptor_slots,
        retain_sh_analyze_dense_deltas,
        stage_cache,
        governor,
        timings,
    } = inputs;
    // Plan and gate every delta CSR before the expensive base-SH ray bake.
    // A zero-byte budget is therefore a cheap real-map projection command that
    // still uses the exact membership, selection, and reach policies production
    // will materialize.
    let planned_deltas = plan_delta_bakes(DeltaBakePlanInputs {
        bvh,
        bvh_primitives,
        geometry: geo_result,
        flood: &probe_grid.flood,
        static_baked_lights,
        animated_baked_lights,
        alpha_lights: alpha_lights_ns,
        entity_shadow_params: map_data.entity_shadow_params,
        mutable_descriptors: script_mutable_descriptor_slots,
    });
    let subblock_f16_len = PROBES_PER_CELL
        .checked_mul(delta_probe_f16_stride(DEFAULT_IRRADIANCE_TILE_DIMENSION))
        .ok_or_else(|| anyhow::anyhow!("delta sub-block f16 length overflow"))?;
    let delta_working_set_projection = project_delta_working_set(
        [
            DeltaCsrProjectionInput {
                label: "DeltaShVolumes (id 27)",
                affinity_lights: planned_deltas.indirect.affinity_lights(),
                static_indices: None,
            },
            DeltaCsrProjectionInput {
                label: "DirectShDeltaVolumes (id 41)",
                affinity_lights: planned_deltas.direct.affinity_lights(),
                static_indices: Some(&planned_deltas.direct_static_indices),
            },
            DeltaCsrProjectionInput {
                label: "AnimatedDirectShDeltaVolumes (id 45)",
                affinity_lights: planned_deltas.animated_direct.affinity_lights(),
                static_indices: None,
            },
        ],
        subblock_f16_len,
        args.working_set_max_bytes,
        delta_working_set_copy_chain_factor(retain_sh_analyze_dense_deltas),
    )?;
    let sh_base_stage::ShBaseGate {
        mover_poses,
        posed_movers,
        probe_depth_tile_cap,
        bounce_plan,
        sh_base_handoff,
    } = sh_base_stage::gate_sh_base(sh_base_stage::ShBaseGateInputs {
        args,
        map_data,
        surface_classes,
        geo_result,
        probe_layout: &probe_grid.layout,
        sh_config,
        static_baked_lights,
        animated_baked_lights,
        planned_deltas: &planned_deltas,
        stage_cache,
        delta_working_set_projection,
    })?;

    // Static lights whose emitter sphere reaches into geometry, tested once
    // on the pre-cut geometry after both SH gates admit and before any
    // texture bake. The bounce family's set, for the SH base bake's patch
    // direct, tests every static light with a sphere, `sdf` included; the
    // probe-point set (direct SH, its deltas, billboard scatter) is filtered
    // from it, so no light is traced twice. The lightmap stage tests the
    // probe-point lights on the cut geometry and warns once for each light
    // either test flags; the `sdf` lights only the bounce set holds warn
    // here.
    log::info!(
        "[Compiler] Embedded-emitter classification: {} static lights, penumbra floor {}",
        static_baked_lights.len(),
        if lightmap_config.penumbra_floor {
            "on"
        } else {
            "off"
        },
    );
    // Not a stage: the classification advances no unit.
    let emitter_control = BakeControl::new(
        Arc::clone(governor),
        &crate::reporter::StageProgress::indeterminate(),
    );
    let emitter_scene = direct_sh_bake::EmitterScene {
        static_lights: static_baked_lights,
        bvh,
        primitives: bvh_primitives,
        geometry: geo_result,
    };
    let bounce_embedded_emitters = direct_sh_bake::bounce_embedded_emitters(
        &emitter_scene,
        lightmap_config.penumbra_floor,
        &emitter_control,
    );
    let static_embedded_emitters =
        direct_sh_bake::probe_point_emitters(&bounce_embedded_emitters, static_baked_lights);
    surface_radiance::warn_bounce_only_emitters(
        &bounce_embedded_emitters,
        &static_embedded_emitters,
        static_baked_lights,
        &map_data.light_source_labels,
    );

    let raw_entity_shadow_lights_section = planned_deltas.entity_shadow_lights;
    let entity_shadow_lights_span = planned_deltas.entity_shadow_lights_span;
    let indirect_plan = planned_deltas.indirect;
    let direct_plan = planned_deltas.direct;
    let animated_direct_plan = planned_deltas.animated_direct;
    // The selection runs first inside the plan, so the gates' row begins
    // where its row ends and the two never overlap.
    timings.row(SH_GATES_ROW, WallSpan::since(entity_shadow_lights_span.end));

    Ok(ShGates {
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
    })
}
