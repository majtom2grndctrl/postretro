// A weapon's strikes and stances on both views of the pawn that swings it, over real
// ticks of its weapon.
// See: context/lib/entity_model.md §Components (Weapon clips)

use postretro_entities::components::weapon_speed::WeaponSpeedComponent;
use serde_json::{Value, json};

use super::machine_test_fixtures::Press;
use super::melee_test_fixtures::*;

/// Whether both views show `name`, `ticks` into a swing of `of`.
fn both_at(frame: &Frame, name: &str, ticks: f32, of: u32) -> bool {
    at_tick(frame.view, name, ticks, of) && at_tick(frame.body, name, ticks, of)
}

/// What both views show, which is one thing.
#[track_caller]
fn shown(frame: &Frame) -> &'static str {
    let [view, body] = [frame.view, frame.body].map(|clip| clip.map(|(name, _)| name));
    assert_eq!(view, body, "the view and the body");
    view.expect("a clip shows")
}

#[test]
fn both_clips_of_a_swing_reach_their_last_frame_on_its_last_tick() {
    // One that ends between two ticks touches the later of them.
    for (swing_ms, ticks) in [(400, SLASH), (410, 25), (401, 25)] {
        let blade = with(blade(), |blade| {
            blade["primary"]["steps"][0]["swingMs"] = json!(swing_ms);
        });
        let mut rig = MeleeRig::new(&[("blade", blade)], None);
        rig.tick(Press::Nothing);
        rig.frame(1.0);
        for tick in 0..ticks {
            let press = if tick == 0 {
                Press::Fire
            } else {
                Press::Nothing
            };
            rig.tick(press);
            let frame = rig.frame(0.5);
            let through = (tick as f32 + 0.5) * 1000.0 / 60.0 / swing_ms as f32;
            assert!(
                at_tick(frame.view, "slash", through.min(1.0), 1)
                    && at_tick(frame.body, "slash", through.min(1.0), 1),
                "{swing_ms} ms, tick {tick}: {frame:?}"
            );
        }
        let last = rig.frame(1.0);
        assert!(both_at(&last, "slash", 1.0, 1), "{swing_ms} ms: {last:?}");
        rig.tick(Press::Nothing);
        assert_eq!(shown(&rig.frame(0.5)), "high", "{swing_ms} ms: then rests");
    }
}

#[test]
fn a_clip_takes_the_swings_length_at_the_speed_it_began_at() {
    for (attack, ticks) in [(2.0, SLASH / 2), (0.5, SLASH * 2)] {
        let mut rig = MeleeRig::blade();
        let speeds = WeaponSpeedComponent {
            descriptor: None,
            switch: 1.0,
            reload: 1.0,
            attack,
        };
        let pawn = rig.rig.pawn;
        let ctx = rig.rig.ctx.clone();
        ctx.registry
            .borrow_mut()
            .set_component(pawn, speeds)
            .unwrap();
        let frames = rig.play(Press::Fire, ticks);
        for (tick, frame) in frames.iter().enumerate() {
            assert!(
                both_at(frame, "slash", tick as f32, ticks),
                "{attack}: {frame:?}"
            );
        }
        assert!(both_at(&rig.frame(1.0), "slash", 1.0, 1), "speed {attack}");
    }
}

#[test]
fn each_strike_of_a_combo_shows_its_own_clip_and_none_shows_fire() {
    let blade = with(blade(), |blade| {
        // Loaded with a shot's clip, which no strike may play.
        let fire = |blade: &Value, view: &str| blade["modes"][1]["clips"][view]["idle"].clone();
        for view in ["view", "body"] {
            blade["clips"][view]["fire"] = fire(blade, view);
        }
    });
    let mut rig = MeleeRig::new(&[("blade", blade)], None);
    let mut frames = rig.play(Press::Fire, SLASH_CHAINS);
    frames.extend(rig.play(Press::Fire, CHOP + 5));
    let slash = SLASH_CHAINS as usize;
    for (tick, frame) in frames.iter().enumerate() {
        let expected = match tick {
            _ if tick < slash => both_at(frame, "slash", tick as f32, SLASH),
            _ if tick < slash + CHOP as usize => {
                both_at(frame, "chop", (tick - slash) as f32, CHOP)
            }
            _ => shown(frame) == "high",
        };
        assert!(expected, "tick {tick}: {frame:?}");
    }
    let sounds: Vec<_> = frames.iter().flat_map(|frame| &frame.sounds).collect();
    assert_eq!(
        sounds,
        ["slash.start", "chop.start", "chop.end", "high.start"],
        "no mark past where the next strike took over"
    );
}

