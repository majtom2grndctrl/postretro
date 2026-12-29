// The local body's actions over the weapon machine that drives them: reloads,
// shells, switches and shots as the sim runs them.
// See: context/lib/entity_model.md §Components (Weapon clips)

use WeaponClipAction as Action;
use postretro_entities::components::inventory::Inventory;
use postretro_entities::components::mesh::ActionFrom;
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::components::wieldable_state::WieldableState;
use postretro_entities::provenance::DescriptorSpawnPath;
use postretro_entities::{AmmoReserve, Emitter, EntityId, WeaponEmission};
use postretro_foundation::{
    ActivationCharge, ActivationLane, ActivationStepDescriptor, ActivationTrigger,
    PlayerMovementComponent, ReloadStyle, ShotId, WeaponClipAction, WeaponDescriptor,
};

use super::dev_body_test_fixtures::DevBody;
use super::machine_test_fixtures::{
    MachineRig, Press, Shown, TICK_MS, fired, mirror_in_view, provenance, reloading, weapon,
};
use super::{TickOutcome, WeaponActions};
use crate::weapon::{ClientPullPresentation, client_pull_effects};

const EPSILON: f32 = 1.0e-3;
const RELOAD_MARKS: [&str; 4] = ["reload.start", "reload.early", "reload.late", "reload.end"];

/// One rifle that reloads in `ms`, `missing` rounds short.
fn rifle(actions: &[Action], style: ReloadStyle, ms: u32, missing: u32) -> MachineRig {
    let rig = MachineRig::new(vec![weapon("rifle", actions, |weapon| {
        weapon.resource = reloading(style, ms);
    })]);
    rig.edit_weapon(0, |weapon| weapon.magazine -= missing);
    rig
}

fn state(rig: &MachineRig, slot: usize) -> WieldableState {
    let registry = rig.ctx.registry.borrow();
    let weapon = registry.get_component::<WeaponComponent>(rig.weapons[slot]);
    weapon.unwrap().state
}

#[track_caller]
fn assert_action(shown: &Shown, action: Action, time: f32) {
    let (played, at) = shown.action().expect("an action shows");
    assert_eq!(played, action);
    assert!(
        (at - time).abs() < EPSILON,
        "{action:?} at {at} s, not {time}"
    );
}

/// The frame half way into the `tick`th tick of an action over `total_ms`.
fn half_way_into(tick: usize, total_ms: u32) -> f32 {
    (tick as f32 + 0.5) * TICK_MS / total_ms as f32
}

/// The dev mod's own rifle and player, on the real machine.
#[test]
fn example_rifle_reload_plays_its_body_state() {
    let body = DevBody::new();
    let clips = &body.model.clips;
    let [idle, reloading] = ["idle_aiming", "reloading"].map(|name| {
        let index = clips.iter().position(|clip| clip.name == name);
        index.unwrap_or_else(|| panic!("the dev clips have `{name}`"))
    });
    let (pawn, rifle) = (body.pawn, body.rifle);
    let mut rig = body.into_machine();
    let magazine = |rig: &MachineRig| {
        let registry = rig.ctx.registry.borrow();
        registry
            .get_component::<WeaponComponent>(rifle)
            .unwrap()
            .magazine
    };
    let full = magazine(&rig);
    rig.weapons = vec![rifle];
    rig.edit_weapon(0, |weapon| weapon.magazine -= 5);
    rig.tick_for(2);
    rig.present_at(0.5);
    let playing = |rig: &MachineRig| {
        let shown = rig.layer_on(pawn).blend().and_then(|blend| blend.to());
        shown.expect("a clip shows")
    };
    assert_eq!(playing(&rig).clip_index, idle, "at rest");

    rig.tick(Press::Reload);
    let mut last = -1.0;
    let mut ticks = 0;
    while state(&rig, 0) == WieldableState::Reloading {
        rig.present_at(0.5);
        let clip = playing(&rig);
        assert_eq!(clip.clip_index, reloading);
        assert!(clip.time > last, "{last} s, then {}", clip.time);
        last = clip.time;
        rig.tick(Press::Nothing);
        ticks += 1;
    }
    assert!(ticks > 80, "a second and a half: {ticks} ticks");
    assert_eq!(magazine(&rig), full);
    rig.tick_for(20);
    rig.present_at(0.5);
    assert_eq!(playing(&rig).clip_index, idle, "at rest again");
}

