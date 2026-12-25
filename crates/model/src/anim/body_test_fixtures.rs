// A small legged body with a masked upper half, and clips that move every joint.
// See: context/lib/rendering_pipeline.md §9 · entity_model.md §7b

use glam::{Mat4, Quat, Vec3};
use postretro_foundation::PoseInputs;
use postretro_foundation::pose::FootProbe;

use super::{BlendSource, Loop};
use crate::pose_modifier::{JointMask, LegChain, ModifierEntry, PoseModifier};
use crate::skeleton::{AnimationClip, Interp, Joint, JointTracks, RestLocal, Skeleton, Track};

pub(crate) const HIPS: usize = 0;
pub(crate) const SPINE: usize = 1;
pub(crate) const HAND: usize = 2;
pub(crate) const THIGH: usize = 3;
pub(crate) const KNEE: usize = 4;
pub(crate) const FOOT: usize = 5;
pub(crate) const JOINTS: usize = 6;
pub(crate) const UPPER: [usize; 2] = [SPINE, HAND];
pub(crate) const LOWER: [usize; 4] = [HIPS, THIGH, KNEE, FOOT];

pub(crate) fn mask(joints: &[usize]) -> JointMask {
    let mut mask = JointMask::new();
    for &joint in joints {
        assert!(mask.insert(joint));
    }
    mask
}

/// Hips a metre up, a spine with a hand on it, and one slightly bent leg whose
/// foot rests on the ground.
pub(crate) fn body() -> Skeleton {
    let joint = |parent, translation: [f32; 3]| Joint {
        parent,
        inverse_bind: Mat4::from_translation(Vec3::new(0.3, -0.7, 0.1)).to_cols_array_2d(),
        rest_local: RestLocal {
            translation: Vec3::from_array(translation),
            ..RestLocal::default()
        },
    };
    Skeleton {
        joints: vec![
            joint(None, [0.0, 1.0, 0.0]),
            joint(Some(HIPS), [0.0, 0.3, 0.0]),
            joint(Some(SPINE), [0.0, 0.4, 0.3]),
            joint(Some(HIPS), [0.1, 0.0, 0.0]),
            joint(Some(THIGH), [0.0, -0.5, 0.05]),
            joint(Some(KNEE), [0.0, -0.5, -0.05]),
        ],
    }
}

/// Every joint turned by its own angle about `axis`, so no two joints and no two
/// clips agree.
pub(crate) fn turned_clip(axis: Vec3, step: f32) -> AnimationClip {
    let joints = (0..JOINTS)
        .map(|joint| JointTracks {
            rotation: Track::new(
                vec![0.0, 1.0],
                vec![
                    Quat::IDENTITY,
                    Quat::from_axis_angle(axis, step * (joint + 1) as f32),
                ],
                Interp::Linear,
            )
            .expect("two finite keys build"),
            ..JointTracks::default()
        })
        .collect();
    AnimationClip {
        duration: 1.0,
        joints,
        ..AnimationClip::default()
    }
}

pub(crate) fn base_clip() -> AnimationClip {
    turned_clip(Vec3::Y, 0.03)
}

pub(crate) fn action_clip() -> AnimationClip {
    turned_clip(Vec3::Z, 0.2)
}

pub(crate) fn at(clip: &AnimationClip, time: f32) -> BlendSource<'_> {
    BlendSource::Clip {
        clip,
        time,
        loop_policy: Loop::Clamp,
    }
}

pub(crate) fn split() -> ModifierEntry {
    ModifierEntry {
        mask: mask(&UPPER),
        modifier: PoseModifier::UpperLowerSplit {
            lower_body_mask: mask(&LOWER),
        },
    }
}

pub(crate) fn aim_bend() -> ModifierEntry {
    ModifierEntry {
        mask: mask(&[SPINE]),
        modifier: PoseModifier::AimPitchBend {
            bend_weights: vec![1.0],
        },
    }
}

pub(crate) fn foot_ik() -> ModifierEntry {
    ModifierEntry {
        mask: JointMask::new(),
        modifier: PoseModifier::FootIk {
            legs: vec![LegChain {
                chain_mask: mask(&[THIGH, KNEE, FOOT]),
                foot_joint: FOOT,
            }],
        },
    }
}

/// Aiming up and off the heading, with the ground risen under the foot.
pub(crate) fn aiming_on_a_step() -> PoseInputs {
    let mut inputs = PoseInputs {
        aim_pitch: 0.4,
        aim_yaw: 0.6,
        heading_yaw: 0.1,
        foot_count: 1,
        ..PoseInputs::default()
    };
    inputs.feet[0] = FootProbe {
        contact_height: 0.12,
        normal: Vec3::Y,
        hit: true,
    };
    inputs
}
