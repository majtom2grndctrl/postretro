// The first-person weapon over the machine that drives it: its clips, its fades, its
// sounds, and what a connected client's does. Where the view and the body agree,
// `machine_tests.rs` checks both.
// See: context/lib/entity_model.md §Components (Weapon clips)

use WeaponClipAction as Action;
use glam::Mat4;
use postretro_entities::components::inventory::Inventory;
use postretro_entities::components::mesh::ActionFrom;
use postretro_entities::{
    Emitter, EntityId, EntityTypeDescriptor, Recipients, SystemReactionCommand, WeaponEmission,
};
use postretro_foundation::{
    ReloadStyle, ViewClipEntry, ViewClipEvent, WeaponClipAction, WeaponClips, WeaponSounds,
};
use postretro_model::fade_store::FadePoseStore;
use postretro_sim::scripting_systems::reaction_scheduler::SchedulerRole;
use serde_json::json;

use super::clip_marks_test_fixtures::{Reactions, primitive};
use super::dev_body_test_fixtures::DevBody;
use super::machine_test_fixtures::{
    MachineRig, Press, Shown, TICK, VIEW, fired, mirror_in_view, reloading, weapon,
};
use crate::runtime_movers::KinematicMoverRenderCollector;
use crate::scripting_systems::hit_zones::ModelLoadWarningOwner;
use crate::scripting_systems::mesh_render::MeshRenderCollector;
use crate::scripting_systems::viewmodel_render::ViewmodelDraw;
use crate::sound_events::{AnchorScene, DescriptorSoundTable, weapon_emission_sound};
use crate::viewmodel::motion::{FrameClock, ResolvedClips};

const PUT_AWAY_MARKS: [&str; 4] = [
    "putAway.start",
    "putAway.early",
    "putAway.late",
    "putAway.end",
];
const DRAW_MARKS: [&str; 4] = ["draw.start", "draw.early", "draw.late", "draw.end"];

/// Two guns that play `actions` in both views, each clip fading in over 100 ms in the
/// first-person one. The first is three rounds short.
fn fading_pair(actions: &[Action]) -> MachineRig {
    let gun = |name| {
        let mut gun = weapon(name, actions, |weapon| {
            weapon.resource = reloading(ReloadStyle::Magazine, 500);
            (weapon.lower_ms, weapon.raise_ms) = (200, 200);
        });
        mirror_in_view(&mut gun, 100.0);
        gun
    };
    let rig = MachineRig::with_views(vec![gun("rifle"), gun("pistol")]);
    rig.edit_weapon(0, |weapon| weapon.magazine -= 3);
    rig
}

/// Tick, a frame half way into each, until the view shows `action`.
fn view_until(rig: &mut MachineRig, action: Action) -> Shown {
    for _ in 0..60 {
        rig.tick(Press::Nothing);
        let shown = rig.view_frame(0.5);
        if shown.action().is_some_and(|(shown, _)| shown == action) {
            return shown;
        }
    }
    panic!("the view never came to {action:?}");
}

/// The dev mod's rifle, on its own viewmodel and the real machine.
#[test]
fn example_rifle_reload_plays_its_view_clip_and_runs_mag_seated() {
    const VIEWMODEL: &str = "models/cyberpunk_weapons/rifle/view.gltf";
    let mark = |sound: &str, emits: Option<&str>| ViewClipEvent {
        sound: Some(sound.to_owned()),
        emits: emits.map(str::to_owned),
    };
    let body = DevBody::new();
    body.edit_rifle(|rifle| {
        rifle.viewmodel = Some(VIEWMODEL.to_owned());
        let clips = rifle.clips.get_or_insert_with(WeaponClips::default);
        clips.view.reload = Some(ViewClipEntry {
            clip: "reload".to_owned(),
            crossfade_ms: None,
            events: [
                ("mag_out".to_owned(), mark("weapons/rifle_mag_out", None)),
                (
                    "mag_in".to_owned(),
                    mark("weapons/rifle_mag_in", Some("magSeated")),
                ),
            ]
            .into(),
        });
    });
    let rifle = body.rifle;
    let mut rig = body.into_machine();
    let content = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../content/dev");
    rig.store
        .insert_from_load(VIEWMODEL, &content, ModelLoadWarningOwner::GameSide);
    let clips = rig.store.get_by_name(VIEWMODEL).unwrap().clips.clone();
    let reload = clips.iter().position(|clip| clip.name == "reload");
    rig.weapons = vec![rifle];
    rig.edit_weapon(0, |weapon| weapon.magazine -= 5);
    rig.tick_for(2);
    assert_eq!(rig.view_frame(0.5).layer.blend(), None, "at rest");

    let mut last = -1.0;
    let mut sounds = Vec::new();
    let reactions = Reactions::new(&rig.ctx, SchedulerRole::Host);
    let rumble = json!({ "strong": 0.3, "durationMs": 60 });
    reactions.define(vec![primitive("magSeated", "rumble", None, None, rumble)]);
    let mut felt = Vec::new();
    let mut frames = 0;
    rig.tick(Press::Reload);
    loop {
        let shown = rig.view_frame(0.5);
        sounds.extend(shown.fired.clone());
        felt.extend(reactions.mark(rig.actions.view_emits()));
        let Some(clip) = shown.blend().and_then(|blend| blend.to()) else {
            break;
        };
        assert_eq!(Some(clip.clip_index), reload);
        assert!(clip.time > last, "{last} s, then {}", clip.time);
        last = clip.time;
        frames += 1;
        rig.tick(Press::Nothing);
    }
    assert!(frames > 80, "a second and a half: {frames} frames");
    assert_eq!(sounds, ["weapons/rifle_mag_out", "weapons/rifle_mag_in"]);
    let rumble = SystemReactionCommand::Rumble {
        audience: None,
        strong: 0.3,
        weak: None,
        duration_ms: 60.0,
    };
    assert_eq!(felt, [(Recipients::Local, rumble)], "`magSeated`, once");
}

