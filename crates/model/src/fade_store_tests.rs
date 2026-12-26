// Captured fades: an interrupted fade goes on from the drawn pose on either layer,
// bodies and layers keep their own captures, and entries live as long as a fade
// reads them.
// See: context/lib/rendering_pipeline.md §9

use glam::Mat4;

use super::*;
use crate::anim::body_test_fixtures::*;
use crate::anim::{
    ActionLayerMask, BasePose, BlendSource, Loop, resolve_drawn_pose, sample_drawn_world,
};
use crate::pose_modifier::PoseModifierStack;
use crate::sample_params::{ActionSample, ClipSample, MeshFade};
use crate::skeleton::{AnimationClip, Skeleton};

const PAWN: FadeOwner = FadeOwner::Entity(7);

struct Body {
    skeleton: Skeleton,
    clips: Vec<AnimationClip>,
    stack: PoseModifierStack,
    mask: ActionLayerMask,
}

impl Body {
    /// Three clips that turn every joint about an axis each, so any two disagree.
    fn new() -> Self {
        Self {
            skeleton: body(),
            clips: vec![
                turned_clip(glam::Vec3::Y, 0.05),
                turned_clip(glam::Vec3::Z, 0.2),
                turned_clip(glam::Vec3::X, 0.2),
            ],
            stack: PoseModifierStack::default(),
            mask: ActionLayerMask::from_upper_body(mask(&UPPER)),
        }
    }

    fn model(&self) -> PosedModel<'_> {
        PosedModel {
            skeleton: &self.skeleton,
            clips: &self.clips,
            pose_stack: &self.stack,
            action_mask: &self.mask,
        }
    }

    fn world(
        &self,
        store: &FadePoseStore,
        owner: FadeOwner,
        params: &MeshSampleParams,
    ) -> Vec<Mat4> {
        let mut world = Vec::new();
        sample_drawn_world(
            self.model(),
            &resolve_drawn_pose(params, owner, &self.clips, store),
            None,
            &mut world,
        );
        world
    }
}

fn leg(clip_index: usize, time: f32) -> ClipSample {
    ClipSample {
        clip_index,
        time,
        loop_policy: Loop::Clamp,
    }
}

fn still(clip_index: usize) -> ActionSource {
    ActionSource::Clip(leg(clip_index, 0.5))
}

fn base_of(primary: ClipSample, fade: Option<(FadeSource, f32)>) -> MeshSampleParams {
    MeshSampleParams {
        primary,
        fade: fade.map(|(from, weight)| MeshFade { from, weight }),
        action: None,
    }
}

/// A base fade out of the pose captured under `tag`, and its capture: halfway
/// between clips 0 and 1.
fn interrupted_base(tag: SnapshotTag) -> (MeshSampleParams, FadeCaptures) {
    (
        base_of(
            leg(2, 0.5),
            Some((
                FadeSource::Snapshot {
                    tag,
                    fallback: leg(1, 0.5),
                },
                0.25,
            )),
        ),
        FadeCaptures {
            base: Some(CaptureInstruction {
                tag,
                outgoing: FadeSource::Clip(leg(0, 0.5)),
                incoming: leg(1, 0.5),
                weight: 0.5,
            }),
            action: None,
        },
    )
}

/// An action fade out of the pose captured under `tag`, over a held base, and its
/// capture: clip 1 at three quarters over that base.
fn interrupted_action(tag: SnapshotTag) -> (MeshSampleParams, FadeCaptures) {
    let params = MeshSampleParams {
        action: Some(ActionSample {
            from: ActionSource::Snapshot {
                tag,
                fallback: Some(leg(1, 0.5)),
            },
            to: still(2),
            weight: 0.25,
        }),
        ..base_of(leg(0, 0.5), None)
    };
    let capture = ActionCapture {
        tag,
        previous: ActionSample {
            from: ActionSource::Base,
            to: still(1),
            weight: 0.75,
        },
    };
    let captures = FadeCaptures {
        base: None,
        action: Some(capture),
    };
    (params, captures)
}

