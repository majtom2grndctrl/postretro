// The weapon actions inside a real `App`: a reload through the steps of its frame, and
// what the end of a level or of a session leaves of them.
// See: context/lib/boot_sequence.md §4 · context/lib/entity_model.md §Components
// (Weapon clips)

use WeaponClipAction as Action;
use glam::{Mat4, Vec3};
use postretro_entities::components::mesh::MeshComponent;
use postretro_entities::{Recipients, SequenceTarget, SystemReactionCommand};
use postretro_foundation::{
    ReloadStyle, ViewmodelKick, ViewmodelMotionDescriptor, ViewmodelMotionGroup,
    ViewmodelMotionOffset, ViewmodelMotionPose, WeaponClipAction,
};
use postretro_render_cpu::mesh_instances::MeshPresentation;
use postretro_sim::scripting_systems::reaction_scheduler::SchedulerRole;
use postretro_visibility::VisibleCells;

use super::clip_marks_test_fixtures::{Reactions, rumble, sequence, step, wait};
use super::dev_body_test_fixtures::{DevBody, RIFLE_VIEW};
use super::machine_test_fixtures::{MachineRig, Press, TICK, mirror_in_view, reloading, weapon};
use super::{PredictedTick, WeaponActions};
use crate::App;
use crate::netcode::{PawnWeaponTimeline, PresentedPawnWeapon};
use crate::options::PlayerOptions;
use crate::scripting_systems::viewmodel_render::ViewmodelDraw;
use crate::session::Session;
use crate::startup::lifecycle::tests::test_app;
use crate::viewmodel::asset::drawn_viewmodels;
use crate::viewmodel::motion::{FrameClock, FrameInputs};

/// An `App` around the world of a rig, which ticks it.
struct AppRig {
    app: App,
    rig: MachineRig,
}

impl AppRig {
    fn new(mut rig: MachineRig) -> Self {
        let mut app = test_app();
        let session = app.session.as_mut().unwrap();
        session.scripting.script_ctx = rig.ctx.clone();
        std::mem::swap(&mut session.hit_zone_store, &mut rig.store);
        Self { app, rig }
    }

    fn session(&mut self) -> &mut Session {
        self.app.session.as_mut().unwrap()
    }

    fn swap_world(&mut self) {
        let session = self.app.session.as_mut().unwrap();
        std::mem::swap(
            &mut self.app.presentation.weapon_actions,
            &mut self.rig.actions,
        );
        std::mem::swap(&mut session.hit_zone_store, &mut self.rig.store);
    }

    fn actions(&mut self) -> &mut WeaponActions {
        &mut self.app.presentation.weapon_actions
    }

    /// One fixed tick, which the app's own weapon actions observe.
    fn tick(&mut self, press: Press) {
        self.swap_world();
        self.rig.tick(press);
        self.swap_world();
    }

    /// What a frame does of weapon clips, `ticks` having run since the last, in the
    /// frame loop's order.
    fn frame(&mut self, alpha: f32, ticks: u32) {
        let clock = FrameClock {
            tick_dt: TICK,
            ticks,
            alpha,
            frame_dt: TICK,
        };
        self.app.present_body_weapons(alpha, TICK);
        self.app.present_weapon_view(clock);
        {
            let presentation = &mut self.app.presentation;
            let session = self.app.session.as_ref().unwrap();
            let ctx = &session.scripting.script_ctx;
            let registry = ctx.registry.borrow();
            let settings = session.options_bridge.resolved();
            presentation.viewmodel_motion.advance(
                &registry,
                &ctx.data_registry.borrow(),
                FrameInputs {
                    host_reload: presentation.weapon_actions.host_reload(),
                    weapon_events: match ticks {
                        0 => &[],
                        _ => &self.rig.weapon_events,
                    },
                    resolved_clips: presentation.weapon_actions.view_clips(),
                    swing: presentation.weapon_actions.swing_in_view(),
                    view_feel_scale: settings.map_or(1.0, |it| it.presented_view_feel_scale()),
                    ..FrameInputs::quiet(crate::followed_player_pawn(&registry), clock)
                },
            );
        }
        self.app.present_weapon_bodies(clock);
        let session = self.app.session.as_ref().unwrap();
        let presentation = &mut self.app.presentation;
        let ctx = &session.scripting.script_ctx;
        let (registry, content) = (ctx.registry.borrow(), ctx.data_registry.borrow());
        presentation.mesh_render.collect_with_mirror(
            &registry,
            &crate::runtime_movers::tests::single_cell_world(Default::default()),
            &VisibleCells::DrawAll,
            None,
            alpha,
            0.0,
            &session.mesh_clip_tables,
            Vec3::ZERO,
            &session.hit_zone_store,
            &mut presentation.fade_poses,
            &presentation.model_glow,
        );
        let pawn = crate::followed_player_pawn(&registry).expect("a player");
        let endpoint = session.net_endpoint.as_ref();
        let quick = presentation.weapon_actions.swing_in_view().quick;
        let quick = quick.map(|quick| quick.weapon);
        let drawn = drawn_viewmodels(&registry, pawn, &content, endpoint, quick);
        let motion = &presentation.viewmodel_motion;
        let offsets = [motion.offset(), motion.quick_offset()];
        for (drawn, offset) in drawn.into_iter().zip(offsets) {
            let Some(drawn) = drawn else {
                continue;
            };
            let actions = &presentation.weapon_actions;
            presentation.mesh_render.collect_viewmodel(
                ViewmodelDraw {
                    model: drawn.model,
                    transform: offset.apply(Mat4::IDENTITY),
                    seed: drawn.seed.to_raw(),
                    action: actions.view_layer(drawn.seed),
                    glow: None,
                    arms: actions.arms(&registry, &content, pawn, &drawn.placement),
                },
                &session.hit_zone_store,
                &mut presentation.fade_poses,
            );
        }
        crate::scene_presentation::end_collection(presentation);
    }

