// The once-per-frame half: particles, lights, fog, emissive volumes and ghost
// looks move on by the frame's time, and what the renderer keeps uploads.
// See: context/lib/rendering_pipeline.md §1 · context/lib/entity_model.md

use glam::Vec3;
use postretro_ai::AiWeaponControllers;
use postretro_collision::EnvironmentView;
use postretro_entities::EntityId;
use postretro_foundation::{ActivationToken, SurfaceId};
use postretro_render_cpu::flash_limiter::LimiterFrameUniform;
use postretro_sim::particle_pool::{CollisionBudget, ParticleWorld};

use super::judge_ghosts::{self, GhostJudging};
use super::{PresentationCpu, PresentationState, PresentationWorld};
use crate::collision::MovingBody;
use crate::collision::moving::{CombinedCollisionWorld, MoverPoseSource};
use crate::collision::particle_queries::{ParticleHit, cast_particle};
use crate::cpu_timing::{EmissiveStage, ParticleStage};
use crate::model_glow::{FrameShots, GlowStage};
use crate::render::Renderer;
use crate::scripting_systems::emitter_bridge::EmitterFrame;
use crate::scripting_systems::{self, particle_sim};
use crate::weapon::{ImpactEffects, LevelSurfaces};

/// How much of a frame or tick one step covers.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum StepSpan {
    Whole,
    /// Its first part, on a copy that is drawn and dropped. Nothing is emitted
    /// and no particle retires: both belong to the whole step.
    #[cfg(all(feature = "capture", feature = "observability"))]
    Part,
}

/// The time one presented frame or tick moves presentation on by, and what
/// holds for that step alone.
#[derive(Clone, Copy)]
pub(crate) struct FrameStep<'a> {
    pub(crate) span: StepSpan,
    pub(crate) frame_dt: f32,
    /// Render sub-tick: 0 is the previous tick's state, 1 the latest.
    pub(crate) alpha: f32,
    /// The server tick a billboard's replicated timing presents against; zero
    /// without a net endpoint.
    pub(crate) presentation_tick: f64,
    /// Where the frame or tick draws each mover.
    pub(crate) mover_poses: &'a dyn MoverPoseSource,
    /// The particle casts the frame or tick may make, all told.
    pub(crate) collision_budget: CollisionBudget,
}

/// What model glows read of the simulation beyond the registry.
#[derive(Clone, Copy)]
pub(crate) struct GlowInputs<'a> {
    pub(crate) npc_weapons: &'a AiWeaponControllers,
    /// The local activation whose charge the HUD has already cleared.
    pub(crate) suppressed: Option<(EntityId, ActivationToken)>,
    /// The shots this frame or tick sounds.
    pub(crate) shots: FrameShots<'a>,
}

/// Moves presentation on by one frame or tick and uploads what changed. Runs
/// once per presented frame or tick however many views draw it, on the clocks
/// the host has set.
pub(crate) fn advance(
    state: &mut PresentationState,
    renderer: &mut Renderer,
    world: PresentationWorld<'_>,
    step: FrameStep<'_>,
    glow: GlowInputs<'_>,
    cpu: &PresentationCpu,
) {
    if step.span == StepSpan::Whole {
        emit_particles(state, world, step, cpu);
    }
    step_particles(state, world, step, cpu);
    // One limiter input for every flash clamp of the frame.
    let limiter = scripting_systems::ghost_render::ghost_limiter_frame(
        &world.script_ctx.slot_table.borrow(),
        state.ghost_links.presented_elapsed(),
    );
    resolve_model_glows(state, renderer, world, glow, limiter);
    update_lights(state, renderer, world, step.alpha);
    update_fog(state, renderer, world);
    update_emissive_volumes(state, renderer, world, limiter, cpu);
    update_sky(state, renderer, limiter);
    judge_ghosts::judge_ghosts(
        state,
        world,
        GhostJudging {
            limiter,
            transparency: renderer.ghost_transparency(),
            presentation_tick: step.presentation_tick,
        },
        cpu,
    );
}

/// Hits, then emitters: after the script `tick` handler and before the particle
/// step, which moves what they throw to the frame's end.
fn emit_particles(
    state: &mut PresentationState,
    world: PresentationWorld<'_>,
    step: FrameStep<'_>,
    cpu: &PresentationCpu,
) {
    let _scope = cpu.particle.scope(ParticleStage::Emit);
    let mut registry = world.script_ctx.registry.borrow_mut();
    state.particle_pool.set_current_time(state.script_time);
    let data = world.script_ctx.data_registry.borrow();
    let collector = &mut state.particle_render;
    crate::weapon::drain_impact_effects(
        &mut registry,
        &mut state.particle_pool,
        &mut state.impact_particle_requests,
        ImpactEffects {
            data: &data,
            surfaces: state.surfaces.by_texture(),
            level: world.collision,
            movers: world.movers,
            poses: step.mover_poses,
        },
        |sprite| collector.resolve_sprite(sprite),
    );
    let mut frame = EmitterFrame {
        effects: &data.particles,
        delta: step.frame_dt,
        pool: &mut state.particle_pool,
        collector,
    };
    state.emitter_bridge.update(&registry, &mut frame);
    state
        .emitter_bridge
        .update_statuses(&registry, &state.status_presentation, &mut frame);
}

