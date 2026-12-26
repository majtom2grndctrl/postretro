// Action layer composition: which joints take the action, and that modifiers run
// over the composed pose.
// See: context/lib/rendering_pipeline.md §9 · entity_model.md §7b

use postretro_foundation::PoseInputs;

use super::*;
use crate::anim::body_test_fixtures::*;
use crate::anim::{
    Loop, sample_blended_modified, sample_clip_looped, sample_clip_looped_modified,
    sample_clip_looped_world_modified,
};
fn locals_of(source: &BlendSource<'_>, skeleton: &Skeleton) -> Vec<LocalTrs> {
    skeleton
        .joints
        .iter()
        .enumerate()
        .map(|(i, joint)| source.local_at(i, &joint.rest_local))
        .collect()
}

fn world_of(locals: &[LocalTrs], skeleton: &Skeleton) -> Vec<Mat4> {
    let mut world = Vec::new();
    compose_world_pose(skeleton, &mut world, |i, _| locals[i].to_mat4());
    world
}

fn layered_world(
    mask: &ActionLayerMask,
    weight: f32,
    stack: &PoseModifierStack,
    inputs: Option<&PoseInputs>,
) -> Vec<Mat4> {
    let (base, action) = (base_clip(), action_clip());
    let mut world = Vec::new();
    sample_layered_world(
        &BasePose::Single(at(&base, 0.7)),
        &ActionPose {
            from: None,
            to: Some(at(&action, 0.4)),
            weight,
        },
        mask,
        &body(),
        stack,
        inputs,
        &mut world,
    );
    world
}

#[test]
fn modifiers_run_over_the_composed_pose() {
    let skeleton = body();
    let upper = ActionLayerMask::from_upper_body(mask(&UPPER));
    let inputs = aiming_on_a_step();
    let entries = [split(), aim_bend(), foot_ik()];
    let stack = PoseModifierStack::new(entries.to_vec());

    let (base, action) = (base_clip(), action_clip());
    let mut by_hand = locals_of(&at(&base, 0.7), &skeleton);
    let action_locals = locals_of(&at(&action, 0.4), &skeleton);
    for joint in UPPER {
        by_hand[joint] = action_locals[joint];
    }
    apply_pose_modifier_stack(&stack, &inputs, &skeleton, &mut by_hand);

    let drawn = layered_world(&upper, 1.0, &stack, Some(&inputs));
    assert_eq!(drawn, world_of(&by_hand, &skeleton));

    // Each modifier shows in that pose, so none was skipped or overwritten.
    for (dropped, joint) in [(0, HAND), (1, HAND), (2, FOOT)] {
        let mut rest = entries.to_vec();
        rest.remove(dropped);
        let without = layered_world(&upper, 1.0, &PoseModifierStack::new(rest), Some(&inputs));
        assert!(
            !drawn[joint].abs_diff_eq(without[joint], 1.0e-2),
            "modifier {dropped} moves joint {joint}"
        );
    }

    let mut palette = Vec::new();
    sample_layered(
        &BasePose::Single(at(&base, 0.7)),
        &ActionPose {
            from: None,
            to: Some(at(&action, 0.4)),
            weight: 1.0,
        },
        &upper,
        &skeleton,
        &stack,
        Some(&inputs),
        &mut palette,
    );
    for (i, (entry, joint)) in palette.iter().zip(&skeleton.joints).enumerate() {
        let skinning = drawn[i] * Mat4::from_cols_array_2d(&joint.inverse_bind);
        assert_eq!(entry.matrix, skinning.to_cols_array_2d(), "joint {i}");
    }
}

#[test]
fn an_untagged_model_takes_the_action_on_every_joint() {
    let skeleton = body();
    let untagged = ActionLayerMask::from_upper_body(JointMask::new());

    let drawn = layered_world(&untagged, 1.0, &PoseModifierStack::default(), None);

    let action = action_clip();
    let alone = world_of(&locals_of(&at(&action, 0.4), &skeleton), &skeleton);
    assert_eq!(drawn, alone);
    assert_eq!(untagged, ActionLayerMask::default());
}

