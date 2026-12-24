// The glow stage of a frame: animation stamps, then every glow, then the
// strengths the light bridge packs following lights at.
// See: context/lib/rendering_pipeline.md §7.8 (Photosensitivity limiter), §9

use postretro_ai::AiRuntime;
use postretro_entities::components::mesh::resolve_pending_animation_stamps;
use postretro_entities::{DataRegistry, EntityId, EntityRegistry};
use postretro_foundation::ActivationToken;
use postretro_model::ModelHandle;
use postretro_render_cpu::emissive_flash::EmissiveFlashSource;
use postretro_render_cpu::flash_limiter::LimiterFrameUniform;

use super::{FirstPersonWeapon, FrameShots, GlowFrame, ModelGlow, WeaponStates};
use crate::netcode::NetEndpoint;
use crate::scripting_systems::light_bridge::LightBridge;
use crate::viewmodel::asset::drawn_viewmodel;

/// What a frame's weapons are doing, as the host lends it.
#[derive(Clone, Copy)]
pub(crate) struct FrameWeapons<'a> {
    pub(crate) ai: &'a AiRuntime,
    /// The local activation whose charge the HUD has already cleared.
    pub(crate) suppressed: Option<(EntityId, ActivationToken)>,
    /// The shots this frame sounds.
    pub(crate) shots: FrameShots<'a>,
}

/// What the glow stage reads besides the registry and the descriptors.
pub(crate) struct GlowStage<'a> {
    pub(crate) endpoint: Option<&'a NetEndpoint>,
    pub(crate) weapons: FrameWeapons<'a>,
    pub(crate) anim_time: f64,
    /// The ghosts' limiter input.
    pub(crate) limiter: &'a LimiterFrameUniform,
    /// `Renderer::skinned_model_glow_source`.
    pub(crate) source_of: &'a dyn Fn(&ModelHandle) -> Option<EmissiveFlashSource>,
}

impl GlowStage<'_> {
    /// Runs once a frame, before the light bridge packs. A state entered this
    /// tick is stamped first, so its glow starts on the frame it is entered.
    pub(crate) fn run(
        &self,
        registry: &mut EntityRegistry,
        content: &DataRegistry,
        glow: &mut ModelGlow,
        lights: &mut LightBridge,
    ) {
        let FrameWeapons {
            ai,
            suppressed,
            shots,
        } = self.weapons;
        resolve_pending_animation_stamps(registry, self.anim_time);
        let registry = &*registry;
        let first_person = crate::followed_player_pawn(registry).and_then(|pawn| {
            let drawn = drawn_viewmodel(registry, pawn, content, self.endpoint)?;
            Some(FirstPersonWeapon {
                pawn,
                seed: drawn.seed,
                weapon: drawn.weapon,
                model: drawn.model,
            })
        });
        let replication = match self.endpoint {
            Some(NetEndpoint::Client { replication, .. }) => Some(&**replication),
            _ => None,
        };
        let weapons = WeaponStates::new(registry, self.endpoint, ai, suppressed)
            .without_outdated(&mut glow.slots);
        glow.resolve(&GlowFrame {
            registry,
            content,
            replication,
            weapons: &weapons,
            shots,
            first_person,
            anim_time: self.anim_time,
            limiter: Some(self.limiter),
            source_of: self.source_of,
        });
        lights.follow_glows(registry, glow.followed());
    }
}