/// Another weapon is another model, so it starts on its own pose. Within one weapon
/// each action fades in over its own entry.
#[test]
fn a_weapon_that_appears_starts_on_its_pose_with_no_fade() {
    let mut rig = fading_pair(&[Action::Idle, Action::PutAway, Action::Draw]);
    rig.tick(Press::Nothing);
    let spawned = rig.view_frame(0.5);
    assert_eq!(spawned.action().unwrap().0, Action::Idle);
    assert_eq!(spawned.blend().unwrap().weight(), 1.0, "a pawn's first");
    rig.tick_for(4);
    rig.view_frame(0.5);

    rig.tick(Press::Select(1));
    let lowering = rig.view_frame(0.5);
    assert_eq!(lowering.action().unwrap().0, Action::PutAway);
    let blend = lowering.blend().unwrap();
    assert!(blend.weight() < 1.0, "fading out of idle");
    assert!(matches!(blend.from(), ActionFrom::Clip(_)));

    let raised = view_until(&mut rig, Action::Draw);
    assert_eq!(raised.blend().unwrap().weight(), 1.0);
    // The layer is the weapon's in hand, and no other's.
    let rifle = rig.weapons[0];
    assert_eq!(rig.actions.view_layer(rifle).blend(), None);

    // Its own next action fades again.
    let idle = view_until(&mut rig, Action::Idle);
    assert!(idle.blend().unwrap().weight() < 1.0);
}

/// A lower no longer than a tick is over on the tick of its press, and a raise that
/// short on the tick after the swap. Both still owe their events. One of no length
/// does nothing.
#[test]
fn a_half_shorter_than_a_tick_pays_its_events() {
    let both = [PUT_AWAY_MARKS, DRAW_MARKS].concat();
    let cases: [(u32, u32, &[&str]); 8] = [
        (5, 200, &both),
        (16, 200, &both),
        (17, 200, &both),
        (200, 5, &both),
        (5, 5, &both),
        (0, 200, &DRAW_MARKS),
        (200, 0, &PUT_AWAY_MARKS),
        (0, 0, &[]),
    ];
    for (lower_ms, raise_ms, expected) in cases {
        let actions = [Action::PutAway, Action::Draw];
        let mut rig = MachineRig::new(vec![
            weapon("rifle", &actions, |weapon| weapon.lower_ms = lower_ms),
            weapon("pistol", &actions, |weapon| weapon.raise_ms = raise_ms),
        ]);
        rig.tick(Press::Nothing);
        rig.frame(0.5);
        // `frame` holds the view to what the body fires.
        let frames = rig.play(Press::Select(1), 30);
        assert_eq!(fired(&frames), expected, "{lower_ms} / {raise_ms}");
    }
}

