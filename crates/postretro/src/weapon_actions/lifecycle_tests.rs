// The local pawn's view and body where its pawn or its weapon comes and goes, and where
// frames and ticks fall out of step.
// See: context/lib/entity_model.md §Components (Weapon clips)

use WeaponClipAction as Action;
use postretro_entities::EntityId;
use postretro_entities::components::inventory::Inventory;
use postretro_entities::components::weapon::WeaponComponent;
use postretro_foundation::{ReloadStyle, WeaponClipAction};

use super::machine_test_fixtures::{
    MachineRig, Press, TICK, mirror_in_view, reloading, view_entry, weapon,
};
use crate::viewmodel::asset::drawn_viewmodels;
use crate::viewmodel::motion::{FrameClock, ResolvedClips};

const FADE_MS: f32 = 100.0;

/// A rifle three rounds short that reloads in half a second. Its view plays every action,
/// each fading in, and the body the same without.
fn rifle() -> MachineRig {
    let mut rifle = weapon("rifle", &Action::ALL, |weapon| {
        weapon.resource = reloading(ReloadStyle::Magazine, 500);
    });
    mirror_in_view(&mut rifle, FADE_MS);
    let rig = MachineRig::with_views(vec![rifle]);
    rig.edit_weapon(0, |weapon| weapon.magazine -= 3);
    rig
}

/// A frame that covers no tick.
fn between_ticks(alpha: f32, frame_dt: f32) -> FrameClock {
    FrameClock {
        tick_dt: TICK,
        ticks: 0,
        alpha,
        frame_dt,
    }
}

/// A level's first frame runs no tick, and at a high rate the next few run none either.
#[test]
fn a_weapon_shows_before_its_pawns_first_tick() {
    for connected_client in [false, true] {
        let mut rig = rifle();
        let mut heard = Vec::new();
        let mut last = -1.0;
        for alpha in [0.0, 0.0, 0.4, 0.9] {
            rig.present(between_ticks(alpha, 0.0), connected_client);
            let view = rig.view();
            let (action, time) = view.action().expect("it is up from the first frame");
            assert_eq!(action, Action::Idle);
            assert_eq!(view.blend().unwrap().weight(), 1.0);
            assert!(time >= last, "{last} s, then {time}");
            last = time;
            heard.extend(view.fired);
            let body = rig.layer_on(rig.pawn).blend();
            assert_eq!(body.is_some(), !connected_client);
        }
        assert!(rig.actions.view_clips().idle);
        rig.tick(Press::Nothing);
        rig.present(rig.clock(0.1), connected_client);
        assert!(rig.view().action().unwrap().1 >= last);
        heard.extend(rig.view().fired);
        assert_eq!(heard, ["idle.start"], "client {connected_client}");
    }
}

#[test]
fn a_pawn_taken_over_between_ticks_shows_its_own_weapon() {
    let mut rig = rifle();
    rig.tick(Press::Nothing);
    rig.tick(Press::Reload);
    rig.tick_for(9);
    rig.present_at(0.5);
    assert_eq!(rig.view().action().unwrap().0, Action::Reload);

    let old = rig.pawn;
    let next = rig.spawn_pawn();
    let mut held = Inventory::default();
    let spare = {
        let mut registry = rig.ctx.registry.borrow_mut();
        let spare = registry.spawn(Default::default());
        let mut component = registry
            .get_component::<WeaponComponent>(rig.weapons[0])
            .unwrap()
            .clone();
        component.state = Default::default();
        registry.set_component(spare, component).unwrap();
        let named = registry
            .get_component::<postretro_entities::DescriptorProvenance>(rig.weapons[0])
            .unwrap()
            .clone();
        registry.set_component(spare, named).unwrap();
        held.wieldables[0] = Some(spare);
        registry.set_component(next, held).unwrap();
        registry.mark_local_player_pawn(next).unwrap();
        spare
    };
    rig.pawn = next;
    rig.present(between_ticks(0.7, 0.002), false);
    let view = rig.view();
    assert_eq!(view.action().unwrap().0, Action::Idle);
    assert_eq!(
        view.blend().unwrap().weight(),
        1.0,
        "no fade out of the other"
    );
    assert_eq!(view.fired, ["idle.start"], "nothing the other still owed");
    assert_eq!(rig.actions.view_layer(rig.weapons[0]).blend(), None);
    assert!(rig.actions.view_layer(spare).blend().is_some());
    let body = rig.layer_on(next).blend().unwrap();
    assert_eq!(body.weight(), 1.0);
    assert_eq!(rig.layer_on(old).blend(), None);

    // Taken over once the view was presented: the old one's clip is not the new one's.
    rig.ctx
        .registry
        .borrow_mut()
        .mark_local_player_pawn(old)
        .unwrap();
    let content = rig.ctx.data_registry.borrow();
    let mut registry = rig.ctx.registry.borrow_mut();
    let clock = between_ticks(0.8, 0.002);
    let actions = &mut rig.actions;
    actions.present(&mut registry, &content, &rig.store, Some(old), false, clock);
    drop((registry, content));
    assert_eq!(rig.layer_on(old).blend(), None);
}

