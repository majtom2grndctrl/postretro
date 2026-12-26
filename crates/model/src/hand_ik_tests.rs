// Tests: which arms resolve, and what the solve does with a grip near, far and out of
// reach.
// See: context/lib/testing_guide.md

use glam::Mat4;
use postretro_foundation::PoseInputs;
use proptest::prelude::*;

use super::*;
use crate::pose_modifier::apply_pose_modifier_stack;
use crate::skeleton::{Joint, RestLocal};

const ROOT: usize = 0;
const UPPER: usize = 1;
const TWIST: usize = 2;
const FOREARM: usize = 3;
const HAND: usize = 4;
const FINGER: usize = 5;
const PALM: usize = 6;
const PARENTS: [Option<usize>; 7] = [
    None,
    Some(ROOT),
    Some(UPPER),
    Some(TWIST),
    Some(FOREARM),
    Some(HAND),
    Some(HAND),
];

const CHAIN: ArmChain = ArmChain {
    upper: UPPER,
    forearm: FOREARM,
    hand: HAND,
    palm: PALM,
};

fn skeleton() -> Skeleton {
    let joints = PARENTS.map(|parent| Joint {
        parent,
        inverse_bind: Mat4::IDENTITY.to_cols_array_2d(),
        rest_local: RestLocal::default(),
    });
    Skeleton::new(joints.to_vec()).unwrap()
}

/// A bent arm on a turned shoulder, with a joint between its bones and a palm turned
/// in its hand.
fn hold() -> Vec<LocalTrs> {
    let local = |translation: Vec3, turn: Vec3| LocalTrs {
        translation,
        rotation: Quat::from_scaled_axis(turn),
        scale: Vec3::ONE,
    };
    vec![
        local(Vec3::new(0.1, 0.2, -0.1), Vec3::new(0.2, 0.4, 0.1)),
        local(Vec3::new(0.3, -0.1, 0.0), Vec3::new(-0.3, 0.2, 0.6)),
        local(Vec3::new(0.2, 0.0, 0.0), Vec3::new(0.3, 0.0, 0.0)),
        local(Vec3::new(0.3, 0.0, 0.0), Vec3::new(0.1, 1.1, 0.0)),
        local(Vec3::new(0.4, 0.0, 0.0), Vec3::new(0.0, 0.3, 0.2)),
        local(Vec3::new(0.1, 0.0, 0.0), Vec3::new(0.0, 0.0, 0.5)),
        local(Vec3::new(0.08, 0.01, 0.0), Vec3::new(0.7, 0.0, 0.9)),
    ]
}

fn pose(locals: &[LocalTrs]) -> [(Vec3, Quat); 7] {
    std::array::from_fn(|joint| joint_model_transform(&skeleton(), locals, joint))
}

/// The left arm solved for `target`, through the stack the samplers run.
fn solved(target: HandTarget) -> Vec<LocalTrs> {
    let stack = PoseModifierStack::new(vec![ModifierEntry {
        mask: JointMask::new(),
        modifier: PoseModifier::HandIk {
            arms: [Some(CHAIN), None],
        },
    }]);
    let inputs = PoseInputs {
        // The right hand has a target and no arm.
        hands: [target, target],
        ..PoseInputs::default()
    };
    let mut locals = hold();
    apply_pose_modifier_stack(&stack, &inputs, &skeleton(), &mut locals);
    locals
}

/// The palm target that asks the wrist to be `wrist`, the palm turned as `rotation`.
fn asking(wrist: Vec3, rotation: Quat) -> HandTarget {
    let palm = hold()[PALM];
    let hand = rotation * palm.rotation.inverse();
    HandTarget {
        position: wrist + hand * palm.translation,
        rotation,
        weight: 1.0,
    }
}

fn bones(pose: &[(Vec3, Quat); 7]) -> [f32; 2] {
    let [_, (shoulder, _), _, (elbow, _), (wrist, _), ..] = *pose;
    [(elbow - shoulder).length(), (wrist - elbow).length()]
}