fn matching(
    store: &FadePoseStore,
    owner: FadeOwner,
    layer: FadeLayer,
    tag: SnapshotTag,
) -> Option<&[LocalTrs]> {
    store.matching(owner.layer(layer), tag)
}

const STEP: f32 = 1.0 / 240.0;
const FADE: f32 = 0.2;
/// When each clip after the first enters, every one inside the last one's fade.
const ENTERS: [f32; 4] = [0.1, 0.2, 0.32, 0.4];

/// A clip `elapsed` into its entry. It starts midway, already well away from rest.
fn playing(clip_index: usize, elapsed: f32) -> ClipSample {
    leg(clip_index, 0.5 + 0.5 * elapsed)
}

fn weight_at(time: f32, entered: f32) -> f32 {
    ((time - entered) / FADE).clamp(0.0, 1.0)
}

/// The base layer switching 0 → 1 → 2 → 0 → 1, as the game describes it at `time`.
fn chained_base(time: f32) -> (MeshSampleParams, FadeCaptures) {
    let clip_of = |entry: usize| entry % 3;
    // How far a clip has played, given which entry started it.
    let played = |entry: usize, at: f32| {
        let entered = if entry == 0 { 0.0 } else { ENTERS[entry - 1] };
        playing(clip_of(entry), at - entered)
    };
    let source = |entry: usize, at: f32| {
        if entry == 1 {
            FadeSource::Clip(played(0, at))
        } else {
            FadeSource::Snapshot {
                tag: entry as SnapshotTag,
                fallback: played(entry - 1, ENTERS[entry - 1]),
            }
        }
    };
    let entry = ENTERS.iter().filter(|&&entered| entered <= time).count();
    if entry == 0 {
        return (base_of(played(0, time), None), FadeCaptures::default());
    }
    let entered = ENTERS[entry - 1];
    let params = base_of(
        played(entry, time),
        Some((source(entry, time), weight_at(time, entered))),
    );
    let capture = (entry > 1).then(|| CaptureInstruction {
        tag: entry as SnapshotTag,
        outgoing: source(entry - 1, entered),
        incoming: played(entry - 1, entered),
        weight: weight_at(entered, ENTERS[entry - 2]),
    });
    let captures = FadeCaptures {
        base: capture,
        action: None,
    };
    (params, captures)
}

/// The action layer over a moving base: clip 1 fades in, clip 2 interrupts it, clip
/// 1 again, then nothing.
fn chained_action(time: f32) -> (MeshSampleParams, FadeCaptures) {
    let clips = [None, Some(1), Some(2), Some(1), None];
    let side = |entry: usize, at: f32| {
        clips[entry].map_or(ActionSource::Base, |clip| {
            ActionSource::Clip(playing(clip, at - ENTERS[entry - 1]))
        })
    };
    let sample = |entry: usize, at: f32| ActionSample {
        from: if entry == 1 {
            ActionSource::Base
        } else {
            let fallback = clips[entry - 1].map(|clip| playing(clip, 0.0));
            ActionSource::Snapshot {
                tag: entry as SnapshotTag,
                fallback,
            }
        },
        to: side(entry, at),
        weight: weight_at(at, ENTERS[entry - 1]),
    };
    let entry = ENTERS.iter().filter(|&&entered| entered <= time).count();
    let base = base_of(playing(0, time), None);
    if entry == 0 {
        return (base, FadeCaptures::default());
    }
    let params = MeshSampleParams {
        action: Some(sample(entry, time)),
        ..base
    };
    let capture = (entry > 1).then(|| ActionCapture {
        tag: entry as SnapshotTag,
        previous: sample(entry - 1, ENTERS[entry - 1]),
    });
    let captures = FadeCaptures {
        base: None,
        action: capture,
    };
    (params, captures)
}

