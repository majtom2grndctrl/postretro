// Palette sampling for an instance whose body plays an action over its base pose.
// See: context/lib/rendering_pipeline.md §9 · entity_model.md §7b

use postretro_model::BonePaletteEntry;
use postretro_model::anim::{ActionLayerMask, ActionPose, BasePose, BlendSource, sample_layered};
use postretro_model::pose_modifier::PoseModifierStack;
use postretro_model::sample_params::{FadeSource, MeshSampleParams};
use postretro_model::skeleton::{AnimationClip, Skeleton};

use super::pose::{InstancePoseSample, SnapshotStore, clip_blend_source};

/// The action `params` layers over its base pose, or `None` when it plays none or
/// names a clip the model lacks.
pub(super) fn action_pose<'a>(
    params: &MeshSampleParams,
    resolve_clip: &impl Fn(usize) -> Option<&'a AnimationClip>,
) -> Option<ActionPose<'a>> {
    let action = params.action?;
    Some(ActionPose {
        source: clip_blend_source(&action.clip, resolve_clip)?.as_blend_source(),
        weight: action.weight,
    })
}

/// Sample `instance` with `action` over the pose it would draw without one.
#[allow(clippy::too_many_arguments)]
pub(super) fn sample_layered_instance<'a>(
    instance: &InstancePoseSample<'_>,
    action: &ActionPose<'_>,
    mask: &ActionLayerMask,
    skeleton: &Skeleton,
    pose_stack: &PoseModifierStack,
    store: &SnapshotStore,
    resolve_clip: &impl Fn(usize) -> Option<&'a AnimationClip>,
    out: &mut Vec<BonePaletteEntry>,
) {
    sample_layered(
        &base_pose(instance, store, resolve_clip),
        action,
        mask,
        skeleton,
        pose_stack,
        instance.pose_inputs,
        out,
    );
}

/// The base pose by the unlayered path's rules: an unresolved primary stands at
/// rest, and a missed snapshot degrades to its fallback clip.
fn base_pose<'s, 'a: 's>(
    instance: &InstancePoseSample<'_>,
    store: &'s SnapshotStore,
    resolve_clip: &impl Fn(usize) -> Option<&'a AnimationClip>,
) -> BasePose<'s> {
    let to = clip_blend_source(&instance.params.primary, resolve_clip)
        .map_or(BlendSource::Rest, |primary| primary.as_blend_source());
    let Some(fade) = instance.params.fade else {
        return BasePose::Single(to);
    };
    let clip = |leg| clip_blend_source(leg, resolve_clip).map(|source| source.as_blend_source());
    let from = match &fade.from {
        FadeSource::Clip(leg) => clip(leg),
        FadeSource::Snapshot { tag, fallback } => store
            .matching(instance.seed, *tag)
            .map(BlendSource::Snapshot)
            .or_else(|| clip(fallback)),
    };
    match from {
        Some(from) => BasePose::Fade {
            from,
            to,
            weight: fade.weight,
        },
        None => BasePose::Single(to),
    }
}