/// The normal of the plane the elbow bends in.
fn bend_axis(pose: &[(Vec3, Quat); 7]) -> Vec3 {
    let shoulder = pose[UPPER].0;
    let to_wrist = pose[HAND].0 - shoulder;
    to_wrist.cross(pose[FOREARM].0 - shoulder).normalize()
}

const CLOSE: f32 = 2.0e-5;

/// A wrist this far from the shoulder, as a share of the way from the near limit (0)
/// to full reach (1).
fn distances() -> impl Strategy<Value = f32> {
    let [upper, forearm] = bones(&pose(&hold()));
    let (near, full) = ((upper - forearm).abs(), upper + forearm);
    prop_oneof![
        Just(0.0),
        0.0..near,
        Just(near),
        near..full,
        Just(full),
        full..full * 1.01,
        full..100.0_f32,
    ]
}

proptest! {
    #[test]
    fn any_grip_distance_gives_finite_unstretched_arms(
        distance in distances(),
        toward in (-3.2_f32..3.2, -1.6_f32..1.6),
        turned in (-3.2_f32..3.2, -1.6_f32..1.6, -3.2_f32..3.2),
        weight in prop_oneof![Just(1.0_f32), 0.0_f32..1.0],
    ) {
        let direction = Quat::from_rotation_y(toward.0) * Quat::from_rotation_x(toward.1) * Vec3::Z;
        let rotation = Quat::from_rotation_y(turned.0)
            * Quat::from_rotation_x(turned.1)
            * Quat::from_rotation_z(turned.2);
        let held = pose(&hold());
        let shoulder = held[UPPER].0;
        let target = asking(shoulder + direction * distance, rotation);

        let locals = solved(HandTarget { weight, ..target });
        prop_assert!(locals.iter().all(|local| local.rotation.is_finite()));
        let drawn = pose(&locals);
        let ([upper, forearm], lengths) = (bones(&held), bones(&drawn));
        prop_assert!((lengths[0] - upper).abs() < CLOSE && (lengths[1] - forearm).abs() < CLOSE);
        prop_assert!((drawn[UPPER].0 - shoulder).length() < CLOSE);
        if weight < 1.0 {
            return Ok(());
        }

        // The hand is turned as asked however far off it is.
        prop_assert!(drawn[PALM].1.dot(rotation).abs() > 1.0 - 1.0e-5);
        let (near, full) = ((upper - forearm).abs(), upper + forearm);
        let reach = (drawn[HAND].0 - shoulder).length();
        if (near + IK_EPS..=full - IK_EPS).contains(&distance) {
            prop_assert!((drawn[PALM].0 - target.position).length() < CLOSE);
        } else if distance > near + IK_EPS {
            let short = shoulder + direction * (full - IK_EPS);
            prop_assert!((drawn[HAND].0 - short).length() < CLOSE, "short of it, on its line");
            let bones = [
                drawn[FOREARM].0 - shoulder,
                drawn[HAND].0 - drawn[FOREARM].0,
            ];
            for bone in bones {
                prop_assert!(bone.normalize().dot(direction) > 0.999, "straight toward it");
            }
        } else {
            prop_assert!((reach - (near + IK_EPS)).abs() < CLOSE, "as folded as it goes");
        }
    }
}

/// The elbow stays in the plane it bends in on the `hold` pose, carried with the arm.
#[test]
fn the_elbow_keeps_the_bend_plane_of_the_hold_pose() {
    let held = pose(&hold());
    let (shoulder, axis) = (held[UPPER].0, bend_axis(&held));
    let to_wrist = held[HAND].0 - shoulder;
    let turned = held[PALM].1;

    for share in [0.5, 0.8, 1.05] {
        let drawn = pose(&solved(asking(shoulder + to_wrist * share, turned)));
        assert!(bend_axis(&drawn).dot(axis) > 0.9999, "at {share}");
    }
    // Swung within the plane, and across it.
    let across = axis.cross(to_wrist.normalize());
    for (about, kept) in [
        (axis, axis),
        (across, Quat::from_axis_angle(across, 0.7) * axis),
    ] {
        let wrist = shoulder + Quat::from_axis_angle(about, 0.7) * to_wrist;
        let drawn = pose(&solved(asking(wrist, turned)));
        assert!(bend_axis(&drawn).dot(kept) > 0.9999);
    }
    // Straight behind has no shortest turn; the elbow turns over in its own plane.
    let drawn = pose(&solved(asking(shoulder - to_wrist, turned)));
    assert!((drawn[HAND].0 - (shoulder - to_wrist)).length() < CLOSE);
    assert!(bend_axis(&drawn).dot(axis) > 0.99);
}

