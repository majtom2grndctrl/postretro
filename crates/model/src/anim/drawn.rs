// The one resolution of a body's sample params into the pose it draws, read by the
// skinning palette and by whatever is mounted on the body.
// See: context/lib/rendering_pipeline.md §9 · entity_model.md §7b

use glam::Mat4;
use postretro_foundation::PoseInputs;

use crate::BonePaletteEntry;
use crate::fade_store::{FadeLayer, FadeOwner, FadePoseStore};
use crate::pose_modifier::PoseModifierStack;
use crate::sample_params::{
    ActionSample, ActionSource, ClipSample, FadeSource, MeshSampleParams, SnapshotTag,
};
use crate::skeleton::{AnimationClip, Skeleton};

use super::compose::compose_world_pose;
use super::layer::{ActionLayerMask, ActionPose, BasePose, sample_layered, sample_layered_world};
use super::types::{BlendSource, LocalTrs};
use super::{
    sample_blended_modified, sample_blended_world_modified, sample_clip_looped_modified,
    sample_clip_looped_world_modified, sample_rest_pose, sample_rest_pose_modified,
    sample_rest_pose_world_modified,
};

/// The model data a body is posed from. Each model cache lends its own.
#[derive(Clone, Copy)]
pub struct PosedModel<'a> {
    pub skeleton: &'a Skeleton,
    pub clips: &'a [AnimationClip],
    pub pose_stack: &'a PoseModifierStack,
    pub action_mask: &'a ActionLayerMask,
}

impl PosedModel<'_> {
    /// The model as an action of `owner` covers it. A viewmodel has no base layer:
    /// its action is its whole pose, whatever joints its model tags.
    pub fn for_owner(self, owner: FadeOwner) -> Self {
        static EVERY_JOINT: ActionLayerMask = ActionLayerMask::every_joint();
        match owner {
            FadeOwner::Entity(_) => self,
            FadeOwner::Viewmodel(_) => Self {
                action_mask: &EVERY_JOINT,
                ..self
            },
        }
    }
}

/// A body's pose ahead of its pose modifiers, resolved to what is sampled.
pub struct DrawnPose<'a> {
    pub base: BasePose<'a>,
    /// `None` when no action shows: none plays, or its drawn side is the base
    /// pose. Such a body takes the unlayered samplers.
    pub action: Option<ActionPose<'a>>,
}

/// A layer that changes nothing, for the one base pose with no unlayered sampler.
const BASE_ALONE: ActionPose<'static> = ActionPose {
    from: None,
    to: None,
    weight: 0.0,
};

/// Resolve `params` for `owner` against its model's clips and captured fades.
///
/// An unresolved primary stands at rest. A side of the base fade that resolves to
/// nothing leaves the primary alone, and one of the action leaves the base pose; a
/// missed snapshot reads its fallback.
pub fn resolve_drawn_pose<'a>(
    params: &MeshSampleParams,
    owner: FadeOwner,
    clips: &'a [AnimationClip],
    store: &'a FadePoseStore,
) -> DrawnPose<'a> {
    DrawnPose {
        base: resolve_base(params, owner, clips, store),
        action: params
            .action
            .as_ref()
            .and_then(|action| resolve_action(action, owner, clips, store)),
    }
}

pub(crate) fn resolve_clip<'a>(
    sample: &ClipSample,
    clips: &'a [AnimationClip],
) -> Option<BlendSource<'a>> {
    clips.get(sample.clip_index).map(|clip| BlendSource::Clip {
        clip,
        time: sample.time,
        loop_policy: sample.loop_policy,
    })
}

pub(crate) fn resolve_fade_source<'a>(
    source: &FadeSource,
    owner: FadeOwner,
    clips: &'a [AnimationClip],
    store: &'a FadePoseStore,
) -> Option<BlendSource<'a>> {
    match source {
        FadeSource::Clip(leg) => resolve_clip(leg, clips),
        FadeSource::Snapshot { tag, fallback } => {
            captured(store, owner, FadeLayer::Base, *tag).or_else(|| resolve_clip(fallback, clips))
        }
    }
}

fn captured(
    store: &FadePoseStore,
    owner: FadeOwner,
    layer: FadeLayer,
    tag: SnapshotTag,
) -> Option<BlendSource<'_>> {
    store
        .matching(owner.layer(layer), tag)
        .map(|pose: &[LocalTrs]| BlendSource::Snapshot(pose))
}

