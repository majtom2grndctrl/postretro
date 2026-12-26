// First-person hand IK: which joints make up each arm, and the solve that puts a
// palm on a grip.
// See: context/lib/rendering_pipeline.md §9

use std::collections::HashMap;

use glam::{Mat3, Quat, Vec3};
use postretro_foundation::HandTarget;

use crate::anim::LocalTrs;
use crate::gltf_loader::{PoseMaskSet, SocketBinding};
use crate::pose_modifier::{
    IK_EPS, JointMask, ModifierEntry, PoseModifier, PoseModifierStack, chain_parent, clamped_reach,
    joint_model_transform, stable_straight_chain_bend_axis,
};
use crate::skeleton::Skeleton;

/// The palm sockets, left then right.
const PALM_SOCKETS: [&str; 2] = ["palm_l", "palm_r"];

/// How near opposite two directions are before the turn between them needs an axis
/// named for it.
const OPPOSITE_DOT: f32 = -1.0 + 1.0e-6;

/// One arm's joints, from the shoulder out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArmChain {
    /// The upper arm, which turns about the shoulder.
    pub upper: usize,
    pub forearm: usize,
    pub hand: usize,
    /// The hand itself or a joint under it. This is what meets a target.
    pub palm: usize,
}

impl PoseModifierStack {
    /// The arms this stack can solve, left then right.
    pub fn arm_chains(&self) -> [Option<ArmChain>; 2] {
        let mut entries = self.entries().iter();
        entries
            .find_map(|entry| match entry.modifier {
                PoseModifier::HandIk { arms } => Some(arms),
                _ => None,
            })
            .unwrap_or_default()
    }
}

/// The hand IK of a model that tags an arm whole: two arm bones, a hand and a palm
/// socket. A side short of any of them has no chain.
pub(crate) fn resolve_hand_ik(
    skeleton: &Skeleton,
    masks: &PoseMaskSet,
    sockets: &HashMap<String, SocketBinding>,
) -> Option<ModifierEntry> {
    let arms = [0, 1].map(|side| {
        resolve_arm(
            skeleton,
            masks.arms[side],
            masks.hands[side],
            sockets.get(PALM_SOCKETS[side])?,
        )
    });
    arms.iter().any(Option::is_some).then(|| ModifierEntry {
        mask: JointMask::new(),
        modifier: PoseModifier::HandIk { arms },
    })
}

fn resolve_arm(
    skeleton: &Skeleton,
    arm: JointMask,
    hand: JointMask,
    palm: &SocketBinding,
) -> Option<ArmChain> {
    let SocketBinding::SkinnedJoint(palm) = *palm else {
        return None;
    };
    let joint_count = skeleton.joints.len();
    // Parents come first, so this is the wrist even where the fingers are tagged.
    let hand = hand.iter().next().filter(|&hand| hand < joint_count)?;
    let forearm = chain_parent(skeleton, arm, hand, joint_count)?;
    let upper = chain_parent(skeleton, arm, forearm, joint_count)?;
    let mut above = Some(palm);
    while let Some(joint) = above.filter(|&joint| joint != hand) {
        above = skeleton.joints.get(joint)?.parent;
    }
    above.map(|hand| ArmChain {
        upper,
        forearm,
        hand,
        palm,
    })
}

/// Solve each arm for its own target.
pub(crate) fn apply_hand_ik(
    arms: &[Option<ArmChain>; 2],
    targets: &[HandTarget; 2],
    skeleton: &Skeleton,
    locals: &mut [LocalTrs],
) {
    let joint_count = locals.len().min(skeleton.joints.len());
    for (arm, target) in arms.iter().zip(targets) {
        // Also false for a weight that is no number.
        let asked = target.weight > 0.0;
        let Some(arm) = arm.filter(|_| asked) else {
            continue;
        };
        let joints = [arm.upper, arm.forearm, arm.hand];
        if arm.palm >= joint_count || joints.iter().any(|&joint| joint >= joint_count) {
            continue;
        }
        let Some(solved) = solve_arm(arm, target, skeleton, locals) else {
            continue;
        };
        for (joint, solved) in joints.into_iter().zip(solved) {
            let local = &mut locals[joint].rotation;
            // Turning each joint, and not moving the target, keeps the hand on an
            // arc about its own elbow and shoulder.
            *local = if target.weight >= 1.0 {
                solved
            } else {
                local.slerp(solved, target.weight).normalize()
            };
        }
    }
}