#[test]
fn a_reload_keeps_its_latched_pace() {
    let mut rig = rifle(&[Action::Reload], ReloadStyle::Magazine, 500, 3);
    rig.tick(Press::Nothing);
    let mut frames = rig.play(Press::Reload, 10);
    // Twice as fast from here, for the next reload alone.
    rig.reload_at_speed(2.0);
    frames.extend(rig.play(Press::Nothing, 19));
    for (tick, frame) in frames.iter().enumerate() {
        assert_action(frame, Action::Reload, half_way_into(tick, 500));
    }
    let early = frames
        .iter()
        .position(|frame| frame.fired.contains(&"reload.early".into()));
    assert_eq!(early, Some(9), "150 ms in, as it began");
    frames.extend(rig.play(Press::Nothing, 3));
    assert_eq!(fired(&frames), RELOAD_MARKS);

    rig.edit_weapon(0, |weapon| weapon.magazine -= 3);
    let frames = rig.play(Press::Reload, 14);
    for (tick, frame) in frames.iter().enumerate() {
        assert_action(frame, Action::Reload, half_way_into(tick, 250));
    }
}

/// The switch pressed on the very tick a reload completes, with no frame drawn since
/// the reload was young.
#[test]
fn a_reload_that_completes_on_a_switch_press_pays_its_events_first() {
    // Whole ticks, and a part of one more.
    for (ms, ticks) in [(500, 30), (505, 31)] {
        for last_frame in [None, Some(4)] {
            let mut rig = MachineRig::new(vec![
                weapon("rifle", &[Action::Reload, Action::PutAway], |weapon| {
                    weapon.resource = reloading(ReloadStyle::Magazine, ms);
                    weapon.lower_ms = 200;
                }),
                weapon("pistol", &[], |_| {}),
            ]);
            rig.edit_weapon(0, |weapon| weapon.magazine -= 3);
            let mut frames = Vec::new();
            for tick in 0..ticks {
                rig.tick(match tick {
                    0 => Press::Reload,
                    _ if tick == ticks - 1 => Press::Select(1),
                    _ => Press::Nothing,
                });
                if Some(tick) == last_frame {
                    frames.push(rig.frame(0.5));
                }
            }
            assert_eq!(state(&rig, 0), WieldableState::Lowering);
            frames.push(rig.frame(0.5));
            let expected = [&RELOAD_MARKS[..], &["putAway.start"]].concat();
            assert_eq!(fired(&frames), expected, "{ms} ms, framed {last_frame:?}");
        }
    }
}

#[test]
fn each_shell_plays_once_and_fire_cancels_the_rest() {
    let actions = [Action::Reload, Action::Fire];
    // Shells that are no whole number of ticks, so each carries into the next; some
    // shorter than a frame, and some than a tick.
    for (ms, one_frame) in [(320, false), (320, true), (40, true), (20, true), (7, true)] {
        let mut rig = rifle(&actions, ReloadStyle::PerShell, ms, 3);
        rig.tick(Press::Nothing);
        let ticks = (3.0 * ms as f32 / TICK_MS).ceil() as u32 + 1;
        let frames = if one_frame {
            rig.tick(Press::Reload);
            rig.tick_for(ticks);
            vec![rig.frame(0.5)]
        } else {
            rig.play(Press::Reload, ticks)
        };
        let shells = [RELOAD_MARKS; 3].concat();
        assert_eq!(fired(&frames), shells, "{ms} ms, one frame: {one_frame}");
        assert_eq!(state(&rig, 0), WieldableState::Idle);
    }

    let mut rig = rifle(&actions, ReloadStyle::PerShell, 320, 3);
    rig.tick(Press::Nothing);
    // One shell, and past the early mark of the next.
    let mut frames = rig.play(Press::Reload, 28);
    let expected = [&RELOAD_MARKS[..], &RELOAD_MARKS[..2]].concat();
    assert_eq!(fired(&frames), expected);
    assert_eq!(rig.shots, 0);
    rig.tick(Press::Fire);
    assert_eq!(rig.shots, 1, "the pull that cancels it also fires");
    let shot = rig.frame(0.0);
    assert_action(&shot, Action::Fire, 0.0);
    assert_eq!(shot.fired, ["fire.start"]);
    frames = rig.play(Press::Nothing, 80);
    assert_eq!(fired(&frames), ["fire.early", "fire.late", "fire.end"]);
}

