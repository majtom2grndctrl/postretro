// A capture run's half of level install: the offscreen renderer, the level's
// resources in it, and the presentation state over the entities spawned after.
// See: context/lib/boot_sequence.md §3 · context/lib/rendering_pipeline.md §7.8

use std::path::Path;

use anyhow::{Context, Result};
use postretro_collision::EnvironmentVolumes;
use postretro_combat_model::FluidMovementTable;
use postretro_entities::ScriptCtx;
use postretro_level_loader::LevelWorld;
use postretro_scripting_core::runtime::ModRenderProfile;
use postretro_stage_timing::TimingGate;

use super::gpu_errors::{hold_gpu_errors, or_raised};
use super::list::CaptureList;
use super::residency::RunResidency;
use super::section::CaptureRequest;
use super::settle::mount_weapons;
use super::video::VideoTake;
use super::{CaptureRun, CaptureSection, render_options};
use crate::capture::note_software_adapter;
use crate::fluid_presentation::{local_terminal_velocity, reflecting_volumes, surface_drift};
use crate::render::Renderer;
use crate::scene_presentation::{PresentationCpu, PresentationState, PresentationWorld};
use crate::scripting_systems::hit_zones::ModelLoadWarningOwner;
use crate::scripting_systems::mesh_anim::MeshClipTables;
use crate::sky::SkyControls;
use crate::startup::StartupTimings;
use crate::startup::lifecycle::{
    LevelSpriteInputs, LevelSpritePass, ParsedSweepModel, install_level_ghost_links,
    install_level_into_renderer, install_level_sprites, start_installed_presentation_animations,
    upload_level_fog_masks, upload_parsed_models,
};
use crate::startup::worker::resolve_prm_root;

/// What the renderer install reads of the run, before any entity spawns.
#[derive(Clone, Copy)]
pub(crate) struct RendererInstall<'a> {
    pub(crate) capture: &'a CaptureSection,
    pub(crate) content_root: &'a Path,
    /// `--baked-root`: the directory holding the project's baked `materials/`.
    pub(crate) baked_root: Option<&'a Path>,
    /// `--ffmpeg`: the program that encodes a video.
    pub(crate) ffmpeg: Option<&'a Path>,
    /// How many ticks the run has.
    pub(crate) ticks: u32,
    /// The mod's own, from its manifest.
    pub(crate) render_profile: ModRenderProfile,
    pub(crate) script_ctx: &'a ScriptCtx,
    pub(crate) environment_volumes: &'a EnvironmentVolumes,
    pub(crate) environment_fluids: &'a FluidMovementTable,
}

impl CaptureRun {
    /// Builds the renderer and installs `world` into it, in play's order.
    /// Runs after segment A and before the light bridge populates, whose
    /// scripted samples start where this renderer puts them. `world` leaves
    /// with normalized UVs and without its GPU lighting payloads.
    pub(crate) fn install(
        inputs: RendererInstall<'_>,
        world: &mut LevelWorld,
        presentation: &mut PresentationState,
        timings: &mut StartupTimings,
    ) -> Result<Self> {
        crate::render::validate_level_geometry_ranges(&world.bvh.leaves, world.indices.len())
            .context("capture level failed the indirect index-range check")?;

        let CaptureSection { mode, request, .. } = inputs.capture;
        let resolution = inputs
            .capture
            .resolution()
            .context("a capture section names at least one frame")?;
        let [width, height] = resolution;
        let mut renderer = Renderer::new_offscreen(width, height)
            .context("failed to initialize the capture run's offscreen renderer")?;
        note_software_adapter(renderer.capture_adapter_identity());
        hold_gpu_errors(&renderer);
        crate::telemetry::settle_gpu_timing(renderer.gpu_timing_support());
        render_options::apply(&mut renderer, inputs.capture, inputs.render_profile);
        install_planar_candidates(inputs, world, presentation, &mut renderer);

        let prm_cache_root = resolve_prm_root(inputs.content_root, inputs.baked_root);
        let residency = install_level_into_renderer(&mut renderer, world, &prm_cache_root, timings)
            .context("the renderer refused the capture run's level")
            .and_then(|()| RunResidency::open(*mode, world, &mut renderer));
        let residency = or_raised(residency, &renderer)?;
        let (captures, video) = match request {
            CaptureRequest::Frames(frames) => (frames.clone(), None),
            CaptureRequest::Video(video) => (
                Vec::new(),
                Some(VideoTake::start(video, inputs.ticks, inputs.ffmpeg)?),
            ),
        };
        Ok(Self {
            mode: *mode,
            renderer,
            prm_cache_root,
            residency,
            cpu: PresentationCpu::new(TimingGate::OFF),
            presented_mover_poses: Default::default(),
            aim_pitch: 0.0,
            captures: CaptureList::new(captures),
            video,
            slow_tick: None,
            resolution,
        })
    }

