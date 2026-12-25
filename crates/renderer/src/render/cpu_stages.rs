// The renderer's CPU stage set: SH drain, per-pass recording, submit, debug UI.
// See: context/lib/rendering_pipeline.md §12

use postretro_stage_timing::{StageKind, StageSet};

/// CPU spent by the renderer on a frame. Roots sit under the binary's render
/// stage; `render_record` holds one substage per pass. Surface acquire is not a
/// stage here: the binary counts it as wait.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenderStage {
    /// Loader→renderer SH residency admission. Its drains run before the frame
    /// entry, which folds their time in as it begins.
    ShDrain,
    /// Every scene, overlay, UI and resolve pass the frame records.
    Record,
    /// Mesh-frame planning and the selected-static promotion gate.
    MeshPlan,
    /// Dynamic light slot assignment and shadow debug.
    LightSlots,
    /// Streamed SH compose preparation and pre-scene compute (cull,
    /// animated lightmap, SH and direct SH compose).
    PreScene,
    /// Streamed SH compose planning for this frame's sample regions.
    ShComposePrep,
    /// Candidate gather and BVH cull dispatch, diagnostics included.
    Cull,
    /// CPU leaf walks that only feed the dev-tools cull diagnostics
    /// (submitted-leaf counts, tree-walk estimate), not the GPU cull itself.
    /// Absent without `dev-tools`.
    CullDiagnostics,
    AnimatedLightmapCompose,
    /// Indirect SH compose dispatch.
    ShCompose,
    /// Direct SH and billboard-scatter compose dispatch.
    DirectShCompose,
    /// Skinned-mesh pose sampling and palette/instance upload.
    MeshUpload,
    /// CPU inside `sample_instance`, summed over every resampled instance.
    MeshPoseSampling,
    /// Resampled instances this frame.
    MeshPoseSamples,
    /// Spot and cube shadow depth.
    ShadowDepth,
    /// CPU BVH walks that find each shadow region's world reach.
    ShadowReach,
    /// Depth pre-pass and SDF shadow.
    DepthSdf,
    /// The live-lighting sums dispatch (`rendering_pipeline.md` §7.3a).
    /// Absent on a frame that draws no probe term.
    ReflectionProbeSums,
    Forward,
    KinematicBrush,
    SkinnedMesh,
    /// The glossy overlay (`rendering_pipeline.md` §7.3a Glossy world
    /// faces): its coplanar-mover guard, the floor layer's chain and march,
    /// and its own pass. Absent on a frame that records no overlay.
    GlossyOverlay,
    /// The coplanar-mover guard. Absent on a frame with no mover draw.
    GlossyMoverGuard,
    /// The floor layer's scene-colour chain. Absent on a frame that runs no
    /// floor layer.
    GlossySceneColourChain,
    /// The floor layer's march. Absent on a frame that runs no floor layer.
    GlossyFloorMarch,
    /// Unlit translucent ghost draws (`rendering_pipeline.md` §7.9): the
    /// ghost depth seed, then one sorted ghost pass (skinned and mover
    /// ghosts, each a depth-only draw then its colour draw), then the
    /// billboard ghost pass.
    GhostMesh,
    /// The planar water mirror (`rendering_pipeline.md` §7.3a): its CPU world
    /// cull and every mirror and resolve pass it records. Absent on a frame
    /// that records no planar pass.
    PlanarReflection,
    /// Ordering the glass faces and fluid planes in view, before the pass that
    /// draws them. Absent on a level with neither.
    SeeThroughSort,
    /// The pass that draws them, and the reflection work its fluid reads.
    /// Absent on a frame with none in view.
    FluidSurface,
    Smoke,
    Fog,
    Bloom,
    /// Wireframe overlay and debug lines.
    Overlay,
    Viewmodel,
    Ui,
    /// UI text spans whose glyphon prepare ran this frame. Present at zero on a
    /// UI frame that prepared nothing.
    UiTextSpansPrepared,
    /// Scene-color resolve into the swapchain and the timing-query resolve.
    Resolve,
    /// Queue submit and readback bookkeeping.
    Submit,
    /// The egui overlay's separate submit (`dev-tools`).
    DebugUi,
}