#[test]
fn a_stance_picked_under_a_swing_shows_once_the_swing_is_over() {
    let mut rig = MeleeRig::blade();
    rig.tick(Press::Nothing);
    assert_eq!(shown(&rig.frame(0.0)), "high");
    let mut frames = rig.play(Press::Fire, 4);
    frames.extend(rig.play(Press::NextMode, SLASH - 4));
    assert_eq!(
        rig.weapon(0).applied_mode,
        Some(1),
        "fixture: low since tick 4"
    );
    for (tick, frame) in frames.iter().enumerate() {
        assert!(
            both_at(frame, "slash", tick as f32, SLASH),
            "tick {tick}: {frame:?}"
        );
    }
    let mut rest = rig.play(Press::Nothing, HIGH_RECOVERY - SLASH);
    assert!(rest.iter().all(|frame| shown(frame) == "low"));
    rest = rig.play(Press::Fire, RISE);
    for (tick, frame) in rest.iter().enumerate() {
        assert!(
            both_at(frame, "rise", tick as f32, RISE),
            "tick {tick}: {frame:?}"
        );
    }
}

#[test]
fn a_stance_shows_its_pose_in_each_view_that_names_one_and_the_weapons_in_the_other() {
    let poses = |edit: fn(&mut Value)| {
        let blade = with(blade(), |blade| edit(&mut blade["modes"][1]));
        let mut rig = MeleeRig::new(&[("blade", blade)], None);
        rig.tick(Press::NextMode);
        rig.tick(Press::Nothing);
        let frame = rig.frame(0.0);
        [frame.view, frame.body].map(|clip| clip.unwrap().0)
    };
    assert_eq!(poses(|_| {}), ["low", "low"]);
    assert_eq!(
        poses(|low| without(&mut low["clips"], "body")),
        ["low", "blade_idle"]
    );
    assert_eq!(
        poses(|low| without(&mut low["clips"], "view")),
        ["blade_idle", "low"]
    );
    assert_eq!(
        poses(|low| without(low, "clips")),
        ["blade_idle", "blade_idle"]
    );
    // One that names a clip the model lacks counts as absent.
    let misnamed = |low: &mut Value| low["clips"]["view"]["idle"]["clip"] = json!("missing");
    assert_eq!(poses(misnamed), ["blade_idle", "low"]);
}

#[test]
fn a_pose_edited_as_the_game_runs_shows_at_once() {
    let mut rig = MeleeRig::blade();
    rig.tick(Press::NextMode);
    rig.tick(Press::Nothing);
    assert_eq!(shown(&rig.frame(0.0)), "low");
    rig.rig.reload_mod(|entities| {
        let mut weapons = entities.iter_mut().filter_map(|it| it.weapon.as_mut());
        let clips = weapons.next().unwrap().modes[1].clips.as_mut().unwrap();
        let view = clips.view.as_mut().unwrap().idle.as_mut().unwrap();
        view.clip = "high".to_owned();
        clips.body = None;
    });
    rig.tick(Press::Nothing);
    let frame = rig.frame(0.0);
    let [view, body] = [frame.view, frame.body].map(|clip| clip.unwrap().0);
    assert_eq!([view, body], ["high", "blade_idle"]);
}

#[test]
fn a_change_of_stance_fades_in_as_a_change_of_action_does() {
    let blade = with(blade(), |blade| {
        blade["modes"][1]["clips"]["view"]["idle"]["crossfadeMs"] = json!(100);
    });
    let mut rig = MeleeRig::new(&[("blade", blade)], None);
    rig.tick_for(5);
    assert_eq!(rig.frame(0.0).weight, 1.0);
    let weights: Vec<_> = rig
        .play(Press::NextMode, 8)
        .iter()
        .map(|it| it.weight)
        .collect();
    // Six ticks long.
    assert!(weights[0] < 0.01, "{weights:?}");
    assert!(
        weights.windows(2).all(|pair| pair[0] <= pair[1]),
        "{weights:?}"
    );
    assert!((weights[3] - 0.5).abs() < 0.01, "{weights:?}");
    assert_eq!(weights[6], 1.0);
}

