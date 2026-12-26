// The shared pose resolution: what draws with no action is what the unlayered
// samplers draw, bit for bit, on the palette and the socket pose alike.
// See: context/lib/rendering_pipeline.md §9 · entity_model.md §7b

use super::*;
use crate::anim::Loop;
use crate::anim::body_test_fixtures::*;
use crate::sample_params::{CaptureInstruction, FadeCaptures, MeshFade};

const OWNER: FadeOwner = FadeOwner::Entity(7);
const TAG: SnapshotTag = 42;
const WEIGHT: f32 = 0.3;

fn leg(clip_index: usize, time: f32) -> ClipSample {
    ClipSample {
        clip_index,
        time,
        loop_policy: Loop::Clamp,
    }
}

fn on_base(primary: ClipSample, from: Option<FadeSource>) -> MeshSampleParams {
    MeshSampleParams {
        primary,
        fade: from.map(|from| MeshFade {
            from,
            weight: WEIGHT,
        }),
        action: None,
    }
}

struct Body {
    skeleton: Skeleton,
    clips: Vec<AnimationClip>,
    stack: PoseModifierStack,
    mask: ActionLayerMask,
    store: FadePoseStore,
}

impl Body {
    /// Clip 0 is the base, clip 1 the action; a base snapshot is held under [`TAG`].
    fn new() -> Self {
        let mut body = Self {
            skeleton: body(),
            clips: vec![base_clip(), action_clip()],
            stack: PoseModifierStack::new(vec![split(), aim_bend(), foot_ik()]),
            mask: ActionLayerMask::from_upper_body(mask(&UPPER)),
            store: FadePoseStore::default(),
        };
        let mut store = FadePoseStore::default();
        store.collect(
            OWNER,
            &on_base(leg(0, 0.7), None),
            &FadeCaptures {
                base: Some(CaptureInstruction {
                    tag: TAG,
                    outgoing: FadeSource::Clip(leg(1, 0.9)),
                    incoming: leg(0, 0.2),
                    weight: 0.6,
                }),
                action: None,
            },
            Some(body.model()),
        );
        body.store = store;
        body
    }

    fn model(&self) -> PosedModel<'_> {
        PosedModel {
            skeleton: &self.skeleton,
            clips: &self.clips,
            pose_stack: &self.stack,
            action_mask: &self.mask,
        }
    }

    fn drawn(&self, params: &MeshSampleParams, inputs: Option<&PoseInputs>) -> Drawn {
        let pose = resolve_drawn_pose(params, OWNER, &self.clips, &self.store);
        let mut drawn = Drawn::default();
        sample_drawn_palette(self.model(), &pose, inputs, &mut drawn.palette);
        sample_drawn_world(self.model(), &pose, inputs, &mut drawn.world);
        drawn
    }

    fn cases(&self) -> [(&'static str, MeshSampleParams); 4] {
        let primary = leg(0, 0.7);
        [
            ("single clip", on_base(primary, None)),
            (
                "clip fade",
                on_base(primary, Some(FadeSource::Clip(leg(1, 0.4)))),
            ),
            (
                "snapshot fade",
                on_base(
                    primary,
                    Some(FadeSource::Snapshot {
                        tag: TAG,
                        fallback: leg(1, 0.4),
                    }),
                ),
            ),
            ("rest", MeshSampleParams::rest()),
        ]
    }

    /// What each case draws through the unlayered samplers.
    fn unlayered(&self, case: &str, inputs: Option<&PoseInputs>) -> Drawn {
        let (skeleton, stack) = (&self.skeleton, &self.stack);
        let mut drawn = Drawn::default();
        let Drawn { palette, world } = &mut drawn;
        let to = at(&self.clips[0], 0.7);
        let from = match case {
            "single clip" => {
                let clip = &self.clips[0];
                sample_clip_looped_modified(
                    clip,
                    skeleton,
                    0.7,
                    Loop::Clamp,
                    stack,
                    inputs,
                    palette,
                );
                sample_clip_looped_world_modified(
                    clip,
                    skeleton,
                    0.7,
                    Loop::Clamp,
                    stack,
                    inputs,
                    world,
                );
                return drawn;
            }
            "rest" => {
                match inputs {
                    Some(inputs) => {
                        sample_rest_pose_modified(skeleton, stack, inputs, palette);
                        sample_rest_pose_world_modified(skeleton, stack, inputs, world);
                    }
                    None => {
                        sample_rest_pose(skeleton, palette);
                        let still = AnimationClip::default();
                        sample_clip_looped_world_modified(
                            &still,
                            skeleton,
                            0.0,
                            Loop::Clamp,
                            stack,
                            None,
                            world,
                        );
                    }
                }
                return drawn;
            }
            "clip fade" => at(&self.clips[1], 0.4),
            _ => BlendSource::Snapshot(
                self.store
                    .matching(OWNER.layer(FadeLayer::Base), TAG)
                    .expect("the snapshot is held"),
            ),
        };
        sample_blended_modified(&from, &to, WEIGHT, skeleton, stack, inputs, palette);
        sample_blended_world_modified(&from, &to, WEIGHT, skeleton, stack, inputs, world);
        drawn
    }
}