#[test]
fn joints_outside_the_mask_keep_their_unlayered_pose_exactly() {
    let skeleton = body();
    let upper = ActionLayerMask::from_upper_body(mask(&UPPER));
    let inputs = aiming_on_a_step();
    let stack = PoseModifierStack::new(vec![split(), aim_bend(), foot_ik()]);

    let base = base_clip();
    let mut unlayered = Vec::new();
    sample_clip_looped_world_modified(
        &base,
        &skeleton,
        0.7,
        Loop::Clamp,
        &stack,
        Some(&inputs),
        &mut unlayered,
    );
    let drawn = layered_world(&upper, 1.0, &stack, Some(&inputs));
    for joint in LOWER {
        assert_eq!(drawn[joint], unlayered[joint], "joint {joint}");
    }
    assert!(!drawn[HAND].abs_diff_eq(unlayered[HAND], 1.0e-2));
}

#[test]
fn a_layer_weight_runs_from_the_base_pose_to_the_action() {
    let skeleton = body();
    let upper = ActionLayerMask::from_upper_body(mask(&UPPER));
    let none = PoseModifierStack::default();
    let (base, action) = (base_clip(), action_clip());
    let spine_turn = |weight| {
        let world = layered_world(&upper, weight, &none, None);
        (world[HIPS].inverse() * world[SPINE])
            .to_scale_rotation_translation()
            .1
    };
    let base_turn = locals_of(&at(&base, 0.7), &skeleton)[SPINE].rotation;
    let action_turn = locals_of(&at(&action, 0.4), &skeleton)[SPINE].rotation;

    assert!(spine_turn(0.0).angle_between(base_turn) < 1.0e-3);
    assert!(spine_turn(0.5).angle_between(base_turn.slerp(action_turn, 0.5)) < 1.0e-3);
    assert!(spine_turn(1.0).angle_between(action_turn) < 1.0e-3);
}

#[test]
fn a_fading_base_keeps_fading_under_the_action() {
    let skeleton = body();
    let upper = ActionLayerMask::from_upper_body(mask(&UPPER));
    let none = PoseModifierStack::default();
    let (base, action) = (base_clip(), action_clip());
    let mut faded = Vec::new();
    sample_blended_modified(
        &BlendSource::Rest,
        &at(&base, 0.7),
        0.3,
        &skeleton,
        &none,
        None,
        &mut faded,
    );
    let mut alone = Vec::new();
    sample_clip_looped(&action, &skeleton, 0.4, Loop::Clamp, &mut alone);

    let mut drawn = Vec::new();
    sample_layered(
        &BasePose::Fade {
            from: BlendSource::Rest,
            to: at(&base, 0.7),
            weight: 0.3,
        },
        &ActionPose {
            from: None,
            to: Some(at(&action, 0.4)),
            weight: 1.0,
        },
        &upper,
        &skeleton,
        &none,
        None,
        &mut drawn,
    );
    for joint in LOWER {
        assert_eq!(drawn[joint], faded[joint], "joint {joint}");
    }
    assert_ne!(drawn[HAND], faded[HAND]);
    assert_ne!(drawn[HAND], alone[HAND]);
}

/// The rest of the frame's bodies sample as they always have between two layered
/// ones: the scratch they share carries nothing over.
#[test]
fn layered_sampling_reuses_its_buffers_and_leaves_no_trace() {
    let skeleton = body();
    let upper = ActionLayerMask::from_upper_body(mask(&UPPER));
    let inputs = aiming_on_a_step();
    let stack = PoseModifierStack::new(vec![split(), aim_bend(), foot_ik()]);
    let (base, action) = (base_clip(), action_clip());
    let plain = || {
        let mut palette = Vec::new();
        sample_clip_looped_modified(
            &base,
            &skeleton,
            0.7,
            Loop::Clamp,
            &stack,
            Some(&inputs),
            &mut palette,
        );
        palette
    };
    let before = plain();

    let mut out = Vec::new();
    let mut layered = || {
        sample_layered(
            &BasePose::Single(at(&base, 0.7)),
            &ActionPose {
                from: None,
                to: Some(at(&action, 0.4)),
                weight: 1.0,
            },
            &upper,
            &skeleton,
            &stack,
            Some(&inputs),
            &mut out,
        );
        (out.clone(), out.as_ptr(), out.capacity())
    };
    let first = layered();
    for _ in 0..4 {
        assert_eq!(layered(), first);
    }
    assert_eq!(plain(), before);
}
