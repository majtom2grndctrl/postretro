// Each first-person weapon's draw input, and the pose it draws for whatever is drawn
// with it.
// See: context/lib/rendering_pipeline.md §9

use std::collections::HashMap;

use glam::Mat4;
use postretro_entities::components::mesh::ActionLayer;
use postretro_model::ModelHandle;
use postretro_model::anim::{resolve_drawn_pose, sample_drawn_world};
use postretro_model::fade_store::{FadeOwner, FadePoseStore};
use postretro_model::sample_params::{FadeCaptures, MeshSampleParams};
use postretro_render_cpu::mesh_instances::{
    MeshInstanceInput, MeshPaletteCacheKey, MeshPresentation, MirrorReach,
};
use postretro_render_cpu::model_glow::PresentedGlow;

use super::action_layer;
use super::attachments::SocketPoseResolver;
use super::hit_zones::HitZoneStore;
use super::viewmodel_arms::{ArmsDraw, GripWeights, arms_instance, hand_targets, hold_sample};

/// A first-person weapon one frame draws.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ViewmodelDraw<'a> {
    pub(crate) model: &'a str,
    /// Camera, view feel and placement composed, in world space.
    pub(crate) transform: Mat4,
    /// Raw id of the entity the draw belongs to. A connected client's is its pawn
    /// until its inventory holds a weapon entity.
    pub(crate) seed: u32,
    /// The weapon's clip and fade, over its rest pose.
    pub(crate) action: ActionLayer,
    pub(crate) glow: Option<PresentedGlow>,
    /// The arms that hold it, where its player has any.
    pub(crate) arms: Option<ArmsDraw<'a>>,
}

/// A first-person weapon as this frame draws it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct PosedViewmodel<'a> {
    pub(crate) model: &'a ModelHandle,
    pub(crate) transform: Mat4,
    pub(crate) seed: u32,
    /// One model-space matrix per joint. Empty for a weapon that draws rigid.
    pub(crate) joints: &'a [Mat4],
}

impl PosedViewmodel<'_> {
    /// Where the weapon's `socket` is in its model space, moved by its clip.
    pub(crate) fn socket(&self, models: &HitZoneStore, socket: &str) -> Option<Mat4> {
        models.get(self.model)?.posed_socket(socket, self.joints)
    }
}

#[derive(Clone, Debug)]
struct Drawn {
    model: ModelHandle,
    transform: Mat4,
    seed: u32,
}

/// Resolves first-person weapons to their draw inputs.
#[derive(Clone, Debug, Default)]
pub(super) struct ViewmodelCollector {
    /// Each path's handle and number, kept so a steady frame allocates nothing.
    models: HashMap<String, (ModelHandle, u32)>,
    /// How many numbers were ever given. None is given twice, since the renderer's
    /// cached palettes may outlive `models`.
    numbered: u32,
    /// The one collected last.
    drawn: Option<Drawn>,
    joints: Vec<Mat4>,
    grip_weights: GripWeights,
}

impl ViewmodelCollector {
    /// Forget the level's models.
    pub(super) fn clear(&mut self) {
        self.models.clear();
        self.forget_fades();
        self.begin_frame();
    }

    /// Forget what the hands fade from. Goes with clearing the pose store.
    pub(super) fn forget_fades(&mut self) {
        self.grip_weights = GripWeights::default();
    }

    /// Draw nothing until a weapon is collected.
    pub(super) fn begin_frame(&mut self) {
        self.drawn = None;
        self.joints.clear();
    }

    /// Close a frame's collections, however many views they were for.
    pub(super) fn end_collection(&mut self) {
        self.grip_weights.end_collection();
    }

    /// The weapon collected last.
    pub(super) fn posed(&self) -> Option<PosedViewmodel<'_>> {
        let drawn = self.drawn.as_ref()?;
        Some(PosedViewmodel {
            model: &drawn.model,
            transform: drawn.transform,
            seed: drawn.seed,
            joints: &self.joints,
        })
    }

    /// `draw`'s instance. A model with a skin samples its action over its rest pose,
    /// afresh each frame, capturing in `fades` what an interrupted fade goes on from.
    /// Any other keeps the identity palette it sampled once.
    pub(super) fn collect(
        &mut self,
        draw: ViewmodelDraw<'_>,
        models: &HitZoneStore,
        fades: &mut FadePoseStore,
    ) -> MeshInstanceInput {
        let (handle, number) = self.numbered(draw.model);
        let fade_owner = FadeOwner::Viewmodel(draw.seed);
        self.joints.clear();
        let posed = SocketPoseResolver::new(models)
            .posed(&handle)
            .filter(|_| models.get(&handle).is_some_and(|model| model.skinned));
        let sample = match posed {
            Some(posed) => {
                let sample = MeshSampleParams {
                    action: action_layer::sample(draw.action),
                    ..MeshSampleParams::rest()
                };
                let captures = FadeCaptures {
                    action: action_layer::capture(draw.action),
                    ..FadeCaptures::default()
                };
                fades.collect(fade_owner, &sample, &captures, Some(posed));
                let posed = posed.for_owner(fade_owner);
                let pose = resolve_drawn_pose(&sample, fade_owner, posed.clips, fades);
                sample_drawn_world(posed, &pose, None, &mut self.joints);
                sample
            }
            None => MeshSampleParams::rigid(),
        };
        self.drawn = Some(Drawn {
            model: handle.clone(),
            transform: draw.transform,
            seed: draw.seed,
        });
        MeshInstanceInput {
            model: handle,
            transform: draw.transform,
            shadow_bias_scale: 1.0,
            fade_owner,
            palette_cache_key: MeshPaletteCacheKey::Viewmodel {
                holder: draw.seed,
                model: number,
            },
            sample,
            pose_inputs: None,
            resample: posed.is_some(),
            forward_visible: true,
            dynamic_shadow_visible: false,
            // The viewmodel never draws in the mirror (`rendering_pipeline.md`
            // §7.3a Content).
            mirror: MirrorReach::Hidden,
            glow: draw.glow,
            presentation: MeshPresentation::Viewmodel,
        }
    }

    /// The arms on the weapon just [`collect`](Self::collect)ed from the same `draw`.
    ///
    /// None for a weapon with no grip, nor for arms whose model is not loaded or has no
    /// `hold` clip.
    pub(super) fn collect_arms(
        &mut self,
        draw: ViewmodelDraw<'_>,
        models: &HitZoneStore,
    ) -> Option<MeshInstanceInput> {
        let arms = draw.arms?;
        let sample = hold_sample(models.get_by_name(arms.model)?, arms.hold_seconds)?;
        let clips = models
            .get_by_name(draw.model)
            .filter(|weapon| weapon.skinned)
            .map(|weapon| weapon.clips.as_slice())
            .unwrap_or_default();
        let on_grip = self.grip_weights.sample(draw.seed, clips, draw.action);
        let (model, number) = self.numbered(arms.model);
        let weapon = self.posed()?;
        let hands = hand_targets(&weapon, models, arms.from_weapon, on_grip)?;
        Some(arms_instance(&weapon, arms, model, number, sample, hands))
    }

    fn numbered(&mut self, model: &str) -> (ModelHandle, u32) {
        if let Some((handle, number)) = self.models.get(model) {
            return (handle.clone(), *number);
        }
        let handle = ModelHandle::from(model);
        let number = self.numbered;
        self.numbered += 1;
        self.models
            .insert(model.to_owned(), (handle.clone(), number));
        (handle, number)
    }
}

#[cfg(test)]
#[path = "viewmodel_render_tests.rs"]
mod tests;