#[derive(Debug, Default, PartialEq)]
struct Drawn {
    palette: Vec<BonePaletteEntry>,
    world: Vec<Mat4>,
}

impl Drawn {
    /// `==` on floats calls `-0.0` and `0.0` equal; the bits do not.
    fn bits(&self) -> Vec<u32> {
        let palette = self.palette.iter().flat_map(|entry| entry.matrix);
        let world = self.world.iter().flat_map(Mat4::to_cols_array_2d);
        palette.chain(world).flatten().map(f32::to_bits).collect()
    }
}

#[test]
fn a_body_with_no_action_draws_the_unlayered_samplers_bit_for_bit() {
    let body = Body::new();
    let aiming = aiming_on_a_step();
    for inputs in [None, Some(&aiming)] {
        for (case, params) in body.cases() {
            let drawn = body.drawn(&params, inputs);
            assert_eq!(drawn.palette.len(), JOINTS, "{case}");
            assert_eq!(
                drawn.bits(),
                body.unlayered(case, inputs).bits(),
                "{case}, aiming: {}",
                inputs.is_some()
            );
        }
    }
}

#[test]
fn a_layer_showing_only_the_base_draws_no_layer_bit_for_bit() {
    let body = Body::new();
    let aiming = aiming_on_a_step();
    let action = ActionSource::Clip(leg(1, 0.4));
    let missing = ActionSource::Clip(leg(9, 0.4));
    let base = ActionSource::Base;
    let layers = [
        ("faded out", action, base, 1.0),
        ("past its fade out", action, base, 1.5),
        ("not yet faded in", base, action, 0.0),
        ("before its fade in", base, action, -0.5),
        ("no weight", base, action, f32::NAN),
        ("nothing on either side", base, base, 0.5),
        ("a clip the model lacks", missing, missing, 0.5),
    ];
    for inputs in [None, Some(&aiming)] {
        for (case, params) in body.cases() {
            let alone = body.drawn(&params, inputs).bits();
            for (layer, from, to, weight) in layers {
                let layered = MeshSampleParams {
                    action: Some(ActionSample { from, to, weight }),
                    ..params
                };
                assert_eq!(
                    body.drawn(&layered, inputs).bits(),
                    alone,
                    "{case}, {layer}"
                );
            }
        }
    }
}

/// Each covered joint blends between the layer's two sides, and either side may be
/// the base pose.
#[test]
fn a_layer_blends_each_side_on_the_joints_it_covers() {
    let body = Body::new();
    let action = ActionSource::Clip(leg(1, 0.4));
    let spine_turn = |params: &MeshSampleParams| {
        let world = body.drawn(params, None).world;
        glam::Quat::from_mat4(&(world[HIPS].inverse() * world[SPINE]))
    };
    let held = on_base(leg(0, 0.7), None);
    let playing = |from, to, weight| MeshSampleParams {
        action: Some(ActionSample { from, to, weight }),
        ..held
    };
    let base_turn = spine_turn(&held);
    let action_turn = spine_turn(&playing(action, action, 1.0));
    assert!(base_turn.angle_between(action_turn) > 0.1);

    for (from, to, from_turn, to_turn) in [
        (ActionSource::Base, action, base_turn, action_turn),
        (action, ActionSource::Base, action_turn, base_turn),
    ] {
        let turn = spine_turn(&playing(from, to, 0.25));
        assert!(turn.angle_between(from_turn.slerp(to_turn, 0.25)) < 1.0e-3);
    }

    let legs = body.drawn(&playing(ActionSource::Base, action, 0.25), None);
    let alone = body.drawn(&held, None);
    for joint in LOWER {
        assert_eq!(legs.world[joint], alone.world[joint], "joint {joint}");
    }
}