impl StageSet for RenderStage {
    const ALL: &'static [Self] = &[
        Self::ShDrain,
        Self::Record,
        Self::MeshPlan,
        Self::LightSlots,
        Self::PreScene,
        Self::ShComposePrep,
        Self::Cull,
        Self::CullDiagnostics,
        Self::AnimatedLightmapCompose,
        Self::ShCompose,
        Self::DirectShCompose,
        Self::MeshUpload,
        Self::MeshPoseSampling,
        Self::MeshPoseSamples,
        Self::ShadowDepth,
        Self::ShadowReach,
        Self::DepthSdf,
        Self::ReflectionProbeSums,
        Self::Forward,
        Self::KinematicBrush,
        Self::SkinnedMesh,
        Self::GlossyOverlay,
        Self::GlossyMoverGuard,
        Self::GlossySceneColourChain,
        Self::GlossyFloorMarch,
        Self::GhostMesh,
        Self::PlanarReflection,
        Self::SeeThroughSort,
        Self::FluidSurface,
        Self::Smoke,
        Self::Fog,
        Self::Bloom,
        Self::Overlay,
        Self::Viewmodel,
        Self::Ui,
        Self::UiTextSpansPrepared,
        Self::Resolve,
        Self::Submit,
        Self::DebugUi,
    ];

    fn index(self) -> usize {
        self as usize
    }

    fn label(self) -> &'static str {
        match self {
            Self::ShDrain => "render_sh_drain",
            Self::Record => "render_record",
            Self::MeshPlan => "rec_mesh_plan",
            Self::LightSlots => "rec_light_slots",
            Self::PreScene => "rec_pre_scene",
            Self::ShComposePrep => "rec_sh_compose_prep",
            Self::Cull => "rec_cull",
            Self::CullDiagnostics => "rec_cull_diagnostics",
            Self::AnimatedLightmapCompose => "rec_animated_lm",
            Self::ShCompose => "rec_sh_compose",
            Self::DirectShCompose => "rec_direct_sh",
            Self::MeshUpload => "rec_mesh_upload",
            Self::MeshPoseSampling => "mesh_pose_sampling",
            Self::MeshPoseSamples => "mesh_pose_samples",
            Self::ShadowDepth => "rec_shadow_depth",
            Self::ShadowReach => "rec_shadow_reach",
            Self::DepthSdf => "rec_depth_sdf",
            Self::ReflectionProbeSums => "rec_reflection_probe_sums",
            Self::Forward => "rec_forward",
            Self::KinematicBrush => "rec_kinematic_brush",
            Self::SkinnedMesh => "rec_skinned_mesh",
            Self::GlossyOverlay => "rec_glossy_overlay",
            Self::GlossyMoverGuard => "rec_glossy_mover_guard",
            Self::GlossySceneColourChain => "rec_glossy_scene_colour_chain",
            Self::GlossyFloorMarch => "rec_glossy_floor_march",
            Self::GhostMesh => "rec_ghost_mesh",
            Self::PlanarReflection => "rec_planar",
            Self::SeeThroughSort => "rec_see_through_sort",
            Self::FluidSurface => "rec_fluid_surface",
            Self::Smoke => "rec_smoke",
            Self::Fog => "rec_fog",
            Self::Bloom => "rec_bloom",
            Self::Overlay => "rec_overlay",
            Self::Viewmodel => "rec_viewmodel",
            Self::Ui => "rec_ui",
            Self::UiTextSpansPrepared => "ui_text_spans_prepared",
            Self::Resolve => "rec_resolve",
            Self::Submit => "render_submit",
            Self::DebugUi => "render_debug_ui",
        }
    }

    fn parent(self) -> Option<Self> {
        match self {
            Self::ShDrain | Self::Record | Self::Submit | Self::DebugUi => None,
            Self::MeshPoseSampling => Some(Self::MeshUpload),
            Self::MeshPoseSamples => Some(Self::MeshPoseSampling),
            Self::ShComposePrep
            | Self::Cull
            | Self::AnimatedLightmapCompose
            | Self::ShCompose
            | Self::DirectShCompose => Some(Self::PreScene),
            Self::CullDiagnostics => Some(Self::Cull),
            Self::ShadowReach => Some(Self::ShadowDepth),
            Self::GlossyMoverGuard | Self::GlossySceneColourChain | Self::GlossyFloorMarch => {
                Some(Self::GlossyOverlay)
            }
            Self::UiTextSpansPrepared => Some(Self::Ui),
            _ => Some(Self::Record),
        }
    }

    fn kind(self) -> StageKind {
        match self {
            Self::MeshPoseSamples | Self::UiTextSpansPrepared => StageKind::Count,
            _ => StageKind::Time,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mesh_pose_sampling_nests_under_render_recording() {
        assert_eq!(
            RenderStage::MeshPoseSampling.parent(),
            Some(RenderStage::MeshUpload)
        );
        assert_eq!(RenderStage::MeshUpload.parent(), Some(RenderStage::Record));
        assert_eq!(RenderStage::Record.parent(), None);
    }

    #[test]
    fn ui_text_spans_prepared_counts_under_the_ui_stage() {
        let stage = RenderStage::UiTextSpansPrepared;
        assert_eq!(stage.parent(), Some(RenderStage::Ui));
        assert_eq!(stage.kind(), StageKind::Count);
        assert_eq!(stage.label(), "ui_text_spans_prepared");
        assert_eq!(RenderStage::Ui.label(), "rec_ui");
    }

    #[test]
    fn mesh_pose_sampling_no_longer_reads_the_gpu_timing_gate() {
        let sources = [
            include_str!("mesh_pass.rs"),
            include_str!("mesh_pass/frame_upload.rs"),
            include_str!("mesh_pass/lighting.rs"),
            include_str!("mesh_pass/models.rs"),
            include_str!("mesh_pass/pipeline.rs"),
            include_str!("mesh_pass/pose.rs"),
            include_str!("mesh_pass/record.rs"),
            include_str!("mesh_pass/tests.rs"),
        ];
        for source in sources {
            assert!(!source.contains("POSTRETRO_GPU_TIMING"));
        }
        assert!(
            include_str!("mesh_pass/frame_upload.rs").contains("RenderStage::MeshPoseSampling")
        );
    }

    #[test]
    fn planar_reflection_stage_records_under_render_recording() {
        assert_eq!(RenderStage::PlanarReflection.label(), "rec_planar");
        assert_eq!(
            RenderStage::PlanarReflection.parent(),
            Some(RenderStage::Record)
        );
        assert_eq!(RenderStage::PlanarReflection.kind(), StageKind::Time);
        // Opened inside the planar pass itself, so the frame's pinned call
        // site stays one line.
        let record = include_str!("planar_reflection/record.rs");
        assert!(record.contains("cpu.scope(RenderStage::PlanarReflection)"));
    }

    #[test]
    fn see_through_sort_is_timed_apart_from_the_pass_it_orders() {
        assert_eq!(RenderStage::SeeThroughSort.label(), "rec_see_through_sort");
        assert_eq!(
            RenderStage::SeeThroughSort.parent(),
            Some(RenderStage::Record)
        );
        assert_eq!(RenderStage::SeeThroughSort.kind(), StageKind::Time);
        let count = |source: &str, stage: &str| {
            source
                .matches(&format!("cpu.scope(RenderStage::{stage})"))
                .count()
        };
        let sort = include_str!("renderer_fluid_frame.rs");
        assert_eq!(count(sort, "SeeThroughSort"), 1);
        assert_eq!(count(sort, "FluidSurface"), 0);
        let frame = include_str!("renderer_render_frame.rs");
        assert_eq!(count(frame, "FluidSurface"), 1);
    }

    #[test]
    fn glossy_stages_record_inside_their_passes_after_each_gate() {
        assert_eq!(
            RenderStage::ReflectionProbeSums.parent(),
            Some(RenderStage::Record)
        );
        assert_eq!(
            RenderStage::GlossyOverlay.parent(),
            Some(RenderStage::Record)
        );
        for stage in [
            RenderStage::GlossyMoverGuard,
            RenderStage::GlossySceneColourChain,
            RenderStage::GlossyFloorMarch,
        ] {
            assert_eq!(
                stage.parent(),
                Some(RenderStage::GlossyOverlay),
                "{stage:?}"
            );
            assert_eq!(stage.kind(), StageKind::Time, "{stage:?}");
        }
        // Each scope opens past its pass's gate, so a frame that records
        // none reports the stage absent, never zero.
        let squash = |source: &str| source.split_whitespace().collect::<String>();
        let sums = squash(include_str!("renderer_probe_sums_frame.rs"));
        let gate = sums
            .find("letSome(probes)=self.reflection_probes()else{return;};")
            .expect("the sums gate");
        let scope = sums
            .find("self.cpu_frame.scope(RenderStage::ReflectionProbeSums)")
            .expect("the sums scope");
        assert!(gate < scope);
        let overlay = squash(include_str!("renderer_glossy_frame.rs"));
        let gate = overlay
            .find("glossy_overlay_probe_term_draws(render_world,")
            .expect("the overlay gate");
        for stage in ["GlossyOverlay", "GlossyMoverGuard"] {
            let scope = overlay
                .find(&format!("self.cpu_frame.scope(RenderStage::{stage})"))
                .unwrap_or_else(|| panic!("the {stage} scope"));
            assert!(gate < scope, "{stage}");
        }
        let floor = squash(include_str!("renderer_glossy_floor_frame.rs"));
        for stage in ["GlossySceneColourChain", "GlossyFloorMarch"] {
            assert_eq!(
                floor
                    .matches(&format!("self.cpu_frame.scope(RenderStage::{stage})"))
                    .count(),
                1,
                "{stage}"
            );
        }
    }

    #[test]
    fn every_stage_index_matches_its_position() {
        for (position, &stage) in RenderStage::ALL.iter().enumerate() {
            assert_eq!(stage.index(), position, "{stage:?}");
        }
    }
}
