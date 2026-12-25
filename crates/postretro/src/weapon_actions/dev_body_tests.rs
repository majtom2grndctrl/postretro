// A reload drawn on the dev player's body over every kind of locomotion: the legs,
// the locomotion state and the gun in the hand.
// See: context/lib/entity_model.md §7b · context/lib/rendering_pipeline.md §9

use std::collections::{BTreeSet, HashSet};
use std::path::Path;

use glam::Mat4;
use log::Level;
use postretro_entities::PoseInputs;
use postretro_entities::components::mesh::{ActionBlend, ActionClip, ActionLayer};
use postretro_entities::components::wieldable_state::WieldableState;
use postretro_foundation::WeaponClipAction;
use postretro_model::BonePaletteEntry;
use postretro_model::anim::{
    ActionLayerMask, BlendSource, PosedModel, resolve_drawn_pose, sample_blended_modified,
    sample_clip_looped_modified, sample_drawn_world,
};
use postretro_model::fade_store::{FadeLayer, FadeOwner, FadePoseStore};
use postretro_model::sample_params::{
    ActionCapture, ActionSample, ActionSource, ClipSample, FadeCaptures, FadeSource,
    MeshSampleParams,
};
use postretro_render_cpu::mesh_instances::MeshInstanceInput;
use postretro_renderer::sample_palette_for_test;
use postretro_test_log_capture::LogCapture;

use super::dev_body_test_fixtures::{AT_TICK, DevBody, Move, TICK, aiming_on_a_step};
use crate::alloc_probe::AllocSnapshot;
use crate::scripting_systems::hit_zones::ModelLoadWarningOwner;

const RELOAD_MS: u32 = 1500;
/// Long enough for every crossfade to finish.
const SETTLE_TICKS: u32 = 40;

/// Walk `body` through a stand and then `how`, reloading or not, and return the
/// animation clock at the end.
fn move_for(body: &mut DevBody, how: Move, reloading: bool) -> f64 {
    let mut now = 0.0;
    for tick in 0..SETTLE_TICKS {
        now += f64::from(TICK);
        body.walk(if tick < 5 { Move::Stand } else { how }, now);
        if reloading {
            let elapsed_ms = (tick + 1) * 1000 / 60;
            body.weapon_state(WieldableState::Reloading, RELOAD_MS, elapsed_ms);
        }
        body.present(false, AT_TICK);
    }
    now
}

/// A misspelled clip, event, socket or sound only warns, and a map plays on without it.
#[test]
fn the_dev_mods_clips_resolve_on_its_own_models_and_sounds() {
    let content = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content/dev");
    let mut body = DevBody::new();
    let data = body.ctx.data_registry.borrow();
    let mut models = BTreeSet::new();
    let mut sounds = BTreeSet::new();
    for entity in &data.entities {
        models.extend(entity.mesh.iter().map(|mesh| mesh.model.as_str()));
        models.extend(entity.arms.iter().map(|arms| arms.model.as_str()));
        let Some(weapon) = &entity.weapon else {
            continue;
        };
        models.extend(weapon.viewmodel.as_deref());
        let Some(clips) = &weapon.clips else {
            continue;
        };
        for action in WeaponClipAction::ALL {
            let view = clips.view.get(action).into_iter();
            let view = view.flat_map(|entry| entry.events.values());
            sounds.extend(view.filter_map(|event| event.sound.as_deref()));
            let body = clips.body.get(action).into_iter();
            let body = body.flat_map(|entry| entry.events.values());
            sounds.extend(body.map(|event| event.sound.as_str()));
        }
    }
    assert!(!sounds.is_empty());
    for sound in sounds {
        let file = content.join("sounds").join(sound).with_extension("ogg");
        assert!(file.is_file(), "`{sound}` has no file");
    }
    for model in models {
        body.store
            .insert_from_load(model, &content, ModelLoadWarningOwner::GameSide);
    }
    let logs = LogCapture::start();
    body.actions.check_loadouts(&data, &body.store);
    logs.assert_not_logged(Level::Warn, "[Weapon clips]");
}