/// Every sound the weapon makes for its own player over one reload.
fn heard_over_a_reload(edit: impl FnOnce(&mut EntityTypeDescriptor)) -> (MachineRig, Vec<String>) {
    let mut rifle = weapon("rifle", &[Action::Reload], |weapon| {
        weapon.resource = reloading(ReloadStyle::PerShell, 200);
        weapon.sounds = Some(WeaponSounds {
            reload_start: Some("key_start".to_owned()),
            reload_shell: Some("key_shell".to_owned()),
            reload_complete: Some("key_complete".to_owned()),
            ..WeaponSounds::default()
        });
    });
    mirror_in_view(&mut rifle, 0.0);
    edit(&mut rifle);
    let table = DescriptorSoundTable::build(std::slice::from_ref(&rifle));
    let mut rig = MachineRig::with_views(vec![rifle]);
    rig.edit_weapon(0, |weapon| weapon.magazine -= 1);
    rig.tick(Press::Nothing);
    rig.view_frame(0.5);
    let mut heard = Vec::new();
    for tick in 0..20 {
        rig.tick(if tick == 0 {
            Press::Reload
        } else {
            Press::Nothing
        });
        let marks = rig.view_frame(0.5).fired;
        let registry = rig.ctx.registry.borrow();
        let mut scene = AnchorScene {
            registry: &registry,
            world: None,
            movers: &mut KinematicMoverRenderCollector::new(),
        };
        for emission in &rig.weapon_events {
            if !rig.actions.view_voices(emission) {
                let request = weapon_emission_sound(&table, emission, &mut scene);
                heard.extend(request.map(|request| request.sound));
            }
        }
        heard.extend(marks);
    }
    (rig, heard)
}

#[test]
fn no_mark_sounds_twice_on_one_machine() {
    const KEYS: [&str; 3] = ["key_start", "key_shell", "key_complete"];
    let view_reload = |rifle: &mut EntityTypeDescriptor, edit: &dyn Fn(&mut ViewClipEntry)| {
        let clips = rifle.weapon.as_mut().unwrap().clips.as_mut().unwrap();
        edit(clips.view.reload.as_mut().unwrap());
    };
    // The body fires the same marks throughout, and its own player hears none.
    let (rig, heard) = heard_over_a_reload(|_| {});
    let marks = ["reload.start", "reload.early", "reload.late", "reload.end"];
    assert_eq!(heard, marks, "the clip's marks, in place of the keys");

    // Another pawn's reload of the same weapon keeps its keys here.
    let mut emission = WeaponEmission {
        sounds: None,
        action: None,
        shot_id: None,
        address: "reload_started",
        emitter: Emitter::Entity {
            id: rig.pawn,
            origin: Default::default(),
        },
        weapon: Some("rifle".to_owned()),
    };
    assert!(rig.actions.view_voices(&emission));
    emission.address = "activate";
    assert!(!rig.actions.view_voices(&emission), "a shot keeps its key");
    emission.address = "reload_started";
    emission.emitter = Emitter::Entity {
        id: EntityId::from_raw(900),
        origin: Default::default(),
    };
    assert!(!rig.actions.view_voices(&emission));

    // A clip that sounds nothing leaves the reload its keys.
    let (_, heard) = heard_over_a_reload(|rifle| {
        view_reload(rifle, &|reload| {
            for event in reload.events.values_mut() {
                *event = ViewClipEvent {
                    sound: None,
                    emits: Some("magSeated".to_owned()),
                };
            }
        });
    });
    assert_eq!(heard, KEYS, "a clip that only raises");
    let (_, heard) = heard_over_a_reload(|rifle| {
        view_reload(rifle, &|reload| {
            let start = reload.events.remove("start").unwrap();
            reload.events = [("no_such_event".to_owned(), start)].into();
        });
    });
    assert_eq!(heard, KEYS, "a sound on an event the clip lacks");
    let (_, heard) = heard_over_a_reload(|rifle| {
        view_reload(rifle, &|reload| reload.clip = "no_such_clip".to_owned());
    });
    assert_eq!(heard, KEYS, "an entry that resolves to nothing");
}

/// Its reload is the host's, so until the view follows that, it shows no clip and
/// takes nothing away from what stands in for one.
#[test]
fn a_connected_clients_view_rests_and_keeps_its_stand_ins_and_keys() {
    let mut rig = fading_pair(&[Action::Reload, Action::Idle, Action::PutAway, Action::Draw]);
    rig.tick(Press::Nothing);
    rig.view_frame(0.5);
    rig.tick(Press::Reload);
    let started = rig.weapon_events.clone();
    let started = started
        .iter()
        .find(|event| event.address == "reload_started")
        .unwrap();
    let host = rig.view_frame(0.5);
    assert_eq!(host.action().unwrap().0, Action::Reload);
    assert_eq!(host.fired, ["reload.start"]);
    let every = ResolvedClips {
        draw: true,
        put_away: true,
        reload: true,
        idle: true,
    };
    assert_eq!(rig.actions.view_clips(), every);
    assert!(rig.actions.view_voices(started));

    rig.tick_for(10);
    let clock = rig.clock(0.5);
    rig.present(clock, true);
    let client = rig.view();
    assert_eq!(client.layer.blend(), None);
    assert_eq!(client.fired, [""; 0]);
    assert_eq!(rig.actions.view_emits().count(), 0);
    assert_eq!(rig.actions.view_clips(), ResolvedClips::default());
    assert!(!rig.actions.view_voices(started));
}

