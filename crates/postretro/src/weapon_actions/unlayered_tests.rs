// A body whose weapon has no clips, against the samplers that drew every body
// before weapon clips did: restated here on the kernels alone, so nothing between
// the pawn and its palette can drift unseen.
// See: context/lib/rendering_pipeline.md §9

use glam::{Mat4, Vec3};
use postretro_entities::components::mesh::MeshComponent;
use postretro_entities::components::wieldable_state::WieldableState;
use postretro_entities::{PoseInputs, Transform};
use postretro_foundation::WeaponClipAction;
use postretro_model::anim::{
    BlendSource, LocalTrs, capture_blend, sample_blended_modified, sample_blended_world,
    sample_blended_world_modified, sample_clip_looped_modified, sample_clip_looped_world,
    sample_clip_looped_world_modified,
};
use postretro_model::gltf_loader::LoadedModel;
use postretro_model::sample_params::{
    CaptureInstruction, ClipSample, FadeSource, MeshSampleParams, SnapshotTag, instance_phase,
};
use postretro_model::{BonePaletteEntry, skeleton::AnimationClip};
use postretro_renderer::sample_palette_for_test;
use postretro_sim::scripting_systems::mesh_anim::animate_entity;
use postretro_sim::scripting_systems::muzzle_pose::{ClipPose, MuzzleMount, posed_muzzle_world};

use super::dev_body_test_fixtures::{AT_TICK, DevBody, Move, TICK, aiming_on_a_step};
use super::machine_test_fixtures::body_clips;

fn palette_bits(palette: &[BonePaletteEntry]) -> Vec<u32> {
    let floats = palette.iter().flat_map(|entry| entry.matrix).flatten();
    floats.map(f32::to_bits).collect()
}

fn matrix_bits(matrix: Mat4) -> [u32; 16] {
    matrix.to_cols_array().map(f32::to_bits)
}

fn point_bits(point: Vec3) -> [u32; 3] {
    point.to_array().map(f32::to_bits)
}

/// The one snapshot each entity's cut crossfade blended out of.
#[derive(Default)]
struct OldSnapshot(Option<(SnapshotTag, Vec<LocalTrs>)>);

impl OldSnapshot {
    fn matching(&self, tag: SnapshotTag) -> Option<&[LocalTrs]> {
        let stored = self.0.as_ref().filter(|(stored, _)| *stored == tag);
        stored.map(|(_, pose)| pose.as_slice())
    }

    fn source<'a>(&'a self, model: &'a LoadedModel, from: &FadeSource) -> BlendSource<'a> {
        match from {
            FadeSource::Clip(leg) => clip_source(model, leg),
            FadeSource::Snapshot { tag, fallback } => match self.matching(*tag) {
                Some(pose) => BlendSource::Snapshot(pose),
                None => clip_source(model, fallback),
            },
        }
    }

    fn capture(&mut self, model: &LoadedModel, capture: &CaptureInstruction) {
        if self.matching(capture.tag).is_some() {
            return;
        }
        let mut pose = Vec::new();
        capture_blend(
            &self.source(model, &capture.outgoing),
            &clip_source(model, &capture.incoming),
            capture.weight,
            &model.skeleton,
            &mut pose,
        );
        self.0 = Some((capture.tag, pose));
    }
}

fn clip_source<'a>(model: &'a LoadedModel, leg: &ClipSample) -> BlendSource<'a> {
    BlendSource::Clip {
        clip: &model.clips[leg.clip_index],
        time: leg.time,
        loop_policy: leg.loop_policy,
    }
}

fn primary<'a>(model: &'a LoadedModel, sample: &MeshSampleParams) -> &'a AnimationClip {
    &model.clips[sample.primary.clip_index]
}

fn old_palette(
    model: &LoadedModel,
    sample: &MeshSampleParams,
    inputs: Option<&PoseInputs>,
    snapshot: &OldSnapshot,
) -> Vec<BonePaletteEntry> {
    let (skeleton, stack) = (&model.skeleton, &model.pose_stack);
    let leg = &sample.primary;
    let mut out = Vec::new();
    match &sample.fade {
        None => sample_clip_looped_modified(
            primary(model, sample),
            skeleton,
            leg.time,
            leg.loop_policy,
            stack,
            inputs,
            &mut out,
        ),
        Some(fade) => sample_blended_modified(
            &snapshot.source(model, &fade.from),
            &clip_source(model, leg),
            fade.weight,
            skeleton,
            stack,
            inputs,
            &mut out,
        ),
    }
    out
}