    /// Where the renderer's scripted light samples start, in floats.
    pub(crate) fn scripted_sample_float_count(&self) -> u32 {
        (self.renderer.scripted_sample_byte_offset() / 4) as u32
    }

    /// Segment B's model sweep into this run's renderer.
    pub(crate) fn upload_models(
        &mut self,
        parsed: &[ParsedSweepModel],
        clip_tables: &mut MeshClipTables,
    ) -> ModelLoadWarningOwner {
        upload_parsed_models(
            &mut self.renderer,
            &self.prm_cache_root,
            parsed,
            clip_tables,
        )
    }

    /// Readies presentation over what segment B spawned, as play does once
    /// `levelLoad` has fired: ghost links, sky controls, fluid drift, weapon clips,
    /// the weapon on the player's body, install-time animations, fog masks and
    /// sprites.
    pub(crate) fn install_presentation(
        &mut self,
        content_root: &Path,
        presentation: &mut PresentationState,
        level: &LevelWorld,
        world: PresentationWorld<'_>,
    ) {
        let script_ctx = world.script_ctx;
        presentation.ghost_links = install_level_ghost_links(level, script_ctx);
        presentation.sky_controls = SkyControls::of(level);
        let terminal_velocity = local_terminal_velocity(
            &script_ctx.registry.borrow(),
            &script_ctx.data_registry.borrow(),
        );
        self.renderer.set_fluid_surface_drift(&surface_drift(
            level,
            world.environment_volumes,
            world.environment_fluids,
            terminal_velocity,
        ));
        presentation
            .weapon_actions
            .check_loadouts(&script_ctx.data_registry.borrow(), world.hit_zone_store);
        let local_pawn = script_ctx.registry.borrow().local_player_pawn();
        mount_weapons(local_pawn.as_slice(), world);
        start_installed_presentation_animations(
            &script_ctx.registry.borrow(),
            0.0,
            &mut presentation.light_bridge,
            &mut presentation.fog_volume_bridge,
            &mut presentation.emissive_volume_bridge,
            &mut presentation.emitter_bridge,
        );
        upload_level_fog_masks(&mut self.renderer, level);
        // `levelLoad` has fired, so one pass finds everything play's two do.
        install_level_sprites(
            &mut self.renderer,
            &mut presentation.particle_render,
            LevelSpriteInputs {
                map_entities: &level.map_entities,
                script_ctx,
                content_root,
                prm_cache_root: &self.prm_cache_root,
                suppress: false,
            },
            LevelSpritePass::Install,
        );
    }
}

/// The level's planar candidates, before its fluid surfaces install.
fn install_planar_candidates(
    inputs: RendererInstall<'_>,
    world: &LevelWorld,
    presentation: &mut PresentationState,
    renderer: &mut Renderer,
) {
    let reflecting = reflecting_volumes(
        world,
        inputs.environment_volumes,
        inputs.environment_fluids,
        &inputs.script_ctx.data_registry.borrow().fluids,
    );
    presentation.planar_render.install(world, &reflecting);
    renderer.set_planar_candidate(presentation.planar_render.has_candidate());
}
