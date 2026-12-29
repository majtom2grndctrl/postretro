// Tests: which arms a player is given, and the warning each authoring error in them
// gets.
// See: context/lib/entity_model.md §Components (Weapon clips)

use std::sync::Arc;

use WeaponClipAction as Action;
use glam::Vec3;
use log::Level;
use postretro_entities::{EntityTypeDescriptor, Transform};
use postretro_foundation::{ArmsDescriptor, WeaponClipAction};
use postretro_model::ModelHandle;
use postretro_model::clip_events::ClipEvent;
use postretro_model::gltf_loader::SocketBinding;
use postretro_model::hand_ik::ArmChain;
use postretro_model::pose_modifier::{JointMask, ModifierEntry, PoseModifier, PoseModifierStack};
use postretro_model::skeleton::AnimationClip;
use postretro_test_log_capture::LogCapture;

use super::super::clip_links::ClipLinks;
use super::super::machine_test_fixtures::{
    PLAYER, TICK, VIEW, mirror_in_view, player_descriptor, view_model, weapon,
};
use super::*;
use crate::viewmodel::test_support::placement;

fn content(entities: Vec<EntityTypeDescriptor>) -> DataRegistry {
    let mut content = DataRegistry::default();
    content.replace_entity_types(entities);
    content
}

fn player_with(name: &str, model: &str) -> EntityTypeDescriptor {
    let mut player = player_descriptor(&[]);
    player.canonical_name = Some(name.to_owned());
    player.arms = Some(ArmsDescriptor {
        model: model.to_owned(),
        placement: WeaponPlacementDescriptor::default(),
    });
    player
}

/// A skinned model with one clip, `clip`, and these arms.
fn arms_model(clip: &str, arms: [Option<ArmChain>; 2]) -> ModelHitZones {
    let clip = AnimationClip {
        name: clip.to_owned(),
        duration: 1.0,
        ..AnimationClip::default()
    };
    let stack = PoseModifierStack::new(vec![ModifierEntry {
        mask: JointMask::new(),
        modifier: PoseModifier::HandIk { arms },
    }]);
    ModelHitZones::for_test(
        view_model(1.0).skeleton,
        Arc::new(vec![clip]),
        Vec::new(),
        Default::default(),
        None,
        Vec::new(),
        Arc::new(stack),
    )
}

#[test]
fn each_arms_asset_error_warns_once_a_level() {
    const ERRORS: [&str; 3] = [
        "`gone` arms model `gone.glb`: it is not loaded; no arms draw",
        "`limp` arms model `limp.glb`: it has no skinned clip `hold`; no arms draw",
        "`one_handed` arms model `one_handed.glb`: it lacks poseMask `armR`",
    ];
    let arm = Some(ArmChain {
        upper: 0,
        forearm: 0,
        hand: 0,
        palm: 0,
    });
    let mut models = HitZoneStore::new();
    for (path, model) in [
        ("whole.glb", arms_model(HOLD_CLIP, [arm; 2])),
        ("limp.glb", arms_model("wave", [arm; 2])),
        ("one_handed.glb", arms_model(HOLD_CLIP, [arm, None])),
    ] {
        models.insert_for_test(ModelHandle::from(path), model);
    }
    let players = ["whole", "gone", "limp", "one_handed"];
    let content = content(
        players
            .map(|name| player_with(name, &format!("{name}.glb")))
            .to_vec(),
    );
    let mut links = ClipLinks::default();
    let logs = LogCapture::start();

    links.check_loadouts(&content, &models);
    // As a reload of the descriptors does.
    links.check_loadouts(&content, &models);
    for error in ERRORS {
        logs.assert_logged_once(Level::Warn, error);
    }
    logs.assert_logged_once(Level::Warn, "that hand stays in `hold`");
    logs.assert_not_logged(Level::Warn, "whole.glb");

    links.clear_level();
    logs.clear();
    links.check_loadouts(&content, &models);
    for error in ERRORS {
        logs.assert_logged_once(Level::Warn, error);
    }
}

/// The view model with these grips, whose reload frees a hand by each of `spans` till `end`.
fn gripped_view(grips: &[&str], spans: &[&str], end: Option<f32>) -> ModelHitZones {
    let bare = view_model(1.0);
    let mut clips = bare.clips.to_vec();
    let reload = clips.iter_mut().find(|clip| clip.name == "rifle_reload");
    let spans = spans.iter().map(|&span| ClipEvent {
        name: span.to_owned(),
        time: 0.2,
        end,
    });
    reload.unwrap().events.extend(spans);
    let grip = |name: &&str| ((*name).to_owned(), SocketBinding::SkinnedJoint(0));
    ModelHitZones::for_test(
        bare.skeleton,
        Arc::new(clips),
        Vec::new(),
        grips.iter().map(grip).collect(),
        None,
        Vec::new(),
        Default::default(),
    )
}

