// A capture run's weapon clips, short of the renderer that draws them: the dev rifle
// reloading through whole ticks, in the player's view and on their body.
// See: context/lib/rendering_pipeline.md §7.8 · context/lib/entity_model.md §7b

use postretro_model::fade_store::FadeOwner;
use postretro_model::sample_params::{ActionSource, ClipSample};
use postretro_model::skeleton::AnimationClip;
use postretro_render_cpu::mesh_instances::{MeshInstanceInput, MeshPresentation};
use postretro_stage_timing::TimingGate;
use serde_json::json;

use super::advance::{TICK_END, WeaponStep, step_weapon};
use super::eye::player_eye;
use super::tick_order_tests::one_cell_world;
use crate::observability::player_test_fixtures::{
    GRAVITY, commands, run_presented_ticks, wide_floor,
};
use crate::observability::tick_loop::TICK_DT;
use crate::scene_presentation::{
    FrameView, PresentationWorld, SceneInputs, collect_mesh_instances, end_collection, prepare_view,
};
use crate::startup::lifecycle::tests::test_app;
use crate::weapon_actions::dev_body_test_fixtures::{DevBody, RIFLE_VIEW};

/// The runspec's tick that presses reload.
const RELOAD_ON: u32 = 10;
/// Its frame's clip has long finished fading in.
const MID_RELOAD: u32 = RELOAD_ON + 45;

/// One tick's meshes as a capture draws them.
struct Drawn {
    instances: Vec<MeshInstanceInput>,
}

impl Drawn {
    fn first_person(&self, model: &str) -> &MeshInstanceInput {
        self.instances
            .iter()
            .find(|instance| {
                instance.presentation == MeshPresentation::Viewmodel
                    && instance.model.as_str() == model
            })
            .unwrap_or_else(|| panic!("the view draws `{model}`"))
    }
}

/// The clips and names a reload is found by.
struct Models {
    arms: String,
    view_reload: (usize, f32),
    body_reload: (usize, f32),
    body: FadeOwner,
    reload_ms: u32,
}

fn clip(clips: &[AnimationClip], name: &str) -> (usize, f32) {
    let index = clips.iter().position(|clip| clip.name == name);
    let index = index.unwrap_or_else(|| panic!("the dev content has a clip `{name}`"));
    (index, clips[index].duration)
}

/// Plays `ticks` ticks of a run that reloads the dev rifle, and what each would draw
/// with the first-person weapon on, from the installed level's frame.
fn reloading_run(ticks: u32) -> (Models, Vec<Drawn>) {
    let mut body = DevBody::new();
    let arms = body.load_view();
    let (rifle, tables) = (body.rifle, std::mem::take(&mut body.tables));
    let body_reload = clip(&body.model.clips, "reloading");
    let mut rig = body.into_machine();
    rig.weapons = vec![rifle];
    let mut reload_ms = 0;
    rig.edit_weapon(0, |weapon| {
        weapon.magazine -= 5;
        reload_ms = weapon.effective().ammo.expect("it takes rounds").reload_ms;
    });
    let models = Models {
        arms,
        view_reload: clip(&rig.store.get_by_name(RIFLE_VIEW).unwrap().clips, "reload"),
        body_reload,
        body: FadeOwner::Entity(rig.pawn.to_raw()),
        reload_ms,
    };

    let mut app = test_app();
    app.collision_world = wide_floor();
    let session = app.session.as_mut().unwrap();
    session.scripting.script_ctx = rig.ctx.clone();
    session.hit_zone_store = std::mem::take(&mut rig.store);
    session.mesh_clip_tables = tables;
    let script_ctx = rig.ctx;
    script_ctx.gravity.set(GRAVITY);
    let (environment_volumes, environment_fluids) = Default::default();
    let level = one_cell_world();
    step_weapon(
        WeaponStep::default(),
        &mut app.presentation,
        &script_ctx,
        &session.hit_zone_store,
    );
    let entries = commands(json!([
        { "tick": 0, "aim": { "yaw_deg": 0, "pitch_deg": 0 } },
        { "tick": RELOAD_ON, "reload": true },
        { "tick": RELOAD_ON + 1 },
    ]));
    let mut frames = Vec::new();
    run_presented_ticks(
        &mut app,
        &entries,
        ticks,
        |simulated, presentation, inputs| {
            step_weapon(
                WeaponStep::of(simulated),
                presentation,
                inputs.script_ctx,
                inputs.hit_zone_store,
            );
            let registry = inputs.script_ctx.registry.borrow();
            let eye = player_eye(&registry, simulated.aim_pitch, [160, 120]).expect("a player");
            let visible = prepare_view(
                presentation,
                None,
                inputs.script_ctx,
                Some(&level),
                &eye.camera,
                false,
                TimingGate::OFF,
            );
            collect_mesh_instances(
                presentation,
                SceneInputs {
                    world: PresentationWorld {
                        script_ctx: inputs.script_ctx,
                        level: Some(&level),
                        collision: inputs.collision_world,
                        movers: inputs.mover_colliders,
                        mesh_clip_tables: inputs.mesh_clip_tables,
                        hit_zone_store: inputs.hit_zone_store,
                        environment_volumes: &environment_volumes,
                        environment_fluids: &environment_fluids,
                        net_endpoint: None,
                    },
                    level: &level,
                    registry: &registry,
                    view: FrameView {
                        eye: &eye,
                        visible: &visible,
                    },
                    alpha: TICK_END,
                    poses_viewmodel: true,
                },
            );
            end_collection(presentation);
            frames.push(Drawn {
                instances: presentation.mesh_render.instances().to_vec(),
            });
        },
    );
    (models, frames)
}