pub(crate) fn resolve_base<'a>(
    params: &MeshSampleParams,
    owner: FadeOwner,
    clips: &'a [AnimationClip],
    store: &'a FadePoseStore,
) -> BasePose<'a> {
    if params.is_rest_pose() {
        return BasePose::Single(BlendSource::Rest);
    }
    let to = resolve_clip(&params.primary, clips).unwrap_or(BlendSource::Rest);
    let Some(fade) = params.fade else {
        return BasePose::Single(to);
    };
    match resolve_fade_source(&fade.from, owner, clips, store) {
        Some(from) => BasePose::Fade {
            from,
            to,
            weight: fade.weight,
        },
        None => BasePose::Single(to),
    }
}

pub(crate) fn resolve_action<'a>(
    action: &ActionSample,
    owner: FadeOwner,
    clips: &'a [AnimationClip],
    store: &'a FadePoseStore,
) -> Option<ActionPose<'a>> {
    let side = |source: &ActionSource| match source {
        ActionSource::Base => None,
        ActionSource::Clip(leg) => resolve_clip(leg, clips),
        ActionSource::Snapshot { tag, fallback } => captured(store, owner, FadeLayer::Action, *tag)
            .or_else(|| {
                fallback
                    .as_ref()
                    .and_then(|fallback| resolve_clip(fallback, clips))
            }),
    };
    let pose = ActionPose {
        from: side(&action.from),
        to: side(&action.to),
        weight: action.weight,
    };
    let shows = if pose.weight >= 1.0 {
        pose.to.is_some()
    } else if pose.weight > 0.0 {
        pose.from.is_some() || pose.to.is_some()
    } else {
        pose.from.is_some()
    };
    shows.then_some(pose)
}

/// Sample `pose` with `model`'s modifiers into the skinning palette.
pub fn sample_drawn_palette(
    model: PosedModel<'_>,
    pose: &DrawnPose<'_>,
    inputs: Option<&PoseInputs>,
    out: &mut Vec<BonePaletteEntry>,
) {
    let PosedModel {
        skeleton,
        pose_stack,
        action_mask,
        ..
    } = model;
    if let Some(action) = &pose.action {
        sample_layered(
            &pose.base,
            action,
            action_mask,
            skeleton,
            pose_stack,
            inputs,
            out,
        );
        return;
    }
    match &pose.base {
        BasePose::Single(BlendSource::Clip {
            clip,
            time,
            loop_policy,
        }) => sample_clip_looped_modified(
            clip,
            skeleton,
            *time,
            *loop_policy,
            pose_stack,
            inputs,
            out,
        ),
        BasePose::Single(BlendSource::Snapshot(_)) => sample_layered(
            &pose.base,
            &BASE_ALONE,
            action_mask,
            skeleton,
            pose_stack,
            inputs,
            out,
        ),
        BasePose::Single(BlendSource::Rest) => match inputs.filter(|_| !pose_stack.is_empty()) {
            Some(inputs) => sample_rest_pose_modified(skeleton, pose_stack, inputs, out),
            None => sample_rest_pose(skeleton, out),
        },
        BasePose::Fade { from, to, weight } => {
            sample_blended_modified(from, to, *weight, skeleton, pose_stack, inputs, out);
        }
    }
}

/// [`sample_drawn_palette`] composed to each joint's model-space world transform
/// (PRE-inverse-bind), for placing what is mounted on the drawn body.
pub fn sample_drawn_world(
    model: PosedModel<'_>,
    pose: &DrawnPose<'_>,
    inputs: Option<&PoseInputs>,
    out: &mut Vec<Mat4>,
) {
    let PosedModel {
        skeleton,
        pose_stack,
        action_mask,
        ..
    } = model;
    if let Some(action) = &pose.action {
        sample_layered_world(
            &pose.base,
            action,
            action_mask,
            skeleton,
            pose_stack,
            inputs,
            out,
        );
        return;
    }
    match &pose.base {
        BasePose::Single(BlendSource::Clip {
            clip,
            time,
            loop_policy,
        }) => sample_clip_looped_world_modified(
            clip,
            skeleton,
            *time,
            *loop_policy,
            pose_stack,
            inputs,
            out,
        ),
        BasePose::Single(BlendSource::Snapshot(_)) => sample_layered_world(
            &pose.base,
            &BASE_ALONE,
            action_mask,
            skeleton,
            pose_stack,
            inputs,
            out,
        ),
        BasePose::Single(BlendSource::Rest) => match inputs.filter(|_| !pose_stack.is_empty()) {
            Some(inputs) => sample_rest_pose_world_modified(skeleton, pose_stack, inputs, out),
            None => compose_world_pose(skeleton, out, |_, joint| {
                BlendSource::Rest.local_at(0, &joint.rest_local).to_mat4()
            }),
        },
        BasePose::Fade { from, to, weight } => {
            sample_blended_world_modified(from, to, *weight, skeleton, pose_stack, inputs, out);
        }
    }
}

#[cfg(test)]
#[path = "drawn_tests.rs"]
mod tests;
