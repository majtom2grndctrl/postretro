// A clip-timed switch by an NPC whose switch speed reads its own state: the
// drawn state plays at the speed its lower latched, so the clip's event ends
// the lower at the event's time over that speed, and the timer that takes over
// when the clip stops timing it is the composed one.
// See: context/lib/entity_model.md §7c · context/lib/scripting.md §11 (Adopters)

use super::*;
use crate::scripting_systems::hit_zones::instance_phase;
use crate::sim::{JUMP_LOOP_STATE, update_wield_rate_scales};
use postretro_entities::ScriptCtx;
use postretro_entities::components::mesh::resolve_pending_animation_stamps;
use postretro_entities::components::weapon_speed::WeaponSpeedComponent;
use postretro_foundation::{NumberOrIr, WeaponSpeedDescriptor};
use postretro_sim::sim::weapon_speeds::{WeaponSpeeds, evaluate_weapon_speeds};
use std::rc::Rc;

const HASTE: &str = "haste";

/// A switch scene ticked with the pose stage's scale write and the animation
/// clock the renderer samples.
struct Run {
    scene: Scene,
    enemy: EntityId,
    /// The animation clock at the last tick.
    now: f64,
}

/// [`switch_scene`] with a 200 ms lower and a 300 ms raise, whose NPC switches
/// at its `@state.haste`, written to `speed`.
fn hasty_run(events: &[(&'static str, f32)], speed: f32) -> Run {
    let mut graph = switch_graph(Some("drawn"), true);
    // Somewhere to leave `draw` for: `idle` would only draw again.
    let rest = act("idle", None);
    graph.envelope.activities.insert("rest".into(), rest);
    let (scene, enemy) = switch_scene(&graph, events, 200, 300, false);
    Run::new(scene, enemy, speed)
}

impl Run {
    fn new(mut scene: Scene, enemy: EntityId, speed: f32) -> Self {
        let weapon_speed = WeaponSpeedDescriptor {
            switch: Some(NumberOrIr::Ir(IrNode::Input {
                name: format!("@state.{HASTE}"),
                owner: None,
            })),
            reload: None,
            attack: None,
        };
        let component = WeaponSpeedComponent::from_descriptor(&weapon_speed, Some(CLASS));
        let ctx = ScriptCtx::new();
        let mut owner = scene.descriptors.last().unwrap().clone();
        owner.weapon_speed = Some(weapon_speed);
        ctx.data_registry.borrow_mut().upsert_entity_type(owner);
        scene
            .reg
            .set_weapon_speeds(Some(Rc::new(WeaponSpeeds::bind(&ctx))));
        scene.reg.set_component(enemy, component).unwrap();
        let mut run = Self {
            scene,
            enemy,
            now: -f64::from(DT),
        };
        run.set_haste(speed);
        run
    }

    fn set_haste(&mut self, speed: f32) {
        let state = self.scene.reg.entity_state_mut(self.enemy).unwrap();
        state.set(HASTE, speed);
    }

    fn enter(&mut self, activity: &str) {
        self.scene.enter(self.enemy, activity);
    }

    /// The host's order: this tick's speeds, the AI, the pose stage, then the
    /// frame that stamps what the tick switched.
    fn tick(&mut self) {
        self.now += f64::from(DT);
        evaluate_weapon_speeds(&mut self.scene.reg);
        self.scene.tick();
        update_wield_rate_scales(&mut self.scene.reg, self.now);
        resolve_pending_animation_stamps(&mut self.scene.reg, self.now);
    }

    fn animation(&self) -> &MeshAnimation {
        self.scene
            .reg
            .get_component::<MeshComponent>(self.enemy)
            .unwrap()
            .animation
            .as_ref()
            .unwrap()
    }

    fn hand(&self) -> &str {
        hand(&self.scene, self.enemy)
    }

    fn phase(&self) -> Option<NpcEquipmentSwitchPhase> {
        phase(&self.scene, self.enemy)
    }

    /// The clip time a one-shot draws at the last tick.
    fn drawn_time(&self) -> f64 {
        self.animation().scaled_elapsed(self.now)
    }

    /// Ticks until the hand changes, then until the raise ends.
    fn switch_ticks(&mut self, mut before: impl FnMut(&mut Self, u32)) -> [u32; 2] {
        let mut ticks = [0; 2];
        while self.hand() == FIRST {
            before(self, ticks[0]);
            self.tick();
            ticks[0] += 1;
            assert!(ticks[0] < 200, "the hand never changes");
        }
        while self.phase().is_some() {
            self.tick();
            ticks[1] += 1;
            assert!(ticks[1] < 200, "the raise never ends");
        }
        ticks
    }
}

fn passes(ms: u32) -> u32 {
    crate::sim::wieldable_equip_ticks(ms, DT)
}

#[test]
fn a_wield_swaps_at_its_mark_over_the_latched_speed() {
    // `drawn` sits at 100 ms of clip time, six ticks after the entry tick at
    // speed 1. The lower's own timer never matches it.
    for (speed, swap, raise_ms) in [(1.0, 7, 300), (4.0, 3, 75), (10.0, 2, 30), (0.5, 13, 600)] {
        let mut run = hasty_run(&[("drawn", 0.1)], speed);
        let mut drawn = Vec::new();
        let ticks = run.switch_ticks(|run, tick| {
            if tick > 0 {
                drawn.push(run.drawn_time());
                assert_eq!(run.animation().rate_scale, speed, "tick {tick}");
            }
            // A write mid-lower waits for the next switch.
            if tick == 1 {
                run.set_haste(2.0);
            }
        });
        assert_eq!(ticks, [swap, passes(raise_ms)], "speed {speed}");
        assert!(
            drawn.iter().all(|&time| time < 0.0999),
            "speed {speed}: the hand never lags the drawn mark: {drawn:?}"
        );
        assert_eq!(run.scene.state(run.enemy), "draw");
        assert_eq!(
            run.animation().rate_scale,
            speed,
            "the pace outlives the switch"
        );
        let clock = run.scene.brain(run.enemy).clip_clock.time;
        assert!(
            (clock - run.drawn_time()).abs() < 1.0e-6,
            "speed {speed}: the clock and the drawn clip agree"
        );

        run.enter("rest");
        run.tick();
        assert_eq!(run.animation().rate_scale, 1.0, "speed {speed}: it ended");
    }
}

#[test]
fn the_fixed_tick_scales_a_wield_after_its_ai() {
    let mut run = hasty_run(&[("drawn", 0.1)], 4.0);
    for tick in 0..3 {
        assert_eq!(run.hand(), FIRST, "tick {tick}");
        queue_resources::full_tick(&mut run.scene, vec![]);
        assert_eq!(run.animation().rate_scale, 4.0, "tick {tick}");
    }
    assert_eq!(run.hand(), NEXT, "the third tick passes the mark");
}

#[test]
fn lower_ends_on_its_timer_when_the_activity_ends() {
    // `drawn` would come long after every one of these lowers.
    for (speed, lower_ms, raise_ms) in [(1.0, 200, 300), (2.0, 100, 150), (0.5, 400, 600)] {
        let mut run = hasty_run(&[("drawn", 0.8)], speed);
        let ticks = run.switch_ticks(|run, tick| {
            if tick == 2 {
                assert_eq!(run.scene.state(run.enemy), "draw");
                run.enter("rest");
                run.set_haste(8.0);
            } else if tick > 2 {
                assert_eq!(run.animation().rate_scale, 1.0, "speed {speed}");
            }
        });
        assert_eq!(ticks, [passes(lower_ms), passes(raise_ms)], "speed {speed}");
    }
}

#[test]
fn a_flinch_plays_at_its_own_rate() {
    for (speed, lower_ms) in [(4.0, 50), (2.0, 100), (0.5, 400)] {
        for thrown in [false, true] {
            let mut run = hasty_run(&[("drawn", 0.8)], speed);
            let (mesh, clips, clip_tables) = rig(vec![
                one_shot("draw", 1.0, &[("drawn", 0.8)]),
                looping(JUMP_LOOP_STATE, 1.0, &[]),
            ]);
            run.scene.reg.set_component(run.enemy, mesh).unwrap();
            run.scene.clips = clips;
            run.scene.clip_tables = clip_tables;
            let interrupting = if thrown {
                JUMP_LOOP_STATE
            } else {
                "hit_reaction"
            };

            let mut interrupted = 0;
            for tick in 0..30 {
                if tick == 2 && thrown {
                    run.scene.set_agent(run.enemy, |agent| {
                        agent.knockback_velocity = Vec3::new(2.0, 0.0, 0.0);
                        agent.ground = postretro_foundation::GroundRef::Airborne;
                    });
                } else if tick == 2 {
                    run.scene.switch(run.enemy, interrupting);
                    assert_eq!(run.animation().drawn_rate(), 1.0, "from its first frame");
                }
                run.tick();
                let case = format!("speed {speed}, thrown {thrown}, tick {tick}");
                assert_eq!(run.scene.state(run.enemy), "draw", "{case}: it stays");
                let animation = run.animation();
                if animation.current_state == interrupting {
                    interrupted += 1;
                    assert_eq!(animation.drawn_rate(), 1.0, "{case}");
                } else {
                    assert_eq!(animation.current_state, "draw", "{case}");
                    assert_eq!(animation.drawn_rate(), speed, "{case}");
                }
                assert_eq!(
                    run.hand(),
                    if tick + 1 < passes(lower_ms) {
                        FIRST
                    } else {
                        NEXT
                    },
                    "{case}: the composed timer ends the lower"
                );
            }
            assert!(interrupted > 0, "fixture: `{interrupting}` was drawn");
        }
    }
}

const LOOP_SECONDS: f32 = 0.5;
const LOOP_MARK: f32 = 0.2;

/// Tick a run drawing the looping `draw`, and say whether the drawn clip passed
/// its mark on that tick.
fn tick_loop(run: &mut Run) -> bool {
    let phase = f64::from(instance_phase(run.enemy.to_raw(), LOOP_SECONDS));
    let marks = |run: &Run| {
        let time = run.drawn_time() + phase;
        ((time + 1.0e-4 - f64::from(LOOP_MARK)) / f64::from(LOOP_SECONDS)).floor()
    };
    let (before, switches) = (marks(run), run.animation().switches.get());
    run.tick();
    assert_eq!(
        run.animation().switches.get(),
        switches,
        "a scale change never restarts the clip"
    );
    let clock = run.scene.brain(run.enemy).clip_clock.time;
    assert!(
        (clock - phase - run.drawn_time()).abs() < 1.0e-6,
        "the clock and the drawn clip agree"
    );
    marks(run) > before
}

/// Tick to just past a mark, so the next one is most of a loop away.
fn align_loop(run: &mut Run) {
    assert!((0..100).any(|_| tick_loop(run)), "the loop passes its mark");
}

/// Tick until `target` is in hand, which must be the tick the drawn mark passes.
fn swap_on_the_drawn_mark(run: &mut Run, target: &str) {
    for _ in 0..100 {
        let passed = tick_loop(run);
        assert_eq!(run.hand() == target, passed, "the hand and the mark agree");
        if passed {
            return;
        }
    }
    panic!("the loop never reaches its mark");
}

const GO: &str = "go";
/// Activities on the one looping `draw` state, each entered by the row reading
/// its index in `@state.go`.
const LOOP_ACTIVITIES: [&str; 3] = ["loiter", "draw", "draw_c"];

/// Take the row into `activity` on the next tick. A `wield` must be entered by
/// a row: one seated ahead of the tick has no switch yet, so the brain leaves it.
fn go(run: &mut Run, activity: &str) {
    let index = LOOP_ACTIVITIES.iter().position(|name| *name == activity);
    let state = run.scene.reg.entity_state_mut(run.enemy).unwrap();
    state.set(GO, index.unwrap() as f32);
}

// Activities sharing one looping state: the scale changes while the state's
// name, and so its running clip, does not.
#[test]
fn a_wield_rescales_a_running_loop_and_a_retarget_keeps_the_lowers_speed() {
    let mut graph = switch_graph(Some("drawn"), false);
    for (name, action) in [
        ("loiter", None),
        ("draw_c", Some(ActionVerb::wield_at(BUILTIN, "drawn"))),
    ] {
        let activity = act("draw", action);
        graph.envelope.activities.insert(name.into(), activity);
    }
    for from in ["idle"].into_iter().chain(LOOP_ACTIVITIES) {
        let rows = LOOP_ACTIVITIES
            .into_iter()
            .enumerate()
            .filter(|(_, to)| *to != from);
        let rows = rows.map(|(index, to)| {
            let when = IrNode::Eq {
                a: Box::new(brain_input(&format!("@state.{GO}"))),
                b: Box::new(IrNode::Const {
                    value: IrValue::Number(index as f32),
                }),
            };
            edge(to, when)
        });
        let transitions = &mut graph.envelope.transitions;
        transitions.insert(from.into(), rows.collect());
    }
    let (mut scene, enemy) = switch_scene(&graph, &[], 200, 300, true);
    // This rig holds the third weapon in hand, rather than building it in.
    let owner = scene.descriptors.last_mut().unwrap();
    owner.mesh.as_mut().unwrap().mounts = None;
    let (mesh, clips, clip_tables) =
        rig(vec![looping("draw", LOOP_SECONDS, &[("drawn", LOOP_MARK)])]);
    scene.reg.set_component(enemy, mesh).unwrap();
    scene.clips = clips;
    scene.clip_tables = clip_tables;
    let mut run = Run::new(scene, enemy, 4.0);

    go(&mut run, "loiter");
    run.tick();
    align_loop(&mut run);
    assert_eq!(run.animation().rate_scale, 1.0);

    go(&mut run, "draw");
    assert!(!tick_loop(&mut run));
    assert_eq!(run.scene.state(enemy), "draw");
    assert_eq!(run.phase(), Some(NpcEquipmentSwitchPhase::Lowering));
    assert_eq!(run.animation().rate_scale, 4.0);
    run.set_haste(0.5);
    go(&mut run, "draw_c");
    assert!(!tick_loop(&mut run));
    let equipment = run.scene.reg.npc_equipment(enemy).unwrap();
    assert_eq!(equipment.switch_target(), Some(BUILTIN), "re-targeted");
    assert_eq!(run.animation().rate_scale, 4.0, "the lower's own speed");
    swap_on_the_drawn_mark(&mut run, BUILTIN);
    while run.phase().is_some() {
        tick_loop(&mut run);
        assert_eq!(run.animation().rate_scale, 4.0, "held past the swap");
    }

    align_loop(&mut run);
    go(&mut run, "draw");
    assert!(!tick_loop(&mut run));
    assert_eq!(run.animation().rate_scale, 0.5, "the second lower's speed");
    swap_on_the_drawn_mark(&mut run, NEXT);

    go(&mut run, "loiter");
    tick_loop(&mut run);
    assert_eq!(run.animation().rate_scale, 1.0);
}

#[test]
fn a_one_shot_past_its_mark_lowers_on_its_timer_at_its_own_rate() {
    // `drawn` swaps at 50 ms and the 50 ms raise ends well before the row.
    let (scene, enemy) = shared_draw_scene(200.0);
    let mut run = Run::new(scene, enemy, 2.0);
    let mut entered = false;
    for _ in 0..30 {
        run.tick();
        if run.scene.state(enemy) == "draw_c" {
            entered = true;
            break;
        }
        assert_eq!(run.animation().rate_scale, 2.0);
    }
    assert!(entered, "the row enters the second wield");
    // The entry tick counts: the press advances its own 25 ms lower.
    for tick in 1..=passes(25) {
        if tick > 1 {
            run.tick();
        }
        assert_eq!(run.animation().current_state, "draw");
        assert_eq!(run.animation().rate_scale, 1.0, "tick {tick}");
        assert_eq!(
            run.hand(),
            if tick < passes(25) { NEXT } else { BUILTIN },
            "tick {tick}"
        );
    }
}