#[test]
fn a_body_action_leaves_legs_and_locomotion_alone() {
    for (how, state) in [
        (Move::Run, "run_forward"),
        (Move::CrouchWalk, "crouch_forward"),
        (Move::StrafeBack, "run_backward"),
        (Move::Fall, "jump_loop"),
    ] {
        let mut plain = DevBody::reloading_only();
        let mut reloading = DevBody::reloading_only();
        let now = move_for(&mut plain, how, false);
        move_for(&mut reloading, how, true);

        // The wire carries `current_state`; the rest is what that state plays at.
        let (was, is) = (plain.animation(), reloading.animation());
        assert_eq!(was.current_state, state);
        assert_eq!(is, was, "{how:?}");
        assert_eq!(is.switches.get(), was.switches.get(), "{how:?}");
        assert!(is.action.blend().is_some());

        for inputs in [None, Some(aiming_on_a_step())] {
            plain.pose(inputs);
            reloading.pose(inputs);
            let (was, is) = (plain.draw(now), reloading.draw(now));
            assert_eq!(is[0].sample.primary, was[0].sample.primary, "{how:?}");
            assert_eq!(is[0].sample.fade, was[0].sample.fade, "{how:?}");
            let (was, is) = (plain.drawn_joints(&was[0]), reloading.drawn_joints(&is[0]));
            let legs = plain.model.pose_masks.lower_body;
            assert!(!legs.is_empty());
            for joint in legs.iter() {
                assert_eq!(is[joint], was[joint], "{how:?}: joint {joint}");
            }
            let hand = plain.joint("hand_l");
            assert!(
                !is[hand].abs_diff_eq(was[hand], 1.0e-2),
                "{how:?}: the reload moves the hand"
            );
        }
    }
}

/// Draw one frame, and check its gun hangs from the hand the renderer's palette
/// draws.
fn draw_gun_in_hand(body: &mut DevBody, now: f64, case: &str) -> Vec<MeshInstanceInput> {
    let drawn = body.draw(now);
    assert_eq!(drawn.len(), 2, "{case}: the body, then its gun");
    let hand = drawn_hand(body, &drawn[0]);
    assert!(
        drawn[1].transform.abs_diff_eq(hand, 1.0e-4),
        "{case}: gun {} in hand {hand}",
        drawn[1].transform
    );
    drawn
}

fn drawn_hand(body: &DevBody, drawn: &MeshInstanceInput) -> Mat4 {
    drawn.transform * body.drawn_joints(drawn)[body.joint("hand_r")]
}

#[test]
fn the_mount_stays_in_the_drawn_hand() {
    for how in [
        Move::Stand,
        Move::Run,
        Move::CrouchWalk,
        Move::StrafeBack,
        Move::Fall,
    ] {
        let mut body = DevBody::reloading_only();
        let now = move_for(&mut body, how, true);
        body.pose(Some(aiming_on_a_step()));

        let drawn = draw_gun_in_hand(&mut body, now, &format!("{how:?}"));
        assert!(drawn[0].sample.action.is_some());

        // It followed the reload there, not the base pose.
        let mut base = drawn[0].clone();
        base.sample.action = None;
        assert!(
            !drawn[1]
                .transform
                .abs_diff_eq(drawn_hand(&body, &base), 1.0e-2)
        );
    }
}

/// Few enough that the dev player's 50 ms crossfades are still running.
const CUT_TICKS: usize = 2;

/// Each move cuts into the crossfade of the one before, so the body draws out of
/// one captured pose after another.
#[test]
fn the_mount_stays_in_the_drawn_hand_through_interrupted_locomotion() {
    let mut body = DevBody::reloading_only();
    let mut now = move_for(&mut body, Move::Stand, false);
    body.pose(Some(aiming_on_a_step()));
    let mut snapshots = HashSet::new();
    let mut off_fallback = 0.0_f32;
    for how in [Move::Run, Move::CrouchWalk, Move::StrafeBack, Move::Run] {
        for _ in 0..CUT_TICKS {
            now += f64::from(TICK);
            body.walk(how, now);
            let drawn = draw_gun_in_hand(&mut body, now, &format!("into {how:?}"));
            if let Some(FadeSource::Snapshot { tag, .. }) = drawn[0].sample.fade.map(|f| f.from) {
                snapshots.insert(tag);
                let captured = std::mem::take(&mut body.fades);
                let fallback = drawn_hand(&body, &drawn[0]);
                body.fades = captured;
                let apart = drawn[1].transform.w_axis - fallback.w_axis;
                off_fallback = off_fallback.max(apart.length());
            }
        }
    }
    assert_eq!(snapshots.len(), 3, "every cut after the first captures");
    assert!(
        off_fallback > 0.02,
        "without the captures the hand is elsewhere: {off_fallback} m"
    );
}