    /// The models drawn first-person this frame.
    fn first_person(&self) -> Vec<String> {
        let drawn = self.app.presentation.mesh_render.instances().iter();
        drawn
            .filter(|instance| instance.presentation == MeshPresentation::Viewmodel)
            .map(|instance| instance.model.as_str().to_owned())
            .collect()
    }
}

/// The dev mod in single player, all its parts at once: the rifle's clip in the view and
/// the player's on the body, the sounds, the reaction, and the arms that hold it.
#[test]
fn example_rifle_reload_runs_whole_through_the_apps_frame() {
    const VIEWMODEL: &str = RIFLE_VIEW;
    let mut body = DevBody::new();
    let arms = body.load_view();
    let reloading = body.model.clips.iter();
    let reloading = reloading.position_of("reloading");
    let rifle = body.rifle;
    let mut rig = body.into_machine();
    let clips = rig.store.get_by_name(VIEWMODEL).unwrap().clips.clone();
    let reload = clips.iter().position_of("reload");
    rig.weapons = vec![rifle];
    rig.edit_weapon(0, |weapon| weapon.magazine -= 5);

    let mut rig = AppRig::new(rig);
    let reactions = Reactions::new(&rig.rig.ctx, SchedulerRole::Host);
    // None beside the mod's own.
    reactions.define(Vec::new());
    let (mut sounds, mut felt) = (Vec::new(), Vec::new());
    let (mut in_view, mut on_body) = (0, 0);
    let mut reload_events = 0;
    // The level's first frame, then two frames a tick.
    rig.frame(0.0, 0);
    assert_eq!(rig.first_person(), [VIEWMODEL, &arms]);
    for tick in 0..240 {
        rig.tick(match tick {
            10 => Press::Reload,
            _ => Press::Nothing,
        });
        for (alpha, ticks) in [(0.2, 1), (0.7, 0)] {
            rig.frame(alpha, ticks);
            assert_eq!(rig.first_person(), [VIEWMODEL, &arms], "tick {tick}");
            let from_body = rig.actions().drain_body_sounds();
            sounds.extend(from_body.map(|body| body.sound));
            let pawn = rig.rig.pawn;
            let actions = &rig.app.presentation.weapon_actions;
            sounds.extend(actions.view_sounds().map(|(_, sound)| sound.to_owned()));
            felt.extend(reactions.mark(actions.view_emits()));
            let playing = |layer: postretro_entities::components::mesh::ActionLayer| {
                Some(layer.blend()?.to()?.clip_index)
            };
            in_view += usize::from(playing(actions.view_layer(rifle)) == Some(reload));
            let registry = rig.rig.ctx.registry.borrow();
            let mesh = registry.get_component::<MeshComponent>(pawn).unwrap();
            let layer = mesh.animation.as_ref().unwrap().action;
            on_body += usize::from(playing(layer) == Some(reloading));
        }
        for emission in &rig.rig.weapon_events {
            let actions = &rig.app.presentation.weapon_actions;
            assert!(
                actions.view_voices(emission, |_| true),
                "its keys stay silent"
            );
            reload_events += 1;
        }
    }
    assert!(reload_events >= 2, "begun and completed");
    assert!(in_view > 160, "a second and a half: {in_view} frames");
    assert_eq!(in_view, on_body, "one reload, in the view and on the body");
    assert_eq!(sounds, ["weapons/rifle_mag_out", "weapons/rifle_mag_in"]);
    let rumble = SystemReactionCommand::Rumble {
        audience: None,
        strong: 0.3,
        weak: None,
        duration_ms: 60.0,
    };
    assert_eq!(felt, [(Recipients::Local, rumble)], "`magSeated`, once");
}

