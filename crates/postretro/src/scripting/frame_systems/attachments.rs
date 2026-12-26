// Attachment draw-input emission and game-side socket-pose sampling.
// See: context/lib/rendering_pipeline.md §9

use std::collections::HashMap;

use glam::Mat4;
use postretro_entities::PoseInputs;
use postretro_entities::components::mesh::{AttachmentBinding, MeshAttachment};
use postretro_model::ModelHandle;
use postretro_model::anim::{PosedModel, resolve_drawn_pose, sample_drawn_world};
use postretro_model::fade_store::{FadeOwner, FadePoseStore};
use postretro_model::sample_params::MeshSampleParams;
use postretro_render_cpu::mesh_instances::{
    MeshInstanceInput, MeshPaletteCacheKey, MeshPresentation, MirrorReach,
};
use postretro_render_cpu::model_glow::PresentedGlow;

use super::hit_zones::HitZoneStore;

/// Read-only access to the model data needed to reproduce the renderer's
/// modifier-applied world pose for a holder socket. It deliberately reads the
/// same retained skeleton, clips, and pose stack as the palette path.
pub(crate) struct SocketPoseResolver<'a> {
    models: Option<&'a HitZoneStore>,
}

fn attachment_model_handle(handles: &mut HashMap<String, ModelHandle>, model: &str) -> ModelHandle {
    if let Some(handle) = handles.get(model) {
        return handle.clone();
    }
    let handle = ModelHandle::from(model);
    handles.insert(model.to_owned(), handle.clone());
    handle
}

impl<'a> SocketPoseResolver<'a> {
    pub(crate) fn new(models: &'a HitZoneStore) -> Self {
        Self {
            models: Some(models),
        }
    }

    #[cfg(test)]
    pub(crate) fn empty() -> Self {
        Self { models: None }
    }

    /// What `handle`'s body is posed from, or `None` for a model never loaded here.
    pub(crate) fn posed(&self, handle: &ModelHandle) -> Option<PosedModel<'a>> {
        let model = self.models?.get(handle)?;
        Some(PosedModel {
            skeleton: &model.skeleton,
            clips: &model.clips,
            pose_stack: &model.pose_stack,
            action_mask: &model.action_mask,
        })
    }
}

/// The body a holder's skinned mounts hang from, exactly as it is drawn.
pub(crate) struct HolderPose<'a> {
    pub(crate) model: &'a ModelHandle,
    pub(crate) sample: MeshSampleParams,
    pub(crate) pose_inputs: Option<PoseInputs>,
    /// Whose captured poses in `fades` the sample reads. The collector captures
    /// this frame's before it emits the mounts.
    pub(crate) owner: FadeOwner,
    pub(crate) fades: &'a FadePoseStore,
}

/// Emit attachment draw inputs for one already-collected holder.
///
/// Every attachment inherits the holder's cull decision, its mirror reach
/// included. Skinned bindings share a single modifier-applied world-pose
/// sample; rigid bindings consume their load-resolved rest matrix directly. No
/// attachment independently looks up its socket table or cell. `glow_of` answers
/// by attachment index.
#[allow(clippy::too_many_arguments)]
pub(crate) fn emit_for_holder(
    instances: &mut Vec<MeshInstanceInput>,
    world_pose: &mut Vec<Mat4>,
    attachment_handles: &mut HashMap<String, ModelHandle>,
    resolver: &SocketPoseResolver<'_>,
    holder: HolderPose<'_>,
    holder_transform: Mat4,
    holder_shadow_bias_scale: f32,
    holder_seed: u32,
    forward_visible: bool,
    dynamic_shadow_visible: bool,
    mirror: MirrorReach,
    attachments: &[MeshAttachment],
    glow_of: impl Fn(usize) -> Option<PresentedGlow>,
) -> bool {
    if attachments.is_empty() {
        return false;
    }

    let mut has_skinned_binding = false;
    let mut sampled_world_pose = None;

    for (attachment_index, attachment) in attachments.iter().enumerate() {
        let socket_matrix = match attachment.binding {
            AttachmentBinding::Skinned(joint) => {
                has_skinned_binding = true;
                let sampled = *sampled_world_pose.get_or_insert_with(|| {
                    sample_modified_world_pose(resolver, &holder, world_pose)
                });
                sampled.then(|| world_pose.get(joint).copied()).flatten()
            }
            AttachmentBinding::Rigid(matrix) => Some(matrix),
            AttachmentBinding::Unresolved => None,
        };
        let Some(socket_matrix) = socket_matrix else {
            continue;
        };

        instances.push(MeshInstanceInput {
            model: attachment_model_handle(attachment_handles, attachment.model.as_str()),
            transform: holder_transform * socket_matrix,
            shadow_bias_scale: holder_shadow_bias_scale,
            // Attachment props never capture snapshots or sample clips. Their
            // cache identity is distinct from the holder; the fade owner is
            // irrelevant because `sample` never contains a fade.
            fade_owner: holder.owner,
            palette_cache_key: MeshPaletteCacheKey::Attachment {
                holder: holder_seed,
                attachment_index,
            },
            sample: MeshSampleParams::rigid(),
            pose_inputs: None,
            // The renderer samples the one-entry identity palette on its first
            // cache miss, then reuses it; rigid props never need pose updates.
            resample: false,
            forward_visible,
            dynamic_shadow_visible,
            mirror,
            glow: glow_of(attachment_index),
            presentation: MeshPresentation::World,
        });
    }

    has_skinned_binding
}

/// Sample a holder's modifier-applied world pose as its body draws it: the same
/// params, captured fades and pose resolution the skinning palette takes.
fn sample_modified_world_pose(
    resolver: &SocketPoseResolver<'_>,
    pose: &HolderPose<'_>,
    out: &mut Vec<Mat4>,
) -> bool {
    let Some(model) = resolver.posed(pose.model) else {
        return false;
    };
    let drawn = resolve_drawn_pose(&pose.sample, pose.owner, model.clips, pose.fades);
    sample_drawn_world(model, &drawn, pose.pose_inputs.as_ref(), out);
    true
}