/// An action fading in, out and into another, then one cut by the next down a chain
/// that ends in no action, over a walk whose own crossfades are cut meanwhile.
#[test]
fn the_mount_stays_in_the_drawn_hand_through_every_action_fade() {
    const FADE_STEPS: usize = 36;
    const STEP: f64 = 1.0 / 240.0;
    let mut body = DevBody::reloading_only();
    let mut now = move_for(&mut body, Move::Run, false);
    body.pose(Some(aiming_on_a_step()));
    let named = |name: &str, time: f32| {
        let clips = &body.model.clips;
        let clip_index = clips.iter().position(|clip| clip.name == name);
        ActionClip {
            clip_index: clip_index.unwrap_or_else(|| panic!("the dev clips have `{name}`")),
            time,
            looping: false,
        }
    };
    let (reload, other) = (named("reloading", 0.9), named("death_from_the_front", 0.6));

    // Uninterrupted: in, and out again.
    for step in 0..=FADE_STEPS {
        let weight = step as f32 / FADE_STEPS as f32;
        for (layer, case) in [
            (ActionLayer::fading(None, Some(reload), weight), "in"),
            (ActionLayer::fading(Some(reload), None, weight), "out"),
            (
                ActionLayer::fading(Some(reload), Some(other), weight),
                "over",
            ),
        ] {
            body.act(layer);
            draw_gun_in_hand(&mut body, now, &format!("{case} at {weight}"));
        }
    }
    assert!(body.fades.is_empty(), "nothing was cut, nothing captured");

    // Each cut halfway through the one before.
    let mut drawn_blend: Option<ActionBlend> = None;
    let mut last_gun: Option<Mat4> = None;
    let mut furthest = 0.0_f32;
    let mut most_fades = 0;
    for (tag, to) in [Some(reload), Some(other), Some(reload), None]
        .into_iter()
        .enumerate()
    {
        let previous = drawn_blend;
        let steps = if to.is_some() { 18 } else { FADE_STEPS };
        for step in 0..=steps {
            match step {
                0 => body.walk(Move::CrouchWalk, now),
                6 => body.walk(Move::Run, now),
                _ => {}
            }
            let weight = step as f32 / FADE_STEPS as f32;
            let layer = match previous {
                None => ActionLayer::fading(None, to, weight),
                Some(previous) => ActionLayer::interrupting(tag as u64, previous, to, weight),
            };
            body.act(layer);
            let drawn = draw_gun_in_hand(&mut body, now, &format!("cut {tag} at {weight}"));
            let gun = drawn[1].transform;
            if let Some(last) = last_gun.replace(gun) {
                furthest = furthest.max((gun.w_axis - last.w_axis).length());
            }
            most_fades = most_fades.max(body.fades.len());
            drawn_blend = layer.blend();
            now += STEP;
        }
    }
    assert!(furthest < 0.06, "the gun jumped {furthest} m");
    assert_eq!(most_fades, 2, "both layers blend out of captures at once");
    assert_eq!(drawn_blend, None);
    assert!(body.fades.is_empty(), "the last fade ended");
}

fn bits(palette: &[BonePaletteEntry]) -> Vec<u32> {
    let floats = palette.iter().flat_map(|entry| entry.matrix).flatten();
    floats.map(f32::to_bits).collect()
}