/// A way for the weapon in hand to go.
type Goes<'a> = &'a dyn Fn(&MachineRig, EntityId);

/// Dropped, taken by a disarm, or despawned under the hand that still names it.
#[test]
fn a_weapon_gone_mid_action_leaves_no_pose_and_no_arms() {
    let empty_hand = |rig: &MachineRig, _| {
        let mut registry = rig.ctx.registry.borrow_mut();
        registry
            .set_component(rig.pawn, Inventory::default())
            .unwrap();
    };
    let despawn = |rig: &MachineRig, weapon| {
        rig.ctx.registry.borrow_mut().despawn(weapon).unwrap();
    };
    let goes: [Goes<'_>; 3] = [&empty_hand, &despawn, &|rig, weapon| {
        empty_hand(rig, weapon);
        despawn(rig, weapon);
    }];
    for (index, gone) in goes.into_iter().enumerate() {
        for ticks in [0, 1] {
            let label = format!("{index}, after {ticks} ticks");
            let mut rig = rifle();
            rig.tick(Press::Nothing);
            rig.tick(Press::Reload);
            rig.tick_for(9);
            rig.present_at(0.5);
            let weapon = rig.weapons[0];
            gone(&rig, weapon);
            for _ in 0..ticks {
                rig.observe(&Default::default());
            }
            rig.present(rig.clock(0.7), false);
            {
                // The arms draw with the weapon, or not at all.
                let registry = rig.ctx.registry.borrow();
                let content = rig.ctx.data_registry.borrow();
                let quick = rig.actions.swing_in_view().quick;
                let quick = quick.map(|quick| quick.weapon);
                let drawn = drawn_viewmodels(&registry, rig.pawn, &content, None, quick);
                assert_eq!(drawn, [None, None], "{label}");
            }
            if ticks == 0 {
                continue;
            }
            assert_eq!(rig.actions.view_layer(weapon).blend(), None, "{label}");
            assert_eq!(
                rig.actions.view_clips(),
                ResolvedClips::default(),
                "{label}"
            );
            assert_eq!(rig.actions.view_sounds().count(), 0, "{label}");
        }
    }
}