/// The furthest any joint's world matrix moves between two consecutive steps.
fn largest_step(frame: fn(f32) -> (MeshSampleParams, FadeCaptures), capturing: bool) -> f32 {
    let body = Body::new();
    let mut store = FadePoseStore::default();
    let mut last: Option<Vec<Mat4>> = None;
    let mut largest = 0.0_f32;
    let frames = ((ENTERS[3] + FADE + 0.05) / STEP) as usize;
    for index in 0..frames {
        let (params, captures) = frame(index as f32 * STEP);
        store.collect(PAWN, &params, &captures, capturing.then(|| body.model()));
        store.end_collection();
        let world = body.world(&store, PAWN, &params);
        if let Some(last) = &last {
            for (a, b) in last.iter().zip(&world) {
                let moved = (*a - *b).to_cols_array().map(f32::abs);
                largest = moved.into_iter().fold(largest, f32::max);
            }
        }
        last = Some(world);
    }
    largest
}

/// Four fades each cut into the one before, so every snapshot after the first is
/// itself blended out of one.
#[test]
fn an_interrupted_fade_continues_from_the_drawn_pose() {
    // A whole fade spans about a radian, so one step of it moves a joint by a
    // fortieth of that. The clips themselves move less.
    const SMOOTH: f32 = 0.05;
    for (layer, frame) in [
        ("base", chained_base as fn(f32) -> _),
        ("action", chained_action),
    ] {
        let step = largest_step(frame, true);
        assert!(step < SMOOTH, "{layer}: a joint jumped by {step}");
        // The bound tells a jump from a fade: without the captures, each interrupt
        // starts from a fallback clip nobody was drawing.
        let jump = largest_step(frame, false);
        assert!(jump > 2.0 * SMOOTH, "{layer}: no jump to catch, {jump}");
    }
}

#[test]
fn a_base_fade_and_an_action_fade_on_one_body_keep_their_own_captures() {
    let body = Body::new();
    let mut store = FadePoseStore::default();
    // The same tag on both layers: only the key tells them apart.
    let (base, base_capture) = interrupted_base(5);
    let (action, action_capture) = interrupted_action(5);
    let params = MeshSampleParams {
        action: action.action,
        ..base
    };
    let captures = FadeCaptures {
        base: base_capture.base,
        action: action_capture.action,
    };
    store.collect(PAWN, &params, &captures, Some(body.model()));
    store.end_collection();
    assert_eq!(store.len(), 2);

    let mut alone = FadePoseStore::default();
    alone.collect(PAWN, &base, &base_capture, Some(body.model()));
    assert_eq!(
        matching(&store, PAWN, FadeLayer::Base, 5),
        matching(&alone, PAWN, FadeLayer::Base, 5),
        "the base captures what it would without an action"
    );

    // The action froze clip 1 over this frame's base, itself out of a snapshot.
    let previous = MeshSampleParams {
        action: action_capture.action.map(|capture| capture.previous),
        ..base
    };
    let drawn = resolve_drawn_pose(&previous, PAWN, &body.clips, &alone);
    let mut composed = Vec::new();
    resolve_composed_locals(
        &drawn.base,
        drawn.action.as_ref(),
        &body.mask,
        &body.skeleton,
        &mut composed,
    );
    let captured = matching(&store, PAWN, FadeLayer::Action, 5).expect("captured");
    assert_eq!(captured, composed);
    assert!(matches!(
        drawn.base,
        BasePose::Fade {
            from: BlendSource::Snapshot(_),
            ..
        }
    ));
}