/// The clip a fully faded-in action plays.
fn playing(instance: &MeshInstanceInput) -> ClipSample {
    let action = instance.sample.action.expect("an action plays");
    assert_eq!(action.weight, 1.0, "faded in");
    match action.to {
        ActionSource::Clip(clip) => clip,
        other => panic!("a clip, not {other:?}"),
    }
}

/// Twice over, so nothing outside the runspec moves a clip.
#[test]
fn a_capture_mid_reload_draws_the_reload_at_its_tick() {
    let (models, frames) = reloading_run(MID_RELOAD + 1);
    for completed in [MID_RELOAD, MID_RELOAD + 1] {
        let drawn = &frames[completed as usize - 1];
        // The tick that starts a reload already counts toward it.
        let elapsed_ms = (completed - RELOAD_ON) as f32 * TICK_DT * 1000.0;
        let progress = elapsed_ms / models.reload_ms as f32;
        let (index, duration) = models.view_reload;
        let view = playing(drawn.first_person(RIFLE_VIEW));
        assert_eq!(view.clip_index, index, "the view's reload clip");
        assert!(
            (view.time - progress * duration).abs() < 1.0e-3,
            "tick {completed}: {} s of {duration}, at {progress}",
            view.time
        );
        let body = drawn.instances.iter();
        let mut body = body.filter(|instance| {
            instance.fade_owner == models.body && instance.presentation == MeshPresentation::World
        });
        let body = playing(body.next().expect("the player's body draws"));
        let (index, duration) = models.body_reload;
        assert_eq!(body.clip_index, index, "the body's reload clip");
        assert!((body.time - progress * duration).abs() < 1.0e-3);
        drawn.first_person(&models.arms);
    }

    let (_, again) = reloading_run(MID_RELOAD + 1);
    for (tick, (first, second)) in frames.iter().zip(&again).enumerate() {
        assert_eq!(first.instances, second.instances, "tick {tick}");
    }
}

/// No other test runs the end of a capture run's tick without a GPU.
#[test]
fn a_capture_runs_tick_moves_every_clip_ahead_of_what_draws_it() {
    let source = include_str!("session.rs");
    let body = |name: &str| {
        let rest = source.split(name).nth(1);
        let rest = rest.unwrap_or_else(|| panic!("`{name}` exists"));
        rest.split("\n    }\n").next().unwrap()
    };
    let in_order = |function: &str, calls: &[&str]| {
        let mut rest = body(function);
        for call in calls {
            let (_, after) = rest
                .split_once(call)
                .unwrap_or_else(|| panic!("{function} reaches `{call}` in order"));
            rest = after;
        }
    };
    in_order(
        "fn present_installed_level(",
        &["step_weapon(", "self.present("],
    );
    in_order(
        "fn end_tick(",
        &[
            "self.settle_tick(",
            "self.draw_between_ticks(",
            "step_weapon(",
            "self.present(",
        ],
    );
    in_order(
        "fn present(",
        &[
            "CaptureMode::Isolated",
            "forget_fades(",
            "self.advance_presentation(",
            "self.draw_isolated(",
            "self.draw_continuous(",
            "end_collection(",
            "finish_presentation(",
        ],
    );
}