/// The world as particles meet it: its fields, and the walls and movers that
/// stop those that collide.
struct DebrisWorld<'a> {
    environment: EnvironmentView<'a>,
    collision: CombinedCollisionWorld<'a>,
    surfaces: &'a LevelSurfaces,
}

impl ParticleWorld for DebrisWorld<'_> {
    fn accelerations(&mut self, positions: &[Vec3], accelerations: &mut [(f32, Vec3)]) {
        postretro_collision::resolve_particle_accelerations(
            self.environment,
            positions,
            accelerations,
        );
    }

    fn cast(&mut self, from: Vec3, to: Vec3) -> Option<ParticleHit> {
        cast_particle(&self.collision, from, to)
    }

    fn surface_of(&self, texture: u16) -> Option<SurfaceId> {
        self.surfaces.of_texture(texture)
    }
}

/// Anonymous presentation steps once on frame time after all producers.
fn step_particles(
    state: &mut PresentationState,
    world: PresentationWorld<'_>,
    step: FrameStep<'_>,
    cpu: &PresentationCpu,
) {
    let _scope = cpu.particle.scope(ParticleStage::Sim);
    let environment_timer = postretro_collision::EnvironmentQueryTimer::new();
    let mut environment = EnvironmentView::new(
        world.script_ctx.gravity.get(),
        world.environment_volumes,
        &[],
    );
    if cpu.particle.gate().is_enabled() {
        environment = environment.timed(&environment_timer);
    }
    let mut world = DebrisWorld {
        environment,
        collision: CombinedCollisionWorld::new(
            world.collision,
            world.movers,
            step.mover_poses,
            MovingBody::Nobody,
        ),
        surfaces: state.surfaces.by_texture(),
    };
    let pool = &mut state.particle_pool;
    match step.span {
        StepSpan::Whole => {
            particle_sim::tick_in(pool, step.frame_dt, &step.collision_budget, &mut world);
        }
        #[cfg(all(feature = "capture", feature = "observability"))]
        StepSpan::Part => pool.move_in(step.frame_dt, &step.collision_budget, &mut world),
    }
    if let Some(nanos) = environment_timer.body_resolve_nanos() {
        cpu.particle.add_nanos(ParticleStage::Environment, nanos);
    }
    cpu.particle
        .add_count(ParticleStage::Live, state.particle_pool.len() as u64);
    cpu.particle
        .add_count(ParticleStage::Casts, state.particle_pool.casts() as u64);
}

/// Model glows, before the light bridge, so a light that follows a glow packs
/// the strength its body draws this frame. Resolves this frame's animation
/// entry stamps first, every same-tick switch having landed: each pose and glow
/// below reads them.
fn resolve_model_glows(
    state: &mut PresentationState,
    renderer: &Renderer,
    world: PresentationWorld<'_>,
    glow: GlowInputs<'_>,
    limiter: LimiterFrameUniform,
) {
    if world.level.is_none() {
        return;
    }
    let GlowInputs {
        npc_weapons,
        suppressed,
        shots,
    } = glow;
    GlowStage {
        endpoint: world.net_endpoint,
        npc_weapons,
        suppressed,
        quick: state
            .weapon_actions
            .swing_in_view()
            .quick
            .map(|quick| quick.weapon),
        shots,
        anim_time: state.anim_time,
        limiter: &limiter,
        source_of: &|model| renderer.skinned_model_glow_source(model),
    }
    .run(
        &mut world.script_ctx.registry.borrow_mut(),
        &world.script_ctx.data_registry.borrow(),
        &mut state.model_glow,
        &mut state.light_bridge,
    );
}