#[test]
fn a_body_sharing_the_viewmodel_seed_keeps_its_fade() {
    let body = Body::new();
    let viewmodel = FadeOwner::Viewmodel(7);
    let (pawn_draws, pawn_captures) = interrupted_action(1);
    let (mut hands_draw, mut hands_capture) = interrupted_action(2);
    let previous = &mut hands_capture.action.as_mut().expect("captures").previous;
    previous.to = still(2);
    hands_draw.primary = leg(1, 0.9);

    let mut apart = FadePoseStore::default();
    apart.collect(PAWN, &pawn_draws, &pawn_captures, Some(body.model()));
    let pawn_alone = body.world(&apart, PAWN, &pawn_draws);

    for viewmodel_first in [false, true] {
        let mut store = FadePoseStore::default();
        let mut bodies = [
            (PAWN, pawn_draws, pawn_captures),
            (viewmodel, hands_draw, hands_capture),
        ];
        if viewmodel_first {
            bodies.reverse();
        }
        for (owner, params, captures) in &bodies {
            store.collect(*owner, params, captures, Some(body.model()));
        }
        store.end_collection();
        assert_eq!(store.len(), 2);
        assert_eq!(body.world(&store, PAWN, &pawn_draws), pawn_alone);
        assert_ne!(
            matching(&store, viewmodel, FadeLayer::Action, 2),
            matching(&store, PAWN, FadeLayer::Action, 1),
        );
    }
}

/// A chain's middle is lost with the body out of sight: the next capture and the
/// fades alike read fallbacks until one lands.
#[test]
fn a_culled_body_returns_on_its_fallbacks() {
    let body = Body::new();
    let mut store = FadePoseStore::default();
    let near = |a: &[Mat4], b: &[Mat4]| {
        a.iter()
            .zip(b)
            .all(|(a, b): (&Mat4, &Mat4)| a.abs_diff_eq(*b, 1.0e-6))
    };

    let (base, _) = interrupted_base(1);
    let snapped = base_of(leg(2, 0.5), Some((FadeSource::Clip(leg(1, 0.5)), 0.25)));
    let (action, _) = interrupted_action(1);
    let on_fallback = MeshSampleParams {
        action: action.action.map(|action| ActionSample {
            from: still(1),
            ..action
        }),
        ..action
    };
    let mut over_base = action;
    over_base.action.as_mut().expect("plays").from = ActionSource::Snapshot {
        tag: 1,
        fallback: None,
    };
    let mut from_base = over_base;
    from_base.action.as_mut().expect("plays").from = ActionSource::Base;
    for (missed, stands_in) in [
        (base, snapped),
        (action, on_fallback),
        (over_base, from_base),
    ] {
        store.collect(PAWN, &missed, &FadeCaptures::default(), Some(body.model()));
        store.end_collection();
        assert!(near(
            &body.world(&store, PAWN, &missed),
            &body.world(&store, PAWN, &stands_in)
        ));
    }

    // Seen again, the capture is made afresh, its own lost link read as a fallback.
    let (_, mut captures) = interrupted_base(3);
    let chained = |outgoing| CaptureInstruction {
        outgoing,
        ..interrupted_base(3).1.base.expect("captures")
    };
    let lost = FadeSource::Snapshot {
        tag: 2,
        fallback: leg(0, 0.5),
    };
    captures.base = Some(chained(lost));
    store.collect(PAWN, &base, &captures, Some(body.model()));
    let mut unbroken = FadePoseStore::default();
    captures.base = Some(chained(FadeSource::Clip(leg(0, 0.5))));
    unbroken.collect(PAWN, &base, &captures, Some(body.model()));
    assert!(matching(&store, PAWN, FadeLayer::Base, 3).is_some());
    assert_eq!(
        matching(&store, PAWN, FadeLayer::Base, 3),
        matching(&unbroken, PAWN, FadeLayer::Base, 3)
    );
}