/// Every frame asks again, so a weapon that loses a clip to a reload of the mod gets its
/// stand-in back, and so does one switched to that has none.
#[test]
fn the_resolved_clips_follow_the_weapon_in_hand_and_its_content() {
    let mut rig = MachineRig::with_views(vec![
        {
            let mut rifle = weapon("rifle", &[Action::Reload, Action::Idle], |weapon| {
                weapon.lower_ms = 0;
            });
            mirror_in_view(&mut rifle, 0.0);
            rifle
        },
        weapon("pistol", &[Action::Draw], |weapon| weapon.clips = None),
    ]);
    rig.tick(Press::Nothing);
    rig.view_frame(0.5);
    let rifle = ResolvedClips {
        reload: true,
        idle: true,
        ..ResolvedClips::default()
    };
    assert_eq!(rig.actions.view_clips(), rifle);
    {
        let mut content = rig.ctx.data_registry.borrow_mut();
        let mut entities = content.entities.clone();
        let clips = entities[0].weapon.as_mut().unwrap().clips.as_mut().unwrap();
        clips.view.reload = None;
        content.replace_entity_types(entities);
    }
    rig.view_frame(0.5);
    let idle = ResolvedClips {
        reload: false,
        ..rifle
    };
    assert_eq!(rig.actions.view_clips(), idle);
    rig.tick(Press::Select(1));
    rig.view_frame(0.5);
    assert_eq!(rig.actions.view_clips(), ResolvedClips::default());
}

/// Two runs over the same ticks, drawn at the same alphas, sample the same pose however
/// long their frames took and however often each was drawn. Nothing else that varies
/// between runs reaches the sample: neither the animation clock nor the wall clock.
#[test]
fn the_viewmodel_sample_depends_on_tick_and_alpha_alone() {
    let run = |frame_dt: f32, draws: u32| {
        let actions = [
            Action::Idle,
            Action::Fire,
            Action::Reload,
            Action::PutAway,
            Action::Draw,
        ];
        let mut rig = fading_pair(&actions);
        let mut collector = MeshRenderCollector::new();
        let mut fades = FadePoseStore::default();
        let mut samples = Vec::new();
        for tick in 0..90 {
            rig.tick(match tick {
                5 => Press::Reload,
                40 => Press::Fire,
                43 => Press::Select(1),
                _ => Press::Nothing,
            });
            for alpha in [0.0, 0.4, 0.9] {
                for draw in 0..draws {
                    let clock = FrameClock {
                        tick_dt: TICK,
                        ticks: u32::from(draw == 0),
                        alpha,
                        frame_dt,
                    };
                    rig.present(clock, false);
                    collector.collect_viewmodel(
                        ViewmodelDraw {
                            model: VIEW,
                            transform: Mat4::IDENTITY,
                            seed: 1,
                            action: rig.view().layer,
                            glow: None,
                            arms: None,
                        },
                        &rig.store,
                        &mut fades,
                    );
                    fades.end_collection();
                }
                samples.push(collector.instances().last().unwrap().sample);
            }
        }
        assert_eq!(rig.shots, 1);
        samples
    };
    let samples = run(TICK / 3.0, 1);
    let blending = samples.iter().filter_map(|sample| sample.action);
    assert!(blending.clone().any(|action| action.weight < 1.0), "fades");
    let moved = blending.collect::<Vec<_>>();
    assert!(moved.windows(2).any(|pair| pair[0] != pair[1]), "plays");
    assert_eq!(samples, run(0.25, 1), "a slower frame");
    assert_eq!(samples, run(TICK / 3.0, 3), "a frame drawn again");
}

/// Dropped and taken up again mid-reload: the reload goes on, on its pose, and pays only
/// what is still ahead.
#[test]
fn a_weapon_taken_up_mid_reload_shows_it_at_once() {
    let mut rig = fading_pair(&[Action::Reload]);
    rig.tick(Press::Reload);
    rig.view_frame(0.5);
    rig.tick_for(13);
    let hold = |rig: &MachineRig, inventory: Inventory| {
        let mut registry = rig.ctx.registry.borrow_mut();
        registry.set_component(rig.pawn, inventory).unwrap();
    };
    let held = {
        let registry = rig.ctx.registry.borrow();
        let inventory = registry.get_component::<Inventory>(rig.pawn);
        inventory.unwrap().clone()
    };
    hold(&rig, Inventory::default());
    rig.observe(&Default::default());
    assert_eq!(rig.view_frame(0.5).layer.blend(), None, "empty hands");
    hold(&rig, held);
    rig.observe(&Default::default());
    let taken = rig.view_frame(0.5);
    let (action, time) = taken.action().unwrap();
    assert_eq!(action, Action::Reload);
    assert!(time > 0.4, "{time} s in");
    assert_eq!(taken.blend().unwrap().weight(), 1.0);
    assert_eq!(taken.fired, [""; 0]);
}
