// What scene presentation keeps between frames: bridges, collectors, clocks
// and the frame's own visibility inputs.
// See: context/lib/rendering_pipeline.md §1

use postretro_foundation::ImpactParticleRequest;
use postretro_model::fade_store::FadePoseStore;
use postretro_render_cpu::fluid_surface::FluidSurfaceRenderCollector;
use postretro_sim::particle_pool::ParticlePool;
use postretro_visibility::PortalWalkScratch;

use crate::fluid_presentation::FluidEye;
use crate::ghost_links::GhostLinks;
use crate::model_glow::ModelGlow;
use crate::render_preparation::PlanarRenderPreparation;
use crate::runtime_movers::KinematicMoverRenderCollector;
use crate::scripting_systems::billboard_ghost_render::BillboardGhostRenderCollector;
use crate::scripting_systems::emissive_volume_bridge::EmissiveVolumeBridge;
use crate::scripting_systems::emitter_bridge::EmitterBridge;
use crate::scripting_systems::fog_volume_bridge::FogVolumeBridge;
use crate::scripting_systems::ghost_render::GhostRenderCollector;
use crate::scripting_systems::light_bridge::LightBridge;
use crate::scripting_systems::mesh_render::MeshRenderCollector;
use crate::scripting_systems::mover_ghost_render::MoverGhostRenderCollector;
use crate::scripting_systems::particle_render::ParticleRenderCollector;
use crate::sky::SkyControls;
use crate::startup::surface_report::InstalledSurfaces;
use crate::status_presentation::StatusPresentation;
use crate::viewmodel::motion::layer::ViewmodelMotion;
use crate::weapon_actions::WeaponActions;

/// The state one host's scene presentation carries from frame to frame.
///
/// The host owns it beside its session, never inside: a surface teardown and a
/// level unload clear parts of it with no session present. Clip tables and hit
/// zones stay out, because the simulation reads them.
#[derive(Clone)]
pub(crate) struct PresentationState {
    /// Repacks `GpuLight` bytes when any `LightComponent` is dirty.
    /// See: context/lib/scripting.md.
    pub(crate) light_bridge: LightBridge,

    /// Per-level fog-volume registry side-table; packs `FogVolume` GPU bytes.
    /// See: context/lib/rendering_pipeline.md §7.5.
    pub(crate) fog_volume_bridge: FogVolumeBridge,
    /// Per-level emissive-volume entities and the forward shader's volume
    /// table. See: context/lib/rendering_pipeline.md §7.3.
    pub(crate) emissive_volume_bridge: EmissiveVolumeBridge,

    /// Walks every `BillboardEmitterComponent` after game logic and before
    /// particle sim. See: context/lib/scripting.md.
    pub(crate) emitter_bridge: EmitterBridge,
    pub(crate) particle_pool: ParticlePool,
    pub(crate) impact_particle_requests: Vec<ImpactParticleRequest>,

    /// Packs `SpriteInstance` bytes per collection in the Render stage; never
    /// touches wgpu directly. See: context/lib/scripting.md.
    pub(crate) particle_render: ParticleRenderCollector,

    /// Packs per-instance skinned-mesh world matrices in the Render stage; never
    /// touches wgpu. See: context/lib/scripting.md.
    pub(crate) mesh_render: MeshRenderCollector,
    /// The poses interrupted fades blend out of. Ghost judging and the draw
    /// collectors fill it and place mounts by it; the renderer reads it for the
    /// same frame. Cleared at unload.
    pub(crate) fade_poses: FadePoseStore,
    /// What every player's weapon plays on their drawn body, and the local one's in the
    /// first-person view with the arms that hold it: the clips they resolve to here, the
    /// events those pass, and on a client the host's reload of its own weapon. Cleared
    /// at unload.
    pub(crate) weapon_actions: WeaponActions,
    /// This frame's model glows, their clocks and flash clamps. Cleared at
    /// unload. See: context/lib/rendering_pipeline.md §9.
    pub(crate) model_glow: ModelGlow,

    /// The level's ghost links: link-state history and this frame's ghosts,
    /// built at level install and dropped at unload. Render collection reads it.
    pub(crate) ghost_links: GhostLinks,
    /// This frame's ghost draws and each ghost's flash window. Cleared at
    /// unload with the links.
    pub(crate) ghost_render: GhostRenderCollector,
    /// This frame's projectile billboard ghost draws and their flash windows.
    pub(crate) billboard_ghost_render: BillboardGhostRenderCollector,
    /// This frame's mover ghost draws and their flash windows.
    pub(crate) mover_ghost_render: MoverGhostRenderCollector,

    /// What script last told each control of the level's skies, and the limiter
    /// that bounds what it draws. Built at level install, dropped at unload.
    pub(crate) sky_controls: SkyControls,