/// A shell carries what the last ran over, so the clip moves by a tick across the
/// boundary too.
#[test]
fn a_shell_starts_where_the_last_ran_over_to() {
    let mut rig = rifle(&[Action::Reload], ReloadStyle::PerShell, 320, 3);
    let frames = rig.play(Press::Reload, 56);
    for (tick, frame) in frames.iter().enumerate() {
        let shells = (tick as f32 + 0.5) * TICK_MS / 320.0;
        // A shell's first tick shows what is left of the last as its own start.
        let expected = shells.fract();
        let (_, time) = frame.action().expect("the reload shows");
        let apart = (time - expected).abs();
        let tick_share = TICK_MS / 320.0;
        assert!(
            apart < EPSILON || expected > 1.0 - tick_share || time < tick_share,
            "tick {tick}: {time} s, not {expected}"
        );
    }
}

#[test]
fn a_switch_press_cuts_the_reload_without_a_step() {
    let actions = [Action::Reload, Action::PutAway, Action::Draw];
    let slow = |weapon: &mut WeaponDescriptor| {
        weapon.resource = reloading(ReloadStyle::Magazine, 500);
        weapon.lower_ms = 300;
    };
    let mut rig = MachineRig::new(vec![
        weapon("rifle", &actions, slow),
        weapon("pistol", &actions, |weapon| weapon.raise_ms = 200),
    ]);
    rig.edit_weapon(0, |weapon| weapon.magazine -= 3);
    rig.set_crossfade(Action::PutAway, 100.0);
    rig.tick(Press::Nothing);
    let mut frames = rig.play(Press::Reload, 20);
    let (_, reached) = frames.last().unwrap().action().unwrap();

    rig.tick(Press::Select(1));
    let press = rig.frame(0.0);
    assert_action(&press, Action::PutAway, 0.0);
    let blend = press.blend().unwrap();
    assert_eq!(blend.weight(), 0.0, "all of it still the reload's pose");
    let ActionFrom::Clip(left) = blend.from() else {
        panic!("leaves {:?}", blend.from())
    };
    let step = left.time - reached;
    assert!((0.0..=TICK_MS / 500.0).contains(&step), "stepped {step} s");
    frames.push(press);
    frames.extend(rig.play(Press::Nothing, 32));
    let expected = [
        &RELOAD_MARKS[..2],
        &[
            "putAway.start",
            "putAway.early",
            "putAway.late",
            "putAway.end",
        ],
        &["draw.start", "draw.early", "draw.late", "draw.end"],
    ];
    assert_eq!(fired(&frames), expected.concat());

    // With no clip for it the motion layer lowers the weapon, and the reload fades out
    // of the pose it reached meanwhile.
    let mut rifle = weapon("rifle", &[Action::Reload], slow);
    mirror_in_view(&mut rifle, 100.0);
    let mut rig = MachineRig::with_views(vec![rifle, weapon("pistol", &[], |_| {})]);
    rig.edit_weapon(0, |weapon| weapon.magazine -= 3);
    rig.tick(Press::Nothing);
    let mut frames = Vec::new();
    for tick in 0..20 {
        rig.tick(if tick == 0 {
            Press::Reload
        } else {
            Press::Nothing
        });
        frames.push(rig.view_frame(0.5));
    }
    let (_, reached) = frames.last().unwrap().action().unwrap();

    rig.tick(Press::Select(1));
    let press = rig.view_frame(0.0);
    assert_eq!(state(&rig, 0), WieldableState::Lowering);
    assert!(!rig.actions.view_clips().put_away);
    let blend = press.blend().unwrap();
    assert_eq!((blend.to(), blend.weight()), (None, 0.0));
    let ActionFrom::Clip(left) = blend.from() else {
        panic!("leaves {:?}", blend.from())
    };
    let step = left.time - reached;
    assert!((0.0..=TICK_MS / 500.0).contains(&step), "stepped {step} s");
    frames.push(press);
    for _ in 0..32 {
        rig.tick(Press::Nothing);
        frames.push(rig.view_frame(0.5));
    }
    assert_eq!(fired(&frames), RELOAD_MARKS[..2]);
}