/// With no action the draw is the unlayered samplers' output to the bit, whatever
/// the locomotion is doing.
#[test]
fn a_body_with_no_action_draws_exactly_as_before() {
    let mut body = DevBody::reloading_only();
    let inputs = aiming_on_a_step();
    let mut now = move_for(&mut body, Move::Stand, false);
    let mut seen = Vec::new();
    // Standing, into a run, and cut into a crouch.
    for how in [Move::Stand, Move::Run, Move::CrouchWalk] {
        for _ in 0..CUT_TICKS {
            now += f64::from(TICK);
            body.walk(how, now);
            body.pose(Some(inputs));
            let drawn = body.draw(now);
            let sample = drawn[0].sample;
            assert_eq!(sample.action, None);

            let (kind, direct) = unlayered(&body, &sample, &inputs);
            let drawn = |sample: &MeshSampleParams| {
                let owner = drawn[0].fade_owner;
                sample_palette_for_test(&body.model, sample, Some(&inputs), owner, &body.fades)
            };
            assert_eq!(bits(&drawn(&sample)), bits(&direct), "{kind}");
            seen.push(kind);

            // An action naming a clip the model lacks is no action either.
            let mut lacking = sample;
            lacking.action = Some(ActionSample {
                from: ActionSource::Base,
                to: ActionSource::Clip(ClipSample {
                    clip_index: body.model.clips.len(),
                    ..sample.primary
                }),
                weight: 0.5,
            });
            assert_eq!(bits(&drawn(&lacking)), bits(&direct), "{kind}");
        }
    }
    seen.dedup();
    assert_eq!(seen, ["single clip", "clip fade", "snapshot fade"]);
}

/// What `sample` names, sampled with nothing between it and the clips.
fn unlayered(
    body: &DevBody,
    sample: &MeshSampleParams,
    inputs: &PoseInputs,
) -> (&'static str, Vec<BonePaletteEntry>) {
    let model = &body.model;
    let clip = |leg: ClipSample| BlendSource::Clip {
        clip: &model.clips[leg.clip_index],
        time: leg.time,
        loop_policy: leg.loop_policy,
    };
    let mut palette = Vec::new();
    let Some(fade) = sample.fade else {
        sample_clip_looped_modified(
            &model.clips[sample.primary.clip_index],
            &model.skeleton,
            sample.primary.time,
            sample.primary.loop_policy,
            &model.pose_stack,
            Some(inputs),
            &mut palette,
        );
        return ("single clip", palette);
    };
    let (kind, from) = match fade.from {
        FadeSource::Clip(leg) => ("clip fade", clip(leg)),
        FadeSource::Snapshot { tag, .. } => {
            let key = FadeOwner::Entity(body.pawn.to_raw()).layer(FadeLayer::Base);
            let pose = body.fades.matching(key, tag).expect("the cut was captured");
            ("snapshot fade", BlendSource::Snapshot(pose))
        }
    };
    sample_blended_modified(
        &from,
        &clip(sample.primary),
        fade.weight,
        &model.skeleton,
        &model.pose_stack,
        Some(inputs),
        &mut palette,
    );
    (kind, palette)
}

/// Bodies go on fading for many frames after the one that captures.
#[test]
fn a_frame_of_held_fades_allocates_nothing() {
    let mut body = DevBody::reloading_only();
    let now = move_for(&mut body, Move::Run, false);
    let clip = |clip_index| ActionClip {
        clip_index,
        time: 0.3,
        looping: false,
    };
    let owner = FadeOwner::Entity(body.pawn.to_raw());
    let cut = ActionLayer::fading(None, Some(clip(0)), 0.5);
    body.act(ActionLayer::interrupting(
        1,
        cut.blend().unwrap(),
        Some(clip(1)),
        0.5,
    ));
    let sample = body.draw(now)[0].sample;
    assert_eq!(body.fades.len(), 1);

    let mask = ActionLayerMask::from_upper_body(body.model.pose_masks.upper_body);
    let model = PosedModel {
        skeleton: &body.model.skeleton,
        clips: &body.model.clips,
        pose_stack: &body.model.pose_stack,
        action_mask: &mask,
    };
    let captures = FadeCaptures {
        base: None,
        action: Some(ActionCapture {
            tag: 1,
            previous: sample.action.expect("plays"),
        }),
    };
    let mut world = Vec::new();
    let mut frame = |fades: &mut FadePoseStore| {
        fades.collect(owner, &sample, &captures, Some(model));
        fades.end_collection();
        let pose = resolve_drawn_pose(&sample, owner, model.clips, fades);
        sample_drawn_world(model, &pose, None, &mut world);
    };
    frame(&mut body.fades);
    let probe = AllocSnapshot::arm();
    for _ in 0..8 {
        frame(&mut body.fades);
    }
    assert_eq!(probe.allocs_since(), 0);
    assert_eq!(body.fades.len(), 1);
}