trait PositionOf {
    fn position_of(self, name: &str) -> usize;
}

impl<'a, I: Iterator<Item = &'a postretro_model::skeleton::AnimationClip>> PositionOf for I {
    #[track_caller]
    fn position_of(mut self, name: &str) -> usize {
        self.position(|clip| clip.name == name)
            .unwrap_or_else(|| panic!("the dev content has a clip `{name}`"))
    }
}

/// Each store of `actions` by its field's name, beside all it holds. What names a
/// playback or an archetype is left out: no two levels may use one for two things.
fn stores(actions: &WeaponActions) -> Vec<(String, String)> {
    let text = format!("{actions:#?}");
    let mut stores: Vec<(String, String)> = Vec::new();
    let mut names_end = None;
    for line in text.lines().skip(1) {
        let indent = line.len() - line.trim_start().len();
        if let Some(end) = names_end {
            names_end = (indent != end).then_some(end);
            continue;
        }
        let field = line.trim_start();
        if field.starts_with("names: ") {
            names_end = (!field.ends_with("{},")).then_some(indent);
        } else if field.starts_with("last_id: ") {
        } else if let Some((name, _)) = field.split_once(": ").filter(|_| indent == 4) {
            stores.push((name.to_owned(), field.to_owned()));
        } else if let Some((_, held)) = stores.last_mut() {
            held.push_str(field);
        }
    }
    stores
}