#[test]
fn a_zero_half_plays_no_clip_and_no_event() {
    let actions = [Action::PutAway, Action::Draw];
    for (lower_ms, raise_ms) in [(200, 0), (0, 200), (0, 0)] {
        let mut rig = MachineRig::new(vec![
            weapon("rifle", &actions, |weapon| weapon.lower_ms = lower_ms),
            weapon("pistol", &actions, |weapon| weapon.raise_ms = raise_ms),
        ]);
        rig.tick(Press::Nothing);
        let frames = rig.play(Press::Select(1), 30);
        let mut expected = Vec::new();
        for (ms, action) in [(lower_ms, Action::PutAway), (raise_ms, Action::Draw)] {
            let shown = frames.iter().filter_map(Shown::action);
            let mut times = shown.filter(|(played, _)| *played == action).peekable();
            assert_eq!(times.peek().is_some(), ms > 0, "{action:?} of {ms} ms");
            if ms > 0 {
                let marks = ["start", "early", "late", "end"];
                expected.extend(marks.map(|mark| format!("{}.{mark}", action.key())));
            }
        }
        assert_eq!(fired(&frames), expected, "{lower_ms} / {raise_ms}");
    }
}

fn automatic(weapon: &mut WeaponDescriptor) {
    weapon.primary.trigger = ActivationTrigger::Hold;
    weapon.primary.recovery_ms = 100.0;
}

/// Primary fire held, a burst from one press, and the secondary alike.
#[test]
fn every_shot_restarts_fire() {
    let burst = |weapon: &mut WeaponDescriptor| {
        let shot = weapon.primary.steps[0].clone();
        let wait = ActivationStepDescriptor::Wait { duration_ms: 80.0 };
        weapon.primary.steps = vec![shot.clone(), wait.clone(), shot.clone(), wait, shot];
    };
    let secondary = |weapon: &mut WeaponDescriptor| {
        weapon.secondary = Some(weapon.primary.clone());
    };
    type Edit<'a> = &'a dyn Fn(&mut WeaponDescriptor);
    let cases: [(&str, Edit, Press, Press, u32); 3] = [
        ("held", &automatic, Press::Fire, Press::HoldFire, 4),
        ("burst", &burst, Press::Fire, Press::Nothing, 3),
        ("secondary", &secondary, Press::Secondary, Press::Nothing, 1),
    ];
    for (case, edit, press, after, at_least) in cases {
        let mut rig = MachineRig::new(vec![weapon("gun", &[Action::Fire, Action::Idle], edit)]);
        rig.tick(Press::Nothing);
        rig.frame(0.5);
        let mut since_shot = None;
        let mut starts = 0;
        for tick in 0..30 {
            let before = rig.shots;
            rig.tick(if tick == 0 { press } else { after });
            since_shot = if rig.shots > before {
                Some(0)
            } else {
                since_shot.map(|ticks: usize| ticks + 1)
            };
            let frame = rig.frame(0.5);
            starts += fired(&[frame])
                .iter()
                .filter(|mark| **mark == "fire.start")
                .count();
            // The clip outlasts every gap, at its own rate.
            let ticks = since_shot.expect("the press fires at once");
            assert_action(&rig.frame(0.5), Action::Fire, half_way_into(ticks, 1000));
        }
        assert!(rig.shots >= at_least, "{case}: {} shots", rig.shots);
        assert_eq!(starts, rig.shots as usize, "{case}: once a shot");
    }

    // One shorter than the gap is back at rest before the next.
    let mut rig = MachineRig::new(vec![weapon(
        "gun",
        &[Action::Fire, Action::Idle],
        automatic,
    )]);
    rig.load_models(0.05);
    rig.tick(Press::Fire);
    assert_action(&rig.frame(0.5), Action::Fire, half_way_into(0, 1000));
    rig.tick(Press::HoldFire);
    rig.tick(Press::HoldFire);
    rig.tick(Press::HoldFire);
    assert_eq!(rig.shots, 1);
    // The clip was over 50 ms after the shot.
    let since_end = 3.5 * TICK_MS / 1000.0 - 0.05;
    assert_action(&rig.frame(0.5), Action::Idle, since_end);
}