/// The same ticks, drawn once each, and with the frames of a pause, of a hitch and of no
/// length at all among them.
#[test]
fn events_are_paid_once_and_in_order_through_pauses_and_hitches() {
    let press = |tick: u32| match tick {
        5 => Press::Reload,
        50 => Press::Fire,
        _ => Press::Nothing,
    };
    let mark = |rig: &mut MachineRig, heard: &mut Vec<String>, raised: &mut usize| {
        heard.extend(rig.view().fired);
        *raised += rig.actions.view_emits().count();
    };
    let seated = |rig: &MachineRig| {
        rig.reload_mod(|entities| {
            let clips = entities[0].weapon.as_mut().unwrap().clips.as_mut();
            let mut reload = view_entry(Action::Reload, FADE_MS);
            reload.events.get_mut("late").unwrap().emits = Some("seated".to_owned());
            clips.unwrap().view.reload = Some(reload);
        });
    };

    let mut smooth = rifle();
    seated(&smooth);
    let (mut expected, mut raised) = (Vec::new(), 0);
    for tick in 0..90 {
        smooth.tick(press(tick));
        smooth.present(smooth.clock(0.0), false);
        mark(&mut smooth, &mut expected, &mut raised);
    }
    assert_eq!(raised, 1);
    assert!(expected.len() >= 8, "{expected:?}");

    let mut rig = rifle();
    seated(&rig);
    let (mut heard, mut raised) = (Vec::new(), 0);
    let mut tick = 0;
    // However long it took, a frame runs fifteen ticks at most.
    for ticks in [1, 5, 3, 15, 1, 15, 15, 2, 15, 15, 3] {
        for _ in 0..ticks {
            rig.tick(press(tick));
            tick += 1;
        }
        let clock = |alpha, ticks, frame_dt| FrameClock {
            ticks,
            ..between_ticks(alpha, frame_dt)
        };
        rig.present(clock(0.0, ticks, 4.0), false);
        mark(&mut rig, &mut heard, &mut raised);
        let mut last = rig.view().action().unwrap();
        // No time passes, then some of a tick, then a stop with the menu up.
        for (alpha, frame_dt) in [(0.0, 0.0), (0.0, 0.0), (0.4, 0.006), (0.4, 0.0), (0.4, 9.0)] {
            rig.present(clock(alpha, 0, frame_dt), false);
            mark(&mut rig, &mut heard, &mut raised);
            let shown = rig.view().action().unwrap();
            assert_eq!(shown.0, last.0, "tick {tick}");
            assert!(shown.1 >= last.1, "tick {tick}: {last:?}, then {shown:?}");
            if frame_dt == 0.0 && alpha == 0.0 {
                assert_eq!(shown, last, "tick {tick}");
            }
            last = shown;
        }
    }
    assert_eq!(tick, 90);
    assert_eq!(heard, expected);
    assert_eq!(raised, 1);
}

// Past a seam the player is another pawn with other weapons, mid-reload: its clip
// goes on from where it was, and no mark plays twice.
#[test]
fn a_reload_shows_on_through_a_swap() {
    let mut stayed = rifle();
    let mut crossed = rifle();
    for rig in [&mut stayed, &mut crossed] {
        rig.play(Press::Reload, 12);
        assert_eq!(rig.view().action().unwrap().0, Action::Reload);
    }
    let heirs = {
        let mut registry = crossed.ctx.registry.borrow_mut();
        crate::seam_carry::tests::cross(&mut registry, crossed.pawn)
    };
    crossed.pawn = heirs.of(crossed.pawn).unwrap();
    crossed.weapons[0] = heirs.of(crossed.weapons[0]).unwrap();
    crossed.actions.pass_to(&heirs);

    let mut reloaded = false;
    for frame in 0..40 {
        let [stayed, crossed] = [&mut stayed, &mut crossed].map(|rig| {
            rig.tick(Press::Nothing);
            let body = rig.frame(0.5);
            let view = rig.view();
            (view.action(), view.fired, body.action(), body.fired)
        });
        assert_eq!(stayed, crossed, "frame {frame}");
        assert!(crossed.0.is_some() && crossed.2.is_some(), "it shows");
        reloaded |= stayed.1.iter().any(|mark| mark == "reload.end");
    }
    assert!(reloaded, "it went on to its end");
}

#[test]
fn a_swap_nobody_stands_in_past_leaves_no_clip() {
    let mut rig = rifle();
    rig.play(Press::Reload, 12);
    rig.actions.pass_to(&Default::default());
    assert_eq!(rig.actions.view_layer(rig.weapons[0]).blend(), None);
}