/// A weapon made for one hand, or for arms of its own, is no mistake.
#[test]
fn a_missing_grip_warns_nothing() {
    let arm = Some(ArmChain {
        upper: 0,
        forearm: 0,
        hand: 0,
        palm: 0,
    });
    for grips in [&GRIP_SOCKETS[1..], &[]] {
        let mut models = HitZoneStore::new();
        let arms = arms_model(HOLD_CLIP, [arm; 2]);
        models.insert_for_test(ModelHandle::from("arms.glb"), arms);
        models.insert_for_test(ModelHandle::from(VIEW), gripped_view(grips, &[], None));
        let mut rifle = weapon("rifle", &[Action::Idle, Action::Reload], |_| {});
        mirror_in_view(&mut rifle, 0.0);
        let content = content(vec![rifle, player_with(PLAYER, "arms.glb")]);
        let mut links = ClipLinks::default();
        let logs = LogCapture::start();

        links.check_loadouts(&content, &models);
        let rifle = links.view(&content, &models, "rifle");
        assert!(
            links.views.resolved(rifle, None).reload,
            "its clips resolved"
        );
        logs.assert_nothing_above(Level::Info);
    }
}

/// A span frees no hand that the weapon has no grip for, nor one where it never ends.
#[test]
fn a_release_span_that_frees_no_hand_warns_once() {
    let warnings = |end: Option<f32>| {
        let view = gripped_view(&GRIP_SOCKETS[1..], &RELEASE_SPANS, end);
        let mut models = HitZoneStore::new();
        models.insert_for_test(ModelHandle::from(VIEW), view);
        let mut rifle = weapon("rifle", &[Action::Idle, Action::Reload], |_| {});
        mirror_in_view(&mut rifle, 0.0);
        let content = content(vec![rifle]);
        let mut links = ClipLinks::default();
        let logs = LogCapture::start();
        links.check_loadouts(&content, &models);
        links.check_loadouts(&content, &models);
        logs
    };
    let at = "`rifle` clips.view.reload on viewmodel `models/view.glb`: clip `rifle_reload`";
    let no_grip = format!("{at} frees a hand by `release_l`, but the model has no socket `grip_l`");
    let no_end = format!("{at} frees a hand by `release_r`, but the event has no `end`");

    let logs = warnings(Some(0.8));
    logs.assert_logged_once(Level::Warn, &no_grip);
    logs.assert_not_logged(Level::Warn, "release_r");
    drop(logs);

    let logs = warnings(None);
    logs.assert_logged_once(Level::Warn, &no_grip);
    logs.assert_logged_once(Level::Warn, &no_end);
}

/// The drawing half of a reload: the content names the installed model until the next
/// level, and its placement is read afresh.
#[test]
fn arms_placement_applies_on_the_next_frame() {
    let mut registry = EntityRegistry::new();
    let pawn = registry.spawn(Transform::default());
    let mut player = player_with(PLAYER, "arms.glb");
    let held = placement(0.3, -0.4, 0.6, 20.0);
    let actions = WeaponActions::default();
    let at = |player: &EntityTypeDescriptor| {
        let content = content(vec![player.clone()]);
        let arms = actions.arms(&registry, &content, pawn, &held).unwrap();
        assert_eq!(arms.model, "arms.glb");
        // Where the arms' origin is, before anything moves the weapon.
        placed(&held).transform_point3(arms.from_weapon.transform_point3(Vec3::ZERO))
    };
    assert!(at(&player).length() < 1.0e-5, "at the eye");
    player.arms.as_mut().unwrap().placement = placement(0.1, -0.25, 0.05, 0.0);
    assert!((at(&player) - Vec3::new(0.1, -0.25, -0.05)).length() < 1.0e-5);

    // A class without arms has none, whatever weapon it holds.
    let bare = content(vec![player_descriptor(&[])]);
    assert!(actions.arms(&registry, &bare, pawn, &held).is_none());
}

/// However long frames take, and however often one is drawn again.
#[test]
fn the_hold_clip_runs_on_the_tick() {
    let run = |frames: &[(u32, f32)]| {
        let mut clock = HoldClock::default();
        for &(ticks, alpha) in frames {
            clock.advance(FrameClock {
                tick_dt: TICK,
                ticks,
                alpha,
                frame_dt: 0.5,
            });
        }
        clock.seconds
    };
    let tick = f64::from(TICK);
    assert!((run(&[(1, 0.0), (0, 0.5), (2, 0.25)]) - 2.25 * tick).abs() < 1.0e-9);
    assert_eq!(run(&[(3, 0.25), (0, 0.25)]), run(&[(1, 0.9), (2, 0.25)]));
    assert_eq!(run(&[(0, 0.5)]), 0.0, "before the first tick");
}
