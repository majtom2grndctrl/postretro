// The player's swings and stances in a slowed span: the moments between two ticks,
// through the steps a capture draws them with short of the renderer.
// See: context/lib/rendering_pipeline.md §7.8

use postretro_ai::AiRuntime;
use postretro_entities::ScriptCtx;
use postretro_entities::components::mesh::{ActionLayer, MeshComponent};
use serde_json::json;

use super::advance::{TICK_END, WeaponStep, step_weapon};
use crate::observability::tick_loop::TICK_DT;
use crate::scene_presentation::{KeptTick, NextTick, PresentationState, PresentationWorld};
use crate::viewmodel::asset::drawn_viewmodels;
use crate::weapon_actions::machine_test_fixtures::Press;
use crate::weapon_actions::melee_test_fixtures::*;

/// What one frame draws of the weapon in hand, or of the quick-melee one while it is out.
#[derive(Debug, Clone, PartialEq)]
struct Shot {
    model: String,
    view: ActionLayer,
    body: ActionLayer,
}

fn shot(state: &PresentationState, ctx: &ScriptCtx) -> Shot {
    let registry = ctx.registry.borrow();
    let content = ctx.data_registry.borrow();
    let pawn = crate::followed_player_pawn(&registry).unwrap();
    let quick = state.weapon_actions.swing_in_view().quick;
    let quick = quick.map(|quick| quick.weapon);
    let [hand, quick] = drawn_viewmodels(&registry, pawn, &content, None, quick);
    let drawn = quick.or(hand).unwrap();
    let mesh = registry.get_component::<MeshComponent>(pawn).unwrap();
    Shot {
        model: drawn.model.to_string(),
        view: state.weapon_actions.view_layer(drawn.seed),
        body: mesh.animation.as_ref().unwrap().action,
    }
}

/// Runs `presses`, one a tick, with `factor` frames a tick. Returns each tick's own
/// frame, and the moments before each.
fn slowed(mut rig: MeleeRig, presses: &[Press], factor: u32) -> (Vec<Shot>, Vec<Vec<Shot>>) {
    let mut state = PresentationState::new();
    let ctx = rig.rig.ctx.clone();
    let runtime = AiRuntime::new();
    let (tables, volumes, fluids) = Default::default();
    let collision = crate::collision::CollisionWorld::new();
    step_weapon(WeaponStep::default(), &mut state, &ctx, &rig.rig.store);
    let (mut frames, mut between) = (Vec::new(), Vec::new());
    for press in presses {
        let kept = KeptTick::keep(&state, &ctx, runtime.weapons());
        rig.tick_for_others(*press, &mut state.weapon_actions);
        let mut moments = Vec::new();
        for part in 1..factor {
            let fraction = f64::from(part) / f64::from(factor);
            let next = NextTick {
                script_ctx: &ctx,
                dt: TICK_DT,
                script_time: 0.0,
                anim_time: 0.0,
                contacts: &[],
            };
            let mut moment = kept.moment(next, fraction);
            let (moment, world) = moment.lend(PresentationWorld {
                script_ctx: &ctx,
                level: None,
                collision: &collision,
                movers: &[],
                mesh_clip_tables: &tables,
                hit_zone_store: &rig.rig.store,
                environment_volumes: &volumes,
                environment_fluids: &fluids,
                net_endpoint: None,
            });
            step_weapon(
                WeaponStep::between_ticks(TICK_DT * fraction as f32, fraction as f32),
                moment,
                world.script_ctx,
                world.hit_zone_store,
            );
            assert_eq!(
                moment.weapon_actions.swing_in_view().bare_strikes,
                0,
                "a moment kicks for no strike"
            );
            moments.push(shot(moment, world.script_ctx));
        }
        between.push(moments);
        let step = WeaponStep {
            ticks: 1,
            alpha: TICK_END,
            dt: TICK_DT,
            ..WeaponStep::default()
        };
        step_weapon(step, &mut state, &ctx, &rig.rig.store);
        frames.push(shot(&state, &ctx));
    }
    (frames, between)
}

/// The moments of `run` stand evenly between the ticks' own frames, whatever `factor`,
/// and those frames are the ones a run at full speed draws. Returns the frames.
#[track_caller]
fn assert_even(rig: impl Fn() -> MeleeRig, presses: &[Press]) -> Vec<Shot> {
    let (real, _) = slowed(rig(), presses, 1);
    for factor in [2, 3, 7, 10] {
        let (frames, between) = slowed(rig(), presses, factor);
        assert_eq!(frames, real, "a tick's own frame at factor {factor}");
        let mut compared = 0;
        for (tick, pair) in frames.windows(2).enumerate() {
            let [from, to] = pair else { unreachable!() };
            for (part, moment) in between[tick + 1].iter().enumerate() {
                let share = (part + 1) as f32 / factor as f32;
                let label = format!("{share} past frame {tick}, factor {factor}");
                assert!(
                    [&from.model, &to.model].contains(&&moment.model),
                    "{label}: {moment:?}"
                );
                for of in [|shot: &Shot| shot.view, |shot: &Shot| shot.body] {
                    let [a, b, m] = [of(from), of(to), of(moment)].map(|layer| {
                        let (clip, time) = moving(&layer).expect("no moment draws a bind pose");
                        (clip, time, layer.blend().unwrap().weight())
                    });
                    assert!([a.0, b.0].contains(&m.0), "{label}: {m:?}");
                    // A change of clip, and a loop's turn, belong to a tick.
                    if a.0 != b.0 || b.1 <= a.1 {
                        continue;
                    }
                    let along = |from: f32, to: f32| from + (to - from) * share;
                    assert!((m.1 - along(a.1, b.1)).abs() < 1.0e-4, "{label}: {m:?}");
                    if b.2 < 1.0 {
                        assert!((m.2 - along(a.2, b.2)).abs() < 1.0e-4, "{label}: {m:?}");
                    }
                    compared += 1;
                }
            }
        }
        assert!(
            compared > 20 * factor,
            "factor {factor}: {compared} compared"
        );
    }
    real
}

/// `press` after ten ticks at rest, then nothing, for `ticks` in all.
fn once(press: Press, ticks: usize) -> Vec<Press> {
    let mut presses = vec![Press::Nothing; ticks];
    presses[10] = press;
    presses
}

fn frames_of(frames: &[Shot], clip: &str) -> usize {
    let views = frames.iter().map(|frame| moving(&frame.view).unwrap().0);
    views.filter(|shown| *shown == clip).count()
}

#[test]
fn a_slowed_swing_moves_by_even_parts_of_a_tick() {
    let frames = assert_even(MeleeRig::blade, &once(Press::Fire, 50));
    assert_eq!(frames_of(&frames, "slash"), SLASH as usize);
}

#[test]
fn a_slowed_quick_swing_moves_by_even_parts_of_a_tick_on_its_own_model() {
    let frames = assert_even(|| MeleeRig::quick(knife()), &once(Press::Quick, 40));
    let stabs = frames.iter().filter(|frame| frame.model == KNIFE_VIEW);
    assert_eq!(stabs.count(), STAB as usize);
    assert_eq!(frames_of(&frames, "stab"), STAB as usize);
}

#[test]
fn a_slowed_change_of_stance_fades_by_even_parts_of_a_tick() {
    let rig = || {
        let blade = with(blade(), |blade| {
            blade["modes"][1]["clips"]["view"]["idle"]["crossfadeMs"] = json!(200);
        });
        MeleeRig::new(&[("blade", blade)], None)
    };
    let frames = assert_even(rig, &once(Press::NextMode, 40));
    assert_eq!(frames_of(&frames, "low"), 30);
}