/// The held trigger fires the weapon that a drop put in hand on the very tick it
/// arrives. A shot of the dropped one leaves the new one at rest.
#[test]
fn a_weapon_that_arrives_firing_plays_its_own_shot() {
    let actions = [Action::Fire, Action::Idle];
    let pair = || {
        MachineRig::new(vec![
            weapon("dropped", &actions, automatic),
            weapon("taken", &actions, automatic),
        ])
    };
    let drop_first = |rig: &MachineRig| {
        let mut registry = rig.ctx.registry.borrow_mut();
        crate::sim::release_wieldable_for_test(&mut registry, rig.pawn, 0).unwrap();
    };

    let mut rig = pair();
    rig.tick(Press::Nothing);
    rig.frame(0.5);
    drop_first(&rig);
    rig.tick(Press::HoldFire);
    assert_eq!(rig.shots, 1, "the new weapon fires at once");
    let arrived = rig.frame(0.5);
    assert_action(&arrived, Action::Fire, half_way_into(0, 1000));
    assert!(arrived.fired.iter().any(|mark| mark == "fire.start"));

    let mut rig = pair();
    rig.tick(Press::Fire);
    rig.frame(0.5);
    let shot = rig.weapon_events.clone();
    assert!(shot.iter().any(WeaponEmission::is_shot));
    drop_first(&rig);
    rig.observe(&TickOutcome {
        weapon_events: &shot,
        shot_weapon: Some(rig.weapons[0]),
        ..TickOutcome::default()
    });
    let arrived = rig.frame(0.5);
    assert_eq!(arrived.action().unwrap().0, Action::Idle);
    assert!(!arrived.fired.iter().any(|mark| mark == "fire.start"));
}

#[test]
fn charge_wait_dry_silent_and_quick_melee_shots_play_no_fire() {
    let actions = [Action::Fire, Action::Idle];
    // A charge shows idle for as long as it is held, and its shot fires on release.
    let mut rig = MachineRig::new(vec![weapon("charger", &actions, |weapon| {
        weapon.primary.trigger = ActivationTrigger::Press;
        weapon.primary.charge = Some(ActivationCharge {
            min_ms: 100.0,
            full_ms: 200.0,
            interrupted_by: None,
            view: None,
            body: None,
        });
    })]);
    for tick in 0..30 {
        rig.tick(if tick == 0 {
            Press::Fire
        } else {
            Press::HoldFire
        });
        assert_eq!(rig.frame(0.5).action().unwrap().0, Action::Idle);
    }
    assert_eq!(rig.shots, 0);
    assert!(matches!(state(&rig, 0), WieldableState::Charging(_)));
    rig.tick(Press::Release);
    assert_eq!(rig.shots, 1);
    assert_action(&rig.frame(0.0), Action::Fire, 0.0);

    // A burst waits out its next shot at idle, once the last one's clip is over.
    let mut rig = MachineRig::new(vec![weapon("burst", &actions, |weapon| {
        let shot = weapon.primary.steps[0].clone();
        let wait = ActivationStepDescriptor::Wait { duration_ms: 200.0 };
        weapon.primary.steps = vec![shot.clone(), wait, shot];
    })]);
    rig.load_models(0.05);
    rig.tick(Press::Fire);
    assert_eq!(rig.frame(0.5).action().unwrap().0, Action::Fire);
    rig.tick_for(3);
    let mut waited = 0;
    while rig.shots == 1 && waited < 20 {
        assert_eq!(rig.frame(0.5).action().unwrap().0, Action::Idle);
        rig.tick(Press::Nothing);
        waited += 1;
    }
    assert_eq!((rig.shots, waited), (2, 9), "12 ticks after the first");
    assert_action(&rig.frame(0.0), Action::Fire, 0.0);

    // An empty magazine clicks.
    let mut rig = rifle(&actions, ReloadStyle::Magazine, 500, 8);
    let pawn = rig.pawn;
    let empty = AmmoReserve::new();
    rig.ctx
        .registry
        .borrow_mut()
        .set_component(pawn, empty)
        .unwrap();
    let frames = rig.play(Press::Fire, 5);
    assert_eq!(rig.shots, 0);
    let mut shown = frames.iter().filter_map(Shown::action);
    assert!(shown.all(|(action, _)| action == Action::Idle));

    // A shot presented as anything but a shot, one that is another pawn's, and
    // a quick melee punch over the rifle.
    let emission = |address, id| WeaponEmission {
        sounds: None,
        action: None,
        shot_id: None,
        address,
        emitter: Emitter::Entity {
            id,
            origin: Default::default(),
        },
        weapon: Some("rifle".to_owned()),
        shooter: None,
        damage_type: None,
        origin: None,
    };
    let silent = client_pull_effects(ClientPullPresentation::Silent, false, true).addresses;
    let dry = client_pull_effects(ClientPullPresentation::DryFire, false, true).addresses;
    let mut events: Vec<_> = silent
        .into_iter()
        .chain(dry)
        .map(|at| emission(at, pawn))
        .collect();
    events.push(emission("activate", EntityId::from_raw(900)));
    let punch = ShotId {
        pawn: 1,
        start_tick: 7,
        lane: ActivationLane::Quick,
        ordinal: 0,
    };
    events.push(WeaponEmission {
        shot_id: Some(punch),
        ..emission("activate", pawn)
    });
    let outcome = |weapon_events| TickOutcome {
        weapon_events,
        ..TickOutcome::default()
    };
    rig.observe(&outcome(&events));
    assert_eq!(rig.frame(0.5).action().unwrap().0, Action::Idle);
    rig.observe(&outcome(&[emission("activate", pawn)]));
    assert_action(&rig.frame(0.0), Action::Fire, 0.0);
}