/// Light bridge — between Game Logic and Render. Uploads
/// mutated `LightComponent` data before `render_frame_indirect`
/// allocates slots, so scripted lights reflect their new state.
fn update_lights(
    state: &mut PresentationState,
    renderer: &mut Renderer,
    world: PresentationWorld<'_>,
    alpha: f32,
) {
    let mut registry = world.script_ctx.registry.borrow_mut();
    if let Some(update) = state
        .light_bridge
        .update(&mut registry, state.script_time as f32, alpha)
    {
        let snapshot_committed = if update.has_dirty_data {
            renderer.upload_light_bridge_snapshot(
                update.lights_bytes,
                update.influence_bytes,
                update.descriptor_bytes,
                update.samples_bytes,
                update.effective_brightness,
                update.animated_window_brightness,
                update.compose_descriptor_writes,
            )
        } else {
            renderer.set_light_effective_brightness(update.effective_brightness);
            renderer.set_animated_light_window_brightness(update.animated_window_brightness);
            true
        };
        if !snapshot_committed {
            // Renderer retained its prior coherent GPU and
            // promotion-gate state. Retry the entire bridge
            // transaction next frame instead of advancing
            // only the CPU-side dirty generation.
            state.light_bridge.resend();
        }
    }
}

/// Fog volume bridge — alongside the light bridge. Volume
/// packing reads `FogVolumeComponent`; point-light packing
/// pre-culls dynamic point lights against fog AABBs. Upload
/// happens unconditionally so an empty list zeroes the GPU
/// volume count and skips the pass for the rest of the frame.
/// The light bridge tracks the full authored light list plus
/// script-spawned dynamic lights. The fog bridge filters that
/// snapshot to the dynamic point-light subset it consumes.
/// `collect_all_as_map_lights` pairs each light with its
/// brightness multiplier so the two cannot drift out of alignment
/// when a `LightComponent` lookup fails.
fn update_fog(
    state: &mut PresentationState,
    renderer: &mut Renderer,
    world: PresentationWorld<'_>,
) {
    {
        // Evaluate fog animation curves (density and saturation)
        // before `update_volumes` packs the GPU buffer — `tick`
        // writes sampled values into each `FogVolumeComponent`
        // so the existing pack path picks them up unchanged.
        let mut registry = world.script_ctx.registry.borrow_mut();
        state
            .fog_volume_bridge
            .tick(&mut registry, state.script_time);
    }
    let all_lights = {
        let registry = world.script_ctx.registry.borrow();
        if let Some((bytes, planes, live_mask)) = state.fog_volume_bridge.update_volumes(&registry)
        {
            renderer.upload_fog_volumes(bytes, planes, live_mask);
        } else {
            renderer.upload_fog_volumes(&[], &[], 0);
        }
        renderer.set_fog_aabbs(state.fog_volume_bridge.active_aabbs());
        state
            .light_bridge
            .collect_all_as_map_lights(&registry, state.script_time as f32)
    };
    let point_bytes = state.fog_volume_bridge.update_points(&all_lights);
    renderer.upload_fog_points(point_bytes);
}

/// Emissive volume bridge — after the script drain, before render, so
/// a brightness or colour written this frame presents this frame. It
/// samples brightness animations on the freeze-aware script clock and
/// limits each volume through the photosensitivity limiter on
/// presented-frame time, the same limiter input the ghost clamps take.
/// Only entries that changed are sent; a static frame sends nothing. A
/// renderer with no level keeps them pending for the next frame. Its
/// CPU stage is `emissive_update`, with the entries sent as
/// `emissive_uploaded`.
fn update_emissive_volumes(
    state: &mut PresentationState,
    renderer: &mut Renderer,
    world: PresentationWorld<'_>,
    limiter: LimiterFrameUniform,
    cpu: &PresentationCpu,
) {
    let mut uploaded_entries = 0u64;
    {
        let _scope = cpu.emissive.scope(EmissiveStage::Update);
        let mut registry = world.script_ctx.registry.borrow_mut();
        state
            .emissive_volume_bridge
            .update(&mut registry, state.script_time, Some(&limiter));
        let upload = state.emissive_volume_bridge.pending_upload();
        let entries: u64 = upload
            .runs
            .iter()
            .map(|run| u64::from(run.end - run.start))
            .sum();
        if !upload.runs.is_empty() && renderer.upload_emissive_volume_table(upload) {
            state.emissive_volume_bridge.mark_uploaded();
            uploaded_entries = entries;
        }
    }
    cpu.emissive
        .add_count(EmissiveStage::Uploaded, uploaded_entries);
}

/// The sky's controls, after this frame's calls and the host's record have
/// landed. Ramps run on the script clock and the limiter on presented-frame
/// time. A level with no sky control sends nothing.
fn update_sky(
    state: &mut PresentationState,
    renderer: &mut Renderer,
    limiter: LimiterFrameUniform,
) {
    if let Some(drawn) = state.sky_controls.present(state.script_time, &limiter) {
        renderer.draw_sky_controls(drawn);
    }
}

#[cfg(test)]
#[path = "dev_rocket_tests.rs"]
mod dev_rocket_tests;
#[cfg(test)]
#[path = "hit_effect_tests.rs"]
mod hit_effect_tests;
