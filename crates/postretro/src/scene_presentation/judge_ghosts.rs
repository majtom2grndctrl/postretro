// The ghosts' once-per-frame half: every ghost's body and limited look are settled
// before any view culls them.
// See: context/lib/rendering_pipeline.md §1 · context/lib/entity_model.md §7d

use postretro_render_cpu::flash_limiter::LimiterFrameUniform;
use postretro_render_cpu::ghost_transparency::GhostTransparency;

use super::{PresentationCpu, PresentationState, PresentationWorld};
use crate::cpu_timing::ParticleStage;
use crate::scripting_systems::attachments::SocketPoseResolver;
use crate::scripting_systems::billboard_ghost_render::BillboardGhostJudgeFrame;
use crate::scripting_systems::ghost_render::GhostJudgeFrame;
use crate::scripting_systems::mover_ghost_render::MoverGhostJudgeFrame;

/// What the three judgings share.
#[derive(Clone, Copy)]
pub(super) struct GhostJudging {
    /// This frame's flash-limiter input, on presented-frame time.
    pub(super) limiter: LimiterFrameUniform,
    /// The mod's `render.ghosts` mode the renderer draws with.
    pub(super) transparency: GhostTransparency,
    /// See [`super::FrameStep::presentation_tick`].
    pub(super) presentation_tick: f64,
}

/// Judges every ghost member, whether or not a view will see it, so a fade and
/// a flash clamp step by presented time and never by how many views draw. Does
/// nothing without a level.
pub(super) fn judge_ghosts(
    state: &mut PresentationState,
    world: PresentationWorld<'_>,
    judging: GhostJudging,
    cpu: &PresentationCpu,
) {
    if world.level.is_none() {
        return;
    }
    let GhostJudging {
        limiter,
        transparency,
        presentation_tick,
    } = judging;
    let registry = world.script_ctx.registry.borrow();
    let members = state.ghost_links.members();
    let hit_zones = world.hit_zone_store;
    state.ghost_render.judge(
        &registry,
        members,
        &mut state.fade_poses,
        &GhostJudgeFrame {
            anim_time: state.anim_time,
            tables: world.mesh_clip_tables,
            socket_poses: &SocketPoseResolver::new(hit_zones),
            force_resample_model: &|handle| {
                hit_zones.has_precise_zones(handle) || hit_zones.has_pose_modifiers(handle)
            },
            limiter: Some(limiter),
            transparency,
        },
    );
    state.mover_ghost_render.judge(
        &registry,
        members,
        &MoverGhostJudgeFrame {
            limiter: Some(limiter),
            transparency,
        },
    );
    // Projectile billboard ghosts present through the collections the
    // billboards use.
    let _scope = cpu.particle.scope(ParticleStage::Collect);
    state.billboard_ghost_render.judge(
        &registry,
        members,
        &mut state.particle_render,
        &BillboardGhostJudgeFrame {
            presentation_tick,
            limiter: Some(limiter),
        },
    );
}