/// The local rotations of the upper arm, forearm and hand that put the palm on
/// `target`, or `None` where there is nothing sound to solve.
///
/// The elbow stays in the plane it bends in on the sampled pose, carried along by the
/// shortest turn that points the arm at the target. A target out of reach is met as
/// far as the bones go, the hand still turned as asked.
///
/// The leg solve turns by joint angles, and shares only the limits: an angle taken from
/// a cosine is too coarse near a straight arm to hold a palm on its grip.
fn solve_arm(
    arm: ArmChain,
    target: &HandTarget,
    skeleton: &Skeleton,
    locals: &[LocalTrs],
) -> Option<[Quat; 3]> {
    let turned = target.rotation.length_squared();
    if !target.position.is_finite() || !turned.is_finite() || turned < IK_EPS {
        return None;
    }
    let (shoulder, upper_rot) = joint_model_transform(skeleton, locals, arm.upper);
    let (elbow, forearm_rot) = joint_model_transform(skeleton, locals, arm.forearm);
    let (wrist, hand_rot) = joint_model_transform(skeleton, locals, arm.hand);
    let (palm, palm_rot) = joint_model_transform(skeleton, locals, arm.palm);

    // The palm is fixed in the hand, so its target is the hand's.
    let hand_target_rot = (target.rotation.normalize() * palm_rot.inverse() * hand_rot).normalize();
    let wrist_target = target.position - hand_target_rot * (hand_rot.inverse() * (palm - wrist));

    let upper_len = (elbow - shoulder).length();
    let forearm_len = (wrist - elbow).length();
    let to_target = wrist_target - shoulder;
    let reach = clamped_reach(upper_len, forearm_len, to_target.length())?;

    let upper_dir = (elbow - shoulder) / upper_len;
    // A hand sampled or asked for on the shoulder points nowhere.
    let sampled_dir = direction(wrist - shoulder).unwrap_or(upper_dir);
    let target_dir = direction(to_target).unwrap_or(sampled_dir);

    let bend = sampled_dir.cross(upper_dir);
    let bend_axis = if bend.length_squared() > IK_EPS * IK_EPS {
        bend.normalize()
    } else {
        stable_straight_chain_bend_axis(sampled_dir)
    };
    let swing = if sampled_dir.dot(target_dir) < OPPOSITE_DOT {
        Quat::from_axis_angle(bend_axis, std::f32::consts::PI)
    } else {
        Quat::from_rotation_arc(sampled_dir, target_dir)
    };
    let target_axis = swing * bend_axis;

    // The elbow sits this far along the line to the wrist, and off it.
    let along = (upper_len * upper_len + reach * reach - forearm_len * forearm_len) / (2.0 * reach);
    let off = (upper_len * upper_len - along * along).max(0.0).sqrt();
    let to_elbow = target_dir * along + target_axis.cross(target_dir) * off;
    let to_wrist = target_dir * reach;

    let upper_turn = turn(elbow - shoulder, bend_axis, to_elbow, target_axis);
    let forearm_turn = turn(wrist - elbow, bend_axis, to_wrist - to_elbow, target_axis);

    // A joint's parent moves with the bone above it, whatever joints lie between.
    let parent_rot = |rot: Quat, joint: usize| rot * locals[joint].rotation.inverse();
    let upper_parent = parent_rot(upper_rot, arm.upper);
    let forearm_parent = upper_turn * parent_rot(forearm_rot, arm.forearm);
    let hand_parent = forearm_turn * parent_rot(hand_rot, arm.hand);
    let solved = [
        upper_parent.inverse() * (upper_turn * upper_rot),
        forearm_parent.inverse() * (forearm_turn * forearm_rot),
        hand_parent.inverse() * hand_target_rot,
    ]
    .map(Quat::normalize);
    solved.iter().all(|rot| rot.is_finite()).then_some(solved)
}

fn direction(offset: Vec3) -> Option<Vec3> {
    let length = offset.length();
    (length > IK_EPS).then(|| offset / length)
}

/// The turn that takes a bone along `from` in the plane about `from_axis` to one along
/// `to` in the plane about `to_axis`.
fn turn(from: Vec3, from_axis: Vec3, to: Vec3, to_axis: Vec3) -> Quat {
    let frame = |bone: Vec3, axis: Vec3| {
        let bone = bone.normalize();
        let side = bone.cross(axis).normalize();
        Mat3::from_cols(bone, side.cross(bone), side)
    };
    Quat::from_mat3(&(frame(to, to_axis) * frame(from, from_axis).transpose()))
}

#[cfg(test)]
#[path = "hand_ik_tests.rs"]
mod tests;