#[test]
fn a_hand_goes_between_hold_and_its_grip_with_its_weight() {
    let held = pose(&hold());
    let wrist = held[UPPER].0 + Vec3::new(0.2, -0.3, -0.5);
    let target = asking(wrist, Quat::from_rotation_y(0.8));
    let at = |weight| solved(HandTarget { weight, ..target });

    assert_eq!(at(0.0), hold());
    assert_eq!(at(f32::NAN), hold());
    assert_eq!(at(2.0), at(1.0));
    let mut last = held[PALM].0;
    for step in 1..=100 {
        let palm = pose(&at(step as f32 / 100.0))[PALM].0;
        assert!((palm - last).length() < 0.03, "at step {step}");
        last = palm;
    }
    assert!((last - target.position).length() < CLOSE);

    // Only the arm turns: its fingers, and the joint between its bones, stay.
    let (grip, hold) = (at(1.0), hold());
    for joint in [ROOT, TWIST, FINGER, PALM] {
        assert_eq!(grip[joint], hold[joint]);
    }

    let nowhere = [
        HandTarget {
            position: Vec3::splat(f32::NAN),
            ..target
        },
        HandTarget {
            rotation: Quat::from_xyzw(f32::NAN, 0.0, 0.0, 1.0),
            ..target
        },
    ];
    for target in nowhere {
        assert_eq!(solved(target), hold);
    }
}

#[test]
fn a_side_missing_any_part_has_no_arm() {
    let mask = |joints: &[usize]| {
        let mut mask = JointMask::new();
        for &joint in joints {
            assert!(mask.insert(joint));
        }
        mask
    };
    let whole = PoseMaskSet {
        arms: [mask(&[UPPER, FOREARM]); 2],
        // The fingers may be tagged with their hand.
        hands: [mask(&[HAND, FINGER]); 2],
        ..PoseMaskSet::default()
    };
    let socket = |binding: SocketBinding| {
        let palms = PALM_SOCKETS.map(|palm| (palm.to_owned(), SocketBinding::SkinnedJoint(PALM)));
        let mut sockets = HashMap::from(palms);
        sockets.insert(PALM_SOCKETS[1].to_owned(), binding);
        sockets
    };
    let arms = |masks: &PoseMaskSet, sockets: &HashMap<String, SocketBinding>| {
        let mut stack = PoseModifierStack::default();
        if let Some(entry) = resolve_hand_ik(&skeleton(), masks, sockets) {
            stack.push(entry);
        }
        stack.arm_chains()
    };
    let palms = socket(SocketBinding::SkinnedJoint(PALM));
    assert_eq!(arms(&whole, &palms), [Some(CHAIN); 2]);

    // The other side solves on, whatever the right one lacks.
    let left = [Some(CHAIN), None];
    let mut one_bone = whole;
    one_bone.arms[1] = mask(&[FOREARM]);
    assert_eq!(arms(&one_bone, &palms), left);
    let mut no_hand = whole;
    no_hand.hands[1] = JointMask::new();
    assert_eq!(arms(&no_hand, &palms), left);
    let mut no_palm = palms.clone();
    no_palm.remove(PALM_SOCKETS[1]);
    assert_eq!(arms(&whole, &no_palm), left);
    for elsewhere in [
        SocketBinding::SkinnedJoint(FOREARM),
        SocketBinding::RigidRest(Mat4::IDENTITY),
    ] {
        assert_eq!(arms(&whole, &socket(elsewhere)), left);
    }

    let untagged = PoseMaskSet::default();
    assert!(resolve_hand_ik(&skeleton(), &untagged, &palms).is_none());
}