    /// Which declared surface each of the level's textures belongs to: what a
    /// hit or a landing there throws. Built at level install and again when a
    /// reload changes the surfaces, dropped at unload.
    pub(crate) surfaces: InstalledSurfaces,

    /// Render-stage CPU collector for loaded kinematic mover brush instances.
    pub(crate) kinematic_mover_render: KinematicMoverRenderCollector,
    /// Render-stage CPU collector for the level's visible fluid surfaces.
    pub(crate) fluid_surface_render: FluidSurfaceRenderCollector,
    /// The camera eye's fluid presentation: view tint and world muffle.
    pub(crate) fluid_eye: FluidEye,
    /// The planar water mirror: candidate planes installed with the level's
    /// fluids, this frame's selection, the mirror's own walk state, and the
    /// cell sets its demand joins.
    pub(crate) planar_render: PlanarRenderPreparation,

    /// Status presentation on this machine: attached emitters and tick sounds
    /// from each entity's status presence.
    pub(crate) status_presentation: StatusPresentation,
    /// First-person weapon motion, advanced once per render frame. It drops its
    /// own state when the followed pawn changes, and a descriptor refresh or
    /// tuning install clears nothing. See: context/lib/movement.md §1
    pub(crate) viewmodel_motion: ViewmodelMotion,

    /// Render-only portal blockers rebuilt from live mover phase every frame.
    pub(crate) blocked_portals: Vec<bool>,
    /// Walk state reused across frames; also lends each frame's draw-set
    /// buffer, handed back after the frame.
    pub(crate) portal_walk_scratch: PortalWalkScratch,

    /// Seconds since level load, not wall clock. Resets to zero on level unload
    /// and during level install. Maintained for future engine consumers that need a
    /// level-relative monotonic clock.
    pub(crate) script_time: f64,

    /// Game-layer animation clock: accumulates `frame_dt × anim_time_scale` each
    /// render frame, advanced beside `script_time` at the same site and gated by
    /// the same dev-tools `freeze_time()` flag. All skeletal-animation timing
    /// (entry stamps, clip-local times, fade windows, the pending-stamp resolve)
    /// reads this clock. Accumulation — not scaling of absolute time — so
    /// changing `anim_time_scale` never jumps existing poses. Resets to zero on
    /// level unload and during level install. See: context/lib/scripting.md §10.3.
    pub(crate) anim_time: f64,
}

impl PresentationState {
    /// Empty state at time zero. Cheap enough for boot: the particle pool
    /// reserves its capacity, and nothing else allocates.
    pub(crate) fn new() -> Self {
        Self {
            light_bridge: LightBridge::new(),
            fog_volume_bridge: FogVolumeBridge::new(),
            emissive_volume_bridge: EmissiveVolumeBridge::new(),
            emitter_bridge: EmitterBridge::new(),
            particle_pool: ParticlePool::new(),
            impact_particle_requests: Vec::new(),
            particle_render: ParticleRenderCollector::new(),
            mesh_render: MeshRenderCollector::new(),
            fade_poses: Default::default(),
            weapon_actions: Default::default(),
            model_glow: ModelGlow::default(),
            ghost_links: Default::default(),
            ghost_render: Default::default(),
            billboard_ghost_render: Default::default(),
            mover_ghost_render: Default::default(),
            sky_controls: Default::default(),
            surfaces: Default::default(),
            kinematic_mover_render: KinematicMoverRenderCollector::new(),
            fluid_surface_render: FluidSurfaceRenderCollector::new(),
            fluid_eye: Default::default(),
            planar_render: Default::default(),
            status_presentation: Default::default(),
            viewmodel_motion: Default::default(),
            blocked_portals: Vec::new(),
            portal_walk_scratch: Default::default(),
            script_time: 0.0,
            anim_time: 0.0,
        }
    }

    /// Fits a fresh copy to draw one moment between two ticks. The renderer
    /// holds another state's uploads, so the next [`advance`](super::advance)
    /// sends everything again; and a distant model waits for the tick that
    /// samples its next pose.
    #[cfg(all(feature = "capture", feature = "observability"))]
    pub(super) fn begin_moment(&mut self) {
        self.resend_uploads();
        self.mesh_render.hold_distant_poses();
        self.ghost_render.hold_distant_poses();
    }

    /// The renderer holds what another state uploaded: the next
    /// [`advance`](super::advance) sends everything again.
    #[cfg(all(feature = "capture", feature = "observability"))]
    pub(crate) fn resend_uploads(&mut self) {
        self.light_bridge.resend();
        self.emissive_volume_bridge.resend();
    }

    /// Forget every pose captured for a fade, and how far each first-person hand was
    /// on its grip in it. A fade that needs one uses its fallback clip instead.
    pub(crate) fn forget_fades(&mut self) {
        self.fade_poses.clear();
        self.mesh_render.forget_fades();
    }
}