/// The joints a mount hung from. `None` through a cut crossfade, the one place the
/// old rule left the drawn hand; `the_mount_stays_in_the_drawn_hand` holds there.
fn old_mount_pose(
    model: &LoadedModel,
    sample: &MeshSampleParams,
    inputs: Option<&PoseInputs>,
) -> Option<Vec<Mat4>> {
    let (skeleton, stack) = (&model.skeleton, &model.pose_stack);
    let leg = &sample.primary;
    let mut out = Vec::new();
    match &sample.fade {
        None => sample_clip_looped_world_modified(
            primary(model, sample),
            skeleton,
            leg.time,
            leg.loop_policy,
            stack,
            inputs,
            &mut out,
        ),
        Some(fade) => {
            let FadeSource::Clip(from) = &fade.from else {
                return None;
            };
            sample_blended_world_modified(
                &clip_source(model, from),
                &clip_source(model, leg),
                fade.weight,
                skeleton,
                stack,
                inputs,
                &mut out,
            );
        }
    }
    Some(out)
}

/// The joints hits are traced against: no aim, no planted feet. `None` where a cut
/// follows a cut, which the sim has never been able to pose.
fn old_hit_pose(
    model: &LoadedModel,
    sample: &MeshSampleParams,
    capture: Option<&CaptureInstruction>,
) -> Option<Vec<Mat4>> {
    let leg = &sample.primary;
    let mut out = Vec::new();
    let Some(fade) = &sample.fade else {
        let clip = primary(model, sample);
        sample_clip_looped_world(clip, &model.skeleton, leg.time, leg.loop_policy, &mut out);
        return Some(out);
    };
    let mut own = OldSnapshot::default();
    if let Some(capture) = capture {
        if matches!(capture.outgoing, FadeSource::Snapshot { .. }) {
            return None;
        }
        own.capture(model, capture);
    }
    sample_blended_world(
        &own.source(model, &fade.from),
        &clip_source(model, leg),
        fade.weight,
        &model.skeleton,
        &mut out,
    );
    Some(out)
}

/// The rifle with no clips, reloaded, put away and raised while the body moves.
fn work_the_weapon(body: &mut DevBody, tick: u32) {
    let (state, total_ms) = match tick {
        0..4 => (WieldableState::Idle, 0),
        4..12 => (WieldableState::Reloading, 1500),
        12..16 => (WieldableState::Lowering, 200),
        _ => (WieldableState::Raising, 200),
    };
    let into_ms = (tick % 4 + 1) * 1000 / 60;
    body.weapon_state(state, total_ms, into_ms.min(total_ms));
}

