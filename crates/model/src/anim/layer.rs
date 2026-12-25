// Action layer: one masked clip over the base pose, composed on local TRS ahead of
// the pose modifiers.
// See: context/lib/rendering_pipeline.md §9 · entity_model.md §7b

use glam::Mat4;
use postretro_foundation::PoseInputs;

use crate::BonePaletteEntry;
use crate::pose_modifier::{JointMask, PoseModifierStack, apply_pose_modifier_stack};
use crate::skeleton::Skeleton;

use super::BLEND_LOCAL_SCRATCH;
use super::blend::{blend_local, resolve_blend_into};
use super::compose::{compose_palette, compose_world_pose};
use super::types::{BlendSource, LocalTrs};

/// The joints an action layer covers on one model: those tagged `upperBody`, or
/// every joint of a model that tags none.
///
/// Both model caches derive it from the loader's masks once, so the drawn palette
/// and the socket pose cannot disagree about it. The default covers every joint.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ActionLayerMask {
    upper_body: JointMask,
}

impl ActionLayerMask {
    pub fn from_upper_body(upper_body: JointMask) -> Self {
        Self { upper_body }
    }

    pub fn covers(&self, joint_index: usize) -> bool {
        self.upper_body.is_empty() || self.upper_body.contains(joint_index)
    }
}

/// The pose an action layer covers: what an instance draws with no action.
pub enum BasePose<'a> {
    Single(BlendSource<'a>),
    /// A crossfade: `weight` `0.0` → `from`, `1.0` → `to`.
    Fade {
        from: BlendSource<'a>,
        to: BlendSource<'a>,
        weight: f32,
    },
}

impl BasePose<'_> {
    fn resolve_into(&self, skeleton: &Skeleton, out: &mut Vec<LocalTrs>) {
        match self {
            // Not a blend with itself: the blend renormalizes rotations, and the
            // joints outside the mask must match the unlayered samplers exactly.
            Self::Single(source) => {
                out.clear();
                out.reserve(skeleton.joints.len());
                for (i, joint) in skeleton.joints.iter().enumerate() {
                    out.push(source.local_at(i, &joint.rest_local));
                }
            }
            Self::Fade { from, to, weight } => {
                resolve_blend_into(from, to, *weight, skeleton, out);
            }
        }
    }
}

/// What an action layer plays over the base pose, and at what share of it.
pub struct ActionPose<'a> {
    pub source: BlendSource<'a>,
    /// `0.0` → the base pose, `1.0` → the action.
    pub weight: f32,
}

/// Lay `action` over the base locals of the joints `mask` covers. Runs before the
/// pose modifiers, which then aim, split and plant the composed pose.
fn compose_action_layer(
    locals: &mut [LocalTrs],
    action: &ActionPose<'_>,
    mask: &ActionLayerMask,
    skeleton: &Skeleton,
) {
    if action.weight <= 0.0 {
        return;
    }
    for (i, (local, joint)) in locals.iter_mut().zip(&skeleton.joints).enumerate() {
        if !mask.covers(i) {
            continue;
        }
        let layered = action.source.local_at(i, &joint.rest_local);
        *local = if action.weight >= 1.0 {
            layered
        } else {
            blend_local(*local, layered, action.weight)
        };
    }
}

fn resolve_layered_locals(
    base: &BasePose<'_>,
    action: &ActionPose<'_>,
    mask: &ActionLayerMask,
    skeleton: &Skeleton,
    stack: &PoseModifierStack,
    inputs: Option<&PoseInputs>,
    locals: &mut Vec<LocalTrs>,
) {
    base.resolve_into(skeleton, locals);
    compose_action_layer(locals, action, mask, skeleton);
    if let Some(inputs) = inputs.filter(|_| !stack.is_empty()) {
        apply_pose_modifier_stack(stack, inputs, skeleton, locals);
    }
}

/// Sample a base pose under an action layer, apply the modifier stack, then
/// compose the skinning palette.
///
/// Callers take this path only while an action plays; without one the unlayered
/// samplers run. Reuses the blend scratch, so steady state allocates nothing.
pub fn sample_layered(
    base: &BasePose<'_>,
    action: &ActionPose<'_>,
    mask: &ActionLayerMask,
    skeleton: &Skeleton,
    stack: &PoseModifierStack,
    inputs: Option<&PoseInputs>,
    out: &mut Vec<BonePaletteEntry>,
) {
    BLEND_LOCAL_SCRATCH.with(|cell| {
        let mut locals = cell.borrow_mut();
        resolve_layered_locals(base, action, mask, skeleton, stack, inputs, &mut locals);
        compose_palette(skeleton, out, |i, _joint| locals[i].to_mat4());
    });
}

/// [`sample_layered`] composed to each joint's model-space world transform
/// (PRE-inverse-bind), for placing what is mounted on the drawn body.
pub fn sample_layered_world(
    base: &BasePose<'_>,
    action: &ActionPose<'_>,
    mask: &ActionLayerMask,
    skeleton: &Skeleton,
    stack: &PoseModifierStack,
    inputs: Option<&PoseInputs>,
    out: &mut Vec<Mat4>,
) {
    BLEND_LOCAL_SCRATCH.with(|cell| {
        let mut locals = cell.borrow_mut();
        resolve_layered_locals(base, action, mask, skeleton, stack, inputs, &mut locals);
        compose_world_pose(skeleton, out, |i, _joint| locals[i].to_mat4());
    });
}

#[cfg(test)]
#[path = "layer_tests.rs"]
mod tests;