/// A weapon that reloads, is put away for another like it, and fires.
fn busy_pair(actions: &[Action]) -> MachineRig {
    let gun = |name| {
        weapon(name, actions, |weapon| {
            weapon.resource = reloading(ReloadStyle::Magazine, 300);
            (weapon.lower_ms, weapon.raise_ms) = (200, 200);
        })
    };
    let rig = MachineRig::new(vec![gun("rifle"), gun("pistol")]);
    rig.edit_weapon(0, |weapon| weapon.magazine -= 3);
    rig
}

#[test]
fn idle_holds_under_every_unauthored_action() {
    let mut rig = busy_pair(&[Action::Idle]);
    // It runs on through a reload and a shot, and starts over with another weapon.
    let mut frames = rig.play(Press::Reload, 25);
    frames.extend(rig.play(Press::Fire, 5));
    assert_eq!(rig.shots, 1);
    frames.extend(rig.play(Press::Select(1), 12));
    // The other is in hand from the last of these.
    let taken = frames.pop().unwrap();
    assert_action(&taken, Action::Idle, half_way_into(0, 1000));
    for (tick, frame) in frames.iter().enumerate() {
        assert_action(frame, Action::Idle, half_way_into(tick, 1000));
    }
    assert_eq!(state(&rig, 1), WieldableState::Raising);
    for (tick, frame) in rig.play(Press::Nothing, 20).iter().enumerate() {
        assert_action(frame, Action::Idle, half_way_into(tick + 1, 1000));
    }
}

#[test]
fn a_reload_only_weapon_rests_elsewhere() {
    let mut rig = busy_pair(&[Action::Reload]);
    let frames = rig.play(Press::Reload, 17);
    assert!(
        frames
            .iter()
            .all(|frame| frame.action().unwrap().0 == Action::Reload)
    );
    let mut rest = rig.play(Press::Nothing, 5);
    rest.extend(rig.play(Press::Fire, 5));
    assert_eq!(rig.shots, 1);
    rest.extend(rig.play(Press::Select(1), 40));
    assert_eq!(state(&rig, 1), WieldableState::Idle);
    // The reload ends inside the first tick of these.
    assert!(rest.iter().skip(1).all(|frame| frame.blend().is_none()));
}