#[test]
fn without_clips_every_pose_is_bit_equal() {
    let script = [
        (Move::Stand, 6),
        (Move::Run, 2),
        (Move::CrouchWalk, 2),
        (Move::StrafeBack, 2),
        (Move::Fall, 8),
    ];
    // Without the aim and the ground, then with them.
    for inputs in [None, Some(aiming_on_a_step())] {
        let mut body = DevBody::new();
        // Never shown a weapon at all, so what it selects is the locomotion's own.
        let mut plain = DevBody::new();
        body.edit_rifle(|rifle| rifle.clips = None);
        body.pose(inputs);
        plain.pose(inputs);
        let hand = body.joint("hand_r");
        let mut snapshot = OldSnapshot::default();
        let mut states = Vec::new();
        let mut kinds = Vec::new();
        let (mut now, mut tick) = (0.0, 0);
        for (how, ticks) in script {
            for _ in 0..ticks {
                now += f64::from(TICK);
                plain.walk(how, now);
                body.walk(how, now);
                work_the_weapon(&mut body, tick);
                body.present(false, AT_TICK);
                let case = format!("{how:?} at tick {tick}");

                let animation = plain.animation();
                let state = &animation.states[&animation.current_state];
                let clip = &plain.model.clips[state.clip_index.unwrap()];
                let phase = animation.loop_phase(
                    &animation.current_state,
                    instance_phase(plain.pawn.to_raw(), clip.duration),
                );
                let old = animate_entity(animation, now, phase).unwrap();
                assert_eq!(body.animation().current_state, animation.current_state);
                if let Some(capture) = &old.capture {
                    snapshot.capture(&plain.model, capture);
                }

                let drawn = body.draw(now);
                let palette = sample_palette_for_test(
                    &body.model,
                    &drawn[0].sample,
                    drawn[0].pose_inputs.as_ref(),
                    drawn[0].fade_owner,
                    &body.fades,
                );
                let was = old_palette(&plain.model, &old.sample, inputs.as_ref(), &snapshot);
                assert_eq!(
                    palette_bits(&palette),
                    palette_bits(&was),
                    "{case}: palette"
                );

                let model_to_world = drawn[0].transform;
                if let Some(joints) = old_mount_pose(&plain.model, &old.sample, inputs.as_ref()) {
                    assert_eq!(
                        matrix_bits(drawn[1].transform),
                        matrix_bits(model_to_world * joints[hand]),
                        "{case}: mount"
                    );
                }

                // Gameplay stands the body on its transform, not as presented.
                let registry = &body.registry;
                let mesh = registry.get_component::<MeshComponent>(body.pawn).unwrap();
                let transform = registry.get_component::<Transform>(body.pawn).unwrap();
                let model_to_world = Mat4::from_scale_rotation_translation(
                    transform.scale,
                    mesh.body_frame.model_rotation(transform.rotation),
                    transform.position + mesh.origin_offset,
                );
                let hit = body
                    .store
                    .posed_socket_world(registry, body.pawn, "hand_r", now);
                let at = |joints: Vec<Mat4>| {
                    (model_to_world * joints[hand]).transform_point3(Vec3::ZERO)
                };
                let was = old_hit_pose(&plain.model, &old.sample, old.capture.as_ref()).map(at);
                assert_eq!(
                    hit.map(point_bits),
                    was.map(point_bits),
                    "{case}: hit zones"
                );

                let time = f64::from(clip.duration) * 0.4;
                let muzzle = posed_muzzle_world(
                    &body.store,
                    model_to_world,
                    mesh,
                    ClipPose {
                        state: &animation.current_state,
                        time,
                    },
                    MuzzleMount::BodySocket("hand_r"),
                    &mut Vec::new(),
                );
                let mut joints = Vec::new();
                let skeleton = &plain.model.skeleton;
                let policy = old.sample.primary.loop_policy;
                sample_clip_looped_world(clip, skeleton, time as f32, policy, &mut joints);
                let was =
                    (model_to_world * joints[hand] * Mat4::IDENTITY).transform_point3(Vec3::ZERO);
                assert_eq!(
                    muzzle.map(point_bits),
                    Some(point_bits(was)),
                    "{case}: muzzle"
                );

                states.push(animation.current_state.clone());
                kinds.push(match old.sample.fade.map(|fade| fade.from) {
                    None => "clip",
                    Some(FadeSource::Clip(_)) => "fade",
                    Some(FadeSource::Snapshot { .. }) => "cut",
                });
                tick += 1;
            }
        }
        // What the wire carries, and every way the samplers go.
        states.dedup();
        assert_eq!(
            states,
            [
                "idle",
                "run_forward",
                "crouch_forward",
                "run_backward",
                "jump_loop"
            ]
        );
        for kind in ["clip", "fade", "cut"] {
            assert!(kinds.contains(&kind), "no {kind} among {kinds:?}");
        }
    }
}

/// The same body with clips on its weapon does draw otherwise, so the comparison
/// above has something to miss.
#[test]
fn the_same_weapon_with_clips_poses_the_body_otherwise() {
    let mut body = DevBody::new();
    body.edit_rifle(|rifle| {
        let mut clips = body_clips(&[WeaponClipAction::Reload]);
        clips.body.reload.as_mut().unwrap().events.clear();
        rifle.clips = Some(clips);
    });
    let now = f64::from(TICK);
    body.walk(Move::Stand, now);
    let before = body.draw(now)[1].transform;
    work_the_weapon(&mut body, 8);
    body.present(false, AT_TICK);
    assert!(body.animation().action.blend().is_some());
    assert_ne!(
        matrix_bits(body.draw(now)[1].transform),
        matrix_bits(before)
    );
}