#[test]
fn a_capture_supersedes_the_one_it_chains_from() {
    let body = Body::new();
    let mut store = FadePoseStore::default();
    let (params, captures) = interrupted_base(1);
    store.collect(PAWN, &params, &captures, Some(body.model()));
    let first = matching(&store, PAWN, FadeLayer::Base, 1)
        .expect("captured")
        .to_vec();
    store.end_collection();

    let (next, mut captures) = interrupted_base(2);
    captures.base = Some(CaptureInstruction {
        tag: 2,
        outgoing: FadeSource::Snapshot {
            tag: 1,
            fallback: leg(2, 0.5),
        },
        incoming: leg(2, 0.5),
        weight: 0.25,
    });
    store.collect(PAWN, &next, &captures, Some(body.model()));
    let mut expected = Vec::new();
    capture_blend(
        &BlendSource::Snapshot(&first),
        &at(&body.clips[2], 0.5),
        0.25,
        &body.skeleton,
        &mut expected,
    );
    assert_eq!(matching(&store, PAWN, FadeLayer::Base, 2), Some(&*expected));
    assert!(matching(&store, PAWN, FadeLayer::Base, 1).is_none());
    assert_eq!(store.len(), 1);
}

/// The game re-emits a capture for as long as the fade runs, and a ghost emits its
/// entity's again. Whatever they say, the first pose under a tag stands.
#[test]
fn a_repeated_capture_keeps_the_first_pose() {
    let body = Body::new();
    let mut store = FadePoseStore::default();
    for (layer, (params, captures)) in [
        (FadeLayer::Base, interrupted_base(1)),
        (FadeLayer::Action, interrupted_action(1)),
    ] {
        store.collect(PAWN, &params, &captures, Some(body.model()));
        let first = matching(&store, PAWN, layer, 1).expect("captured").to_vec();
        let mut again = captures;
        if let Some(capture) = &mut again.base {
            capture.weight = 0.9;
        }
        if let Some(capture) = &mut again.action {
            capture.previous.weight = 0.2;
        }
        store.collect(PAWN, &params, &again, Some(body.model()));
        assert_eq!(matching(&store, PAWN, layer, 1), Some(&*first));
    }
}

#[test]
fn an_entry_lives_while_a_collected_body_fades_out_of_it() {
    let body = Body::new();
    let model = || Some(body.model());
    let mut store = FadePoseStore::default();
    let stays = FadeOwner::Entity(1);
    let leaves = FadeOwner::Entity(2);
    let fades = [interrupted_base(1), interrupted_action(1)];
    for owner in [stays, leaves] {
        for (params, captures) in &fades {
            store.collect(owner, params, captures, model());
        }
    }
    store.end_collection();
    assert_eq!(store.len(), 4);

    // One body is culled. The other is redrawn from an earlier frame's sample.
    for (params, _) in &fades {
        store.keep(stays, params);
    }
    store.end_collection();
    assert_eq!(store.len(), 2);
    assert!(matching(&store, leaves, FadeLayer::Base, 1).is_none());
    assert!(matching(&store, stays, FadeLayer::Base, 1).is_some());

    // Its base fade ends, then its action's.
    store.keep(stays, &fades[1].0);
    store.end_collection();
    assert!(matching(&store, stays, FadeLayer::Base, 1).is_none());
    assert!(matching(&store, stays, FadeLayer::Action, 1).is_some());
    let steady = base_of(leg(0, 0.5), None);
    store.collect(stays, &steady, &FadeCaptures::default(), model());
    store.end_collection();
    assert!(store.is_empty());

    for (params, captures) in &fades {
        store.collect(stays, params, captures, model());
    }
    store.clear();
    assert!(store.is_empty(), "a level change empties the store");
}

/// The next capture fills the buffer the last one left.
#[test]
fn a_retired_buffer_is_captured_into_again() {
    let body = Body::new();
    let mut store = FadePoseStore::default();
    let buffer = |store: &FadePoseStore, tag| {
        matching(store, PAWN, FadeLayer::Base, tag)
            .expect("captured")
            .as_ptr()
    };
    let (params, captures) = interrupted_base(1);
    store.collect(PAWN, &params, &captures, Some(body.model()));
    let first = buffer(&store, 1);
    store.end_collection();
    store.end_collection();
    assert!(store.is_empty());
    let (params, captures) = interrupted_base(2);
    store.collect(PAWN, &params, &captures, Some(body.model()));
    assert_eq!(buffer(&store, 2), first);
}