/// A pawn that drops what it holds, takes it up again and is replaced: a body goes on
/// drawing through the first two, and the third is another body.
#[test]
fn a_dropped_weapon_ends_its_action_and_another_pawn_starts_afresh() {
    let mut rig = rifle(
        &[Action::Reload, Action::Idle],
        ReloadStyle::Magazine,
        500,
        3,
    );
    rig.set_crossfade(Action::Reload, 100.0);
    rig.tick(Press::Nothing);
    rig.play(Press::Reload, 14);
    let inventory = |rig: &MachineRig| {
        let registry = rig.ctx.registry.borrow();
        registry
            .get_component::<Inventory>(rig.pawn)
            .unwrap()
            .clone()
    };
    let held = inventory(&rig);
    let hold = |rig: &MachineRig, pawn, inventory: Inventory| {
        let mut registry = rig.ctx.registry.borrow_mut();
        registry.set_component(pawn, inventory).unwrap();
    };
    hold(&rig, rig.pawn, Inventory::default());
    rig.tick(Press::Nothing);
    let dropped = rig.frame(0.5);
    assert_eq!(dropped.fired, [""; 0], "the reload was cut");
    let blend = dropped.blend().expect("the body fades out of it");
    assert_eq!(blend.to(), None);
    rig.tick_for(8);
    assert_eq!(rig.frame(0.5).blend(), None);

    // The weapon itself still says it reloads, some way in.
    let half_done = held.clone();
    hold(&rig, rig.pawn, held);
    rig.observe(&TickOutcome::default());
    let taken = rig.frame(0.5);
    assert_eq!(taken.action().unwrap().0, Action::Reload);
    assert_eq!(taken.fired, [""; 0], "what it passed is over");

    let old = rig.pawn;
    let successor = rig.spawn_pawn();
    hold(&rig, old, Inventory::default());
    hold(&rig, successor, half_done);
    let marked = rig
        .ctx
        .registry
        .borrow_mut()
        .mark_local_player_pawn(successor);
    marked.unwrap();
    rig.pawn = successor;
    rig.tick(Press::Nothing);
    let first = rig.frame(0.5);
    let blend = first.blend().unwrap();
    assert_eq!(
        blend.weight(),
        1.0,
        "a body first drawn fades out of nothing"
    );
    assert_eq!(rig.layer_on(old).blend(), None, "no longer local");
}

/// The next level starts on its own pose, owing nothing, however the last one ended.
#[test]
fn a_level_change_forgets_the_action() {
    let mut rig = rifle(&[Action::Reload], ReloadStyle::Magazine, 500, 3);
    rig.play(Press::Reload, 14);
    rig.actions.clear_level();
    assert!(rig.actions.links.is_empty());
    rig.present_at(0.5);
    let body = rig.layer_on(rig.pawn).blend().unwrap();
    for blend in [rig.view().blend().unwrap(), body] {
        assert_eq!(blend.weight(), 1.0, "it fades out of nothing");
    }
    assert_eq!(rig.view().fired, [""; 0], "what it had passed is over");
}

#[test]
fn an_npc_with_the_states_plays_no_body_action() {
    let mut rig = rifle(
        &[Action::Reload, Action::Idle],
        ReloadStyle::Magazine,
        500,
        3,
    );
    // The player's own body with nobody's movement, a reloading rifle in its hand.
    let npc = rig.spawn_pawn();
    {
        let mut registry = rig.ctx.registry.borrow_mut();
        registry
            .remove_component::<PlayerMovementComponent>(npc)
            .unwrap();
    }
    rig.tick(Press::Reload);
    {
        let mut registry = rig.ctx.registry.borrow_mut();
        let weapon = registry.get_component::<WeaponComponent>(rig.weapons[0]);
        let weapon = weapon.unwrap().clone();
        assert_eq!(weapon.state, WieldableState::Reloading);
        let own = registry.spawn(Default::default());
        registry.set_component(own, weapon).unwrap();
        let rifle = provenance("rifle", DescriptorSpawnPath::DefaultWeapon);
        registry.set_component(own, rifle).unwrap();
        let mut hand = Inventory::default();
        hand.wieldables[0] = Some(own);
        registry.set_component(npc, hand).unwrap();
    }
    rig.tick(Press::Nothing);
    assert_eq!(rig.frame(0.5).action().unwrap().0, Action::Reload);
    assert_eq!(rig.layer_on(npc).blend(), None);

    // Nor when something names it as the pawn, though all its clips resolve.
    let mut actions = WeaponActions::default();
    let clock = rig.clock(0.5);
    let content = rig.ctx.data_registry.borrow();
    let nothing = TickOutcome::default();
    let mut registry = rig.ctx.registry.borrow_mut();
    let named = Some(npc);
    actions.observe_tick(
        &registry,
        &content,
        &rig.store,
        named,
        clock.tick_dt,
        nothing,
    );
    actions.present(&mut registry, &content, &rig.store, named, false, clock);
    drop((registry, content));
    assert_eq!(rig.layer_on(npc).blend(), None);
}
