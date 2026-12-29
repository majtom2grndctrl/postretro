// The glow stage of a frame: animation stamps, then every glow, then the
// strengths the light bridge packs following lights at.
// See: context/lib/rendering_pipeline.md §7.8 (Photosensitivity limiter), §9

use postretro_ai::AiWeaponControllers;
use postretro_entities::components::mesh::resolve_pending_animation_stamps;
use postretro_entities::{DataRegistry, EntityId, EntityRegistry};
use postretro_foundation::ActivationToken;
use postretro_model::ModelHandle;
use postretro_render_cpu::emissive_flash::EmissiveFlashSource;
use postretro_render_cpu::flash_limiter::LimiterFrameUniform;

use super::{FirstPersonWeapon, FrameShots, GlowFrame, ModelGlow, WeaponStates};
use crate::netcode::NetEndpoint;
use crate::scripting_systems::light_bridge::LightBridge;
use crate::viewmodel::asset::drawn_viewmodels;

/// What the glow stage reads besides the registry and the descriptors.
pub(crate) struct GlowStage<'a> {
    pub(crate) endpoint: Option<&'a NetEndpoint>,
    /// The weapons NPCs carry.
    pub(crate) npc_weapons: &'a AiWeaponControllers,
    /// The local activation whose charge the HUD has already cleared.
    pub(crate) suppressed: Option<(EntityId, ActivationToken)>,
    /// The quick-melee weapon while the view draws it (`WeaponActions::swing_in_view`).
    pub(crate) quick: Option<EntityId>,
    /// The shots this frame sounds.
    pub(crate) shots: FrameShots<'a>,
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
        resolve_pending_animation_stamps(registry, self.anim_time);
        let registry = &*registry;
        let first_person = crate::followed_player_pawn(registry).map(|pawn| {
            let drawn = drawn_viewmodels(registry, pawn, content, self.endpoint, self.quick);
            drawn.map(|drawn| {
                drawn.map(|drawn| FirstPersonWeapon {
                    pawn,
                    seed: drawn.seed,
                    weapon: drawn.weapon,
                    model: drawn.model,
                })
            })
        });
        let replication = match self.endpoint {
            Some(NetEndpoint::Client { replication, .. }) => Some(&**replication),
            _ => None,
        };
        let weapons = WeaponStates::new(registry, self.endpoint, self.npc_weapons, self.suppressed)
            .without_outdated(&mut glow.slots);
        glow.resolve(&GlowFrame {
            registry,
            content,
            replication,
            weapons: &weapons,
            shots: self.shots,
            first_person: first_person.unwrap_or_default(),
            anim_time: self.anim_time,
            limiter: Some(self.limiter),
            source_of: self.source_of,
        });
        lights.follow_glows(registry, glow.followed());
    }
}