#[test]
fn a_swing_that_a_switch_cuts_ends_its_clip_on_that_tick() {
    let mut rig = MeleeRig::new(&[("blade", blade()), ("axe", axe())], None);
    rig.play(Press::Fire, 5);
    rig.tick(Press::Select(1));
    let frame = rig.frame(0.0);
    assert_eq!(frame.model.as_deref(), Some(AXE_VIEW));
    assert_eq!(shown(&frame), "broad");
    rig.tick(Press::Select(0));
    assert_eq!(
        shown(&rig.frame(0.0)),
        "high",
        "nor does it come back with the blade"
    );
}

/// The kicks of a blade's slash, by how its view entry is edited.
fn kicks(edit: impl FnOnce(&mut Value)) -> Vec<f32> {
    let blade = with(blade(), |blade| edit(&mut blade["primary"]["steps"][0]));
    let mut rig = MeleeRig::new(&[("blade", blade)], None);
    let mut frames = vec![rig.frame(0.0)];
    frames.extend(rig.play(Press::Fire, SLASH));
    assert!(frames[1].body.is_some_and(|(clip, _)| clip == "slash"));
    frames.iter().map(|frame| frame.kick).collect()
}

#[test]
fn a_strike_with_no_view_clip_kicks_once_and_one_with_a_clip_does_not() {
    let bare = kicks(|slash| without(slash, "view"));
    assert_eq!(bare[0], 0.0);
    assert!((bare[1] - 0.05).abs() < 1.0e-4, "one whole kick: {bare:?}");
    assert!(
        bare[1..].windows(2).all(|pair| pair[1] < pair[0]),
        "and it only settles after: {bare:?}"
    );
    let unresolved = kicks(|slash| slash["view"]["clip"] = json!("missing"));
    assert_eq!(unresolved, bare, "a clip the viewmodel lacks is no clip");
    assert!(kicks(|_| {}).iter().all(|kick| *kick == 0.0));
}

#[test]
fn a_strike_of_no_length_shows_no_clip_and_still_kicks_without_one() {
    let instant = |edit: fn(&mut Value)| {
        let blade = with(blade(), |blade| {
            blade["primary"] = json!({ "trigger": "press", "recoveryMs": 690, "steps": [
                blade["primary"]["steps"][1].clone()
            ] });
            let strike = &mut blade["primary"]["steps"][0];
            strike["swingMs"] = json!(0);
            strike["window"] = json!({ "startMs": 0, "endMs": 0 });
            edit(strike);
        });
        let mut rig = MeleeRig::new(&[("blade", blade)], None);
        let frames = rig.play(Press::Fire, 3);
        assert!(frames.iter().all(|frame| shown(frame) == "high"));
        frames.iter().map(|frame| frame.kick).collect::<Vec<_>>()
    };
    assert!((instant(|strike| without(strike, "view"))[0] - 0.05).abs() < 1.0e-4);
    assert!(instant(|_| {}).iter().all(|kick| *kick == 0.0));
}

/// Drawn on many frames a tick or on none for a while, what a strike does is the same.
#[test]
fn a_strikes_marks_and_its_kick_come_once_at_any_frame_rate() {
    for alphas in [&[1.0][..], &[0.0, 0.25, 0.5, 0.75]] {
        let blade = with(blade(), |blade| {
            without(&mut blade["primary"]["steps"][0], "view")
        });
        for (bare, blade) in [(true, blade), (false, super::melee_test_fixtures::blade())] {
            let mut rig = MeleeRig::new(&[("blade", blade)], None);
            rig.tick(Press::Fire);
            let (mut began, mut sounds) = (0, Vec::new());
            for _ in 0..SLASH + 2 {
                for &alpha in alphas {
                    sounds.extend(rig.frame(alpha).sounds);
                    began += rig.rig.actions.swing_in_view().bare_strikes;
                }
                rig.tick(Press::Nothing);
            }
            assert_eq!(began, u32::from(bare), "{alphas:?}");
            sounds.retain(|sound| sound.starts_with("slash"));
            let marks: &[&str] = if bare {
                &[]
            } else {
                &["slash.start", "slash.end"]
            };
            assert_eq!(sounds, marks, "{alphas:?}");
        }
    }
}