/// A store's name, and whether it is empty.
type Beside = (&'static str, fn(&App) -> bool);

/// What else in the app a weapon action leaves something in, and whether it is empty.
const BESIDE: [Beside; 4] = [
    ("poses a fade leaves", |app| {
        app.presentation.fade_poses.is_empty()
    }),
    ("models drawn", |app| {
        app.presentation.mesh_render.instances().is_empty()
    }),
    ("steps after a `wait`", |app| {
        let session = app.session.as_ref().unwrap();
        session.scripting.scheduler.pending_len() == 0
    }),
    ("steps told of as skipped", |app| {
        let session = app.session.as_ref().unwrap();
        let ctx = &session.scripting.script_ctx;
        ctx.clip_mark_skips.borrow().is_empty()
    }),
];

/// An app with something in every store, on the frame a reload cuts into the fade of a
/// shot.
fn full() -> AppRig {
    let mut rifle = weapon("rifle", &Action::ALL, |weapon| {
        weapon.resource = reloading(ReloadStyle::Magazine, 500);
    });
    mirror_in_view(&mut rifle, 200.0);
    let clips = rifle.weapon.as_mut().unwrap().clips.as_mut().unwrap();
    let events = &mut clips.view.reload.as_mut().unwrap().events;
    events.get_mut("start").unwrap().emits = Some("seated".to_owned());
    let mut rig = AppRig::new(MachineRig::with_views(vec![rifle]));
    let ctx = rig.rig.ctx.clone();
    let scheduler = rig.session().scripting.scheduler.clone();
    let reactions = Reactions::over(&ctx, scheduler, SchedulerRole::Host);
    let pawn = rig.rig.pawn;
    reactions.define(vec![sequence(
        "seated",
        vec![
            step(SequenceTarget::Entity(pawn), "note", Default::default()),
            wait(400),
            rumble(),
        ],
    )]);
    for tick in 0..13 {
        rig.tick(match tick {
            5 => Press::Fire,
            12 => Press::Reload,
            _ => Press::Nothing,
        });
        rig.frame(0.5, 1);
    }

    let other = rig.rig.spawn_pawn();
    let mut timeline = PawnWeaponTimeline::default();
    timeline.observe(100, 98, Some("rifle"), 0, None);
    timeline.present(Some(100.0));
    let session = rig.app.session.as_ref().unwrap();
    let actions = &mut rig.app.presentation.weapon_actions;
    actions.hold_shot(other, 130);
    actions.advance_peers(
        std::iter::once(PresentedPawnWeapon {
            own: false,
            pawn: other,
            class: "player",
            timeline: &timeline,
        }),
        &ctx.data_registry.borrow(),
        &session.hit_zone_store,
        TICK,
    );
    // What a client keeps of its host's reload has a place here on any peer.
    actions.observe_predicted_tick(
        &ctx.registry.borrow(),
        &ctx.data_registry.borrow(),
        &session.hit_zone_store,
        Some(pawn),
        TICK,
        PredictedTick::default(),
    );
    reactions.mark(actions.view_emits());
    rig
}

/// A store added to the weapon actions is compared here without a word of it: only
/// [`full`] must put something in it.
#[test]
fn no_store_outlives_its_level() {
    let empty = stores(&WeaponActions::default());
    assert_eq!(empty.len(), 7, "one for each field: {empty:?}");
    for (exit, leave) in [
        ("unload", App::unload_level as fn(&mut App)),
        ("suspend", App::suspend_platform),
    ] {
        let mut rig = full();
        for ((name, held), (_, none)) in stores(rig.actions()).iter().zip(&empty) {
            assert_ne!(held, none, "`{name}` holds something to forget");
        }
        for (name, is_empty) in BESIDE {
            assert!(!is_empty(&rig.app), "there are {name}");
        }

        leave(&mut rig.app);

        assert_eq!(stores(rig.actions()), empty, "after {exit}");
        for (name, is_empty) in BESIDE {
            assert!(is_empty(&rig.app), "no {name} after {exit}");
        }
    }
}

/// A host that ends its session plays on in the same level, its clients' pawns gone.
#[test]
fn an_ended_session_leaves_no_other_body() {
    let mut rig = full();
    let peers = |rig: &mut AppRig| {
        let stores = stores(rig.actions());
        let mut stores = stores.into_iter();
        stores.find(|(name, _)| name == "peers").unwrap().1
    };
    assert!(peers(&mut rig).contains("PeerBody"));
    rig.frame(0.6, 0);
    let mut none = AppRig::new(MachineRig::new(Vec::new()));
    assert_eq!(peers(&mut rig), peers(&mut none));
    let weapon = rig.rig.weapons[0];
    let own = rig.actions().view_layer(weapon);
    assert!(own.blend().is_some(), "its own goes on");
}

/// Through a reload, a switch and a shot, whose kick alone a setting may change.
#[test]
fn clips_present_alike_at_every_view_feel_setting() {
    const SHOT: usize = 75;
    let run = |view_feel_scale: f32, reduce_motion: bool| {
        let gun = |name| {
            let mut gun = weapon(name, &Action::ALL, |weapon| {
                weapon.resource = reloading(ReloadStyle::Magazine, 300);
                (weapon.lower_ms, weapon.raise_ms) = (150, 200);
                weapon.viewmodel_motion = Some(ViewmodelMotionDescriptor {
                    fire_kick: Some(ViewmodelMotionGroup::On(ViewmodelKick {
                        pose: ViewmodelMotionPose {
                            position_from_center: ViewmodelMotionOffset {
                                forward: -0.05,
                                ..Default::default()
                            },
                            ..Default::default()
                        },
                        tension: 12.0,
                    })),
                    ..Default::default()
                });
            });
            mirror_in_view(&mut gun, 100.0);
            gun
        };
        let rig = MachineRig::with_views(vec![gun("rifle"), gun("pistol")]);
        rig.edit_weapon(0, |weapon| weapon.magazine -= 3);
        let slots = rig.ctx.slot_table.clone();
        let mut rig = AppRig::new(rig);
        let mut options = PlayerOptions::default();
        options.view_feel_scale = view_feel_scale;
        options.accessibility.reduce_motion = Some(reduce_motion);
        let bridge = &mut rig.session().options_bridge;
        bridge.seed_accessibility(&mut slots.borrow_mut(), &options);
        let mut frames = Vec::new();
        for tick in 0..SHOT + 15 {
            rig.tick(match tick {
                5 => Press::Reload,
                40 => Press::Select(1),
                SHOT => Press::Fire,
                _ => Press::Nothing,
            });
            rig.frame(0.5, 1);
            let sounds = rig.actions().view_sounds();
            let sounds: Vec<_> = sounds.map(|(_, sound)| sound.to_owned()).collect();
            frames.push((
                rig.app.presentation.mesh_render.instances().to_vec(),
                sounds,
            ));
        }
        frames
    };
    let full = run(1.0, false);
    let heard: Vec<_> = full.iter().flat_map(|(_, sounds)| sounds).collect();
    for mark in ["reload.late", "putAway.late", "draw.late", "fire.start"] {
        assert!(heard.iter().any(|sound| *sound == mark), "{mark}");
    }
    for (scale, reduce_motion) in [(0.0, false), (1.0, true)] {
        let label = format!("scale {scale}, reduced motion {reduce_motion}");
        let still = run(scale, reduce_motion);
        let mut kicked = false;
        for (frame, (full, still)) in full.iter().zip(&still).enumerate() {
            assert_eq!(full.1, still.1, "frame {frame} at {label}");
            assert_eq!(full.0.len(), still.0.len(), "frame {frame} at {label}");
            for (full, still) in full.0.iter().zip(&still.0) {
                assert_eq!(full.sample, still.sample, "frame {frame} at {label}");
                let moved = full.transform != still.transform;
                assert!(!moved || frame >= SHOT, "frame {frame} at {label}");
                kicked |= moved;
            }
        }
        assert!(kicked, "{label} reaches the frame");
    }
}

/// Nothing else in the suite runs the frame loop's own order.
#[test]
fn the_frame_moves_every_clip_ahead_of_what_reads_it() {
    const REMOTE: &str = "app.net_sample_remote_interpolation(";
    const CUES: &str = "app.release_observer_weapon_cues()";
    const BODIES: &str = "app.present_body_weapons(";
    const VIEW: &str = "app.present_weapon_view(";
    const KEYS: &str = "weapon_actions.view_voices(";
    const BODY_SOUNDS: &str = "pawn_weapons::body_sounds(";
    const VIEW_SOUNDS: &str = "weapon_actions.view_sounds()";
    const EFFECTS: &str = "crate::weapon_actions::run_clip_marks(";
    const MOTION: &str = "app.presentation.viewmodel_motion.advance(";
    const LAYERS: &str = "app.present_weapon_bodies(";
    const JUDGE_GHOSTS: &str = "state.ghost_render.judge(";
    const COLLECT: &str = "state.mesh_render.collect_with_mirror(";
    const COLLECT_VIEW: &str = "state.mesh_render.collect_viewmodel(";
    const COLLECT_GHOSTS: &str = "state.ghost_render.collect(";
    const COLLECTED: &str = "state.fade_poses.end_collection()";
    const RENDER: &str = "renderer.render_frame_indirect(";
    let orders = [
        (REMOTE, BODIES, "a body's clip is at the tick its pose is"),
        (CUES, BODIES, "a shot's clip starts on the frame it sounds"),
        (BODIES, VIEW, "a client's view reads its record's new tick"),
        (BODIES, BODY_SOUNDS, "a mark sounds on the frame it passes"),
        (VIEW, KEYS, "a clip silences the keys of its own reload"),
        (VIEW, VIEW_SOUNDS, "a mark sounds on the frame it passes"),
        (VIEW, EFFECTS, "and raises its reaction there"),
        (VIEW, MOTION, "a clip and its stand-in never both show"),
        (LAYERS, JUDGE_GHOSTS, "a ghost draws this frame's clip"),
        (LAYERS, COLLECT, "so does its body"),
        (COLLECT, COLLECTED, "a body keeps the pose it fades from"),
        (COLLECT_VIEW, COLLECTED, "so does the view"),
        (JUDGE_GHOSTS, COLLECT_GHOSTS, "a ghost draws what it judged"),
        (
            COLLECT_GHOSTS,
            COLLECTED,
            "and keeps the pose it fades from",
        ),
        (COLLECTED, RENDER, "only poses still in use are drawn from"),
    ];
    let frame = crate::frame_loop::source::redraw_in_execution_order();
    let shown = frame.chars();
    let frame: String = shown
        .filter(|character| !character.is_whitespace())
        .collect();
    let at = |call: &str| {
        assert_eq!(frame.matches(call).count(), 1, "one `{call}`");
        frame.find(call).unwrap()
    };
    for (first, then, why) in orders {
        assert!(at(first) < at(then), "`{first}`, then `{then}`: {why}");
    }
}
