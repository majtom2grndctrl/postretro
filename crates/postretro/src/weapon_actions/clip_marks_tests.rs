// What a reaction does when an event of the first-person weapon's clip names it: it
// presents to this machine's own player, and nothing else.
// See: context/lib/entity_model.md §Components (Weapon clips)

use log::Level;
use postretro_entities::{
    Emitter, EntityId, FireOrigin, MachineSource, Recipients, ScriptCtx, SequenceTarget,
    SystemReactionCommand, Transform,
};
use postretro_foundation::{ReloadStyle, WeaponClipAction as Action};
use postretro_sim::scripting_systems::reaction_scheduler::SchedulerRole;
use postretro_test_log_capture::LogCapture;
use serde_json::{Value, json};

use super::TickOutcome;
use super::clip_marks_test_fixtures::{
    Commands, Reactions, fire, presented, primitive, rumble, sequence, sound, step, system, wait,
};
use super::machine_test_fixtures::{MachineRig, Press, mirror_in_view, reloading, weapon};
use crate::startup::lifecycle::tests::{script_ctx, test_app};

/// A host or a lone player, then a connected client.
const ROLES: [SchedulerRole; 2] = [SchedulerRole::Host, SchedulerRole::Client];
const OWN_STATE: FireOrigin = FireOrigin::EveryMachine(MachineSource::OwnState);

fn spawn(ctx: &ScriptCtx, position: glam::Vec3) -> EntityId {
    ctx.registry.borrow_mut().spawn(Transform {
        position,
        ..Transform::default()
    })
}

fn all_local(commands: &Commands) -> bool {
    commands.iter().all(|(to, _)| *to == Recipients::Local)
}

#[test]
fn a_clip_mark_runs_presentation_steps_only() {
    for role in ROLES {
        let ctx = ScriptCtx::new();
        let pawn = spawn(&ctx, glam::Vec3::ZERO);
        let mut registry = ctx.registry.borrow_mut();
        registry.set_tags(pawn, vec!["squad".to_owned()]).unwrap();
        drop(registry);
        let reactions = Reactions::new(&ctx, role);
        let flash = json!({ "color": [1, 1, 1, 1], "durationMs": 50 });
        reactions.define(vec![
            sequence(
                "mixed",
                vec![
                    sound("thump"),
                    system("setState", json!({ "slot": "score", "value": 1 })),
                    step(SequenceTarget::Entity(pawn), "note", Value::Null),
                    fire("child"),
                    wait(100),
                    rumble(),
                    system("closeDialog", json!({})),
                    fire("child"),
                ],
            ),
            primitive("child", "bump", Some("squad"), Some("after"), json!({})),
            primitive("after", "flashScreen", None, None, flash),
        ]);
        let logs = LogCapture::start();

        for _ in 0..3 {
            let at_once = reactions.mark([(pawn, "mixed")]);
            assert_eq!(
                presented(&at_once),
                ["playSound", "flashScreen"],
                "{role:?}"
            );
            let landed = reactions.land();
            assert_eq!(presented(&landed), ["rumble", "flashScreen"], "{role:?}");
        }
        assert_eq!(reactions.touched(), 0, "{role:?}: no entity is reached");
        for (reaction, primitive) in [
            ("mixed", "setState"),
            ("mixed", "note"),
            ("mixed", "closeDialog"),
            ("child", "bump"),
        ] {
            let skipped = format!("reaction `{reaction}`: `{primitive}` does not run");
            logs.assert_logged_once(Level::Warn, &skipped);
        }
        let records = logs.records();
        let warned = records.iter().filter(|log| log.level <= Level::Warn);
        assert_eq!(warned.count(), 4, "{role:?}: {records:?}");

        logs.clear();
        assert!(reactions.mark([(pawn, "no_such_reaction")]).is_empty());
        logs.assert_nothing_above(Level::Info);

        // The same reaction fired by gameplay is whole.
        let at_once = reactions.gameplay("mixed", OWN_STATE);
        assert_eq!(presented(&at_once), ["playSound", "other", "flashScreen"]);
        assert_eq!(reactions.touched(), 2, "{role:?}: `note`, then `bump`");
    }
}

#[test]
fn a_clip_mark_ignores_audience() {
    let audiences = [
        None,
        Some("everyone"),
        Some("@player"),
        Some("@activators"),
        Some("@trigger"),
    ];
    let presentation = [
        ("playSound", json!({ "sound": "thump" })),
        ("rumble", json!({ "strong": 0.3, "durationMs": 60 })),
        (
            "flashScreen",
            json!({ "color": [1, 1, 1, 1], "durationMs": 50 }),
        ),
        ("vignette", json!({ "strength": 0.5, "durationMs": 50 })),
        ("screenShake", json!({ "amplitude": 0.2, "durationMs": 50 })),
    ];
    let addressed = || {
        let mut steps = Vec::new();
        for audience in audiences {
            for (primitive, args) in &presentation {
                let mut args = args.clone();
                if let Some(audience) = audience {
                    args["audience"] = json!(audience);
                }
                steps.push(system(primitive, args));
            }
        }
        steps
    };
    let count = audiences.len() * presentation.len();
    for role in ROLES {
        let ctx = ScriptCtx::new();
        let stands = glam::Vec3::new(3.0, 4.0, 5.0);
        let pawn = spawn(&ctx, stands);
        let reactions = Reactions::new(&ctx, role);
        let mut waits = vec![fire("nested"), wait(100)];
        waits.extend(addressed());
        waits.push(fire("nested"));
        reactions.define(vec![
            sequence("beat", waits),
            sequence("nested", addressed()),
            sequence(
                "anchored",
                vec![system(
                    "playSound",
                    json!({ "sound": "clack", "at": "@emitter" }),
                )],
            ),
        ]);
        let logs = LogCapture::start();

        let at_once = reactions.mark([(pawn, "beat")]);
        assert_eq!(at_once.len(), count, "{role:?}");
        assert!(all_local(&at_once), "{role:?}: {at_once:?}");
        let landed = reactions.land();
        assert_eq!(landed.len(), 2 * count, "{role:?}: after a wait");
        assert!(all_local(&landed), "{role:?}: {landed:?}");

        // A sound at its emitter plays where the view's own sounds do.
        let anchored = reactions.mark([(pawn, "anchored")]);
        let clack = SystemReactionCommand::PlaySound {
            audience: None,
            sound: "clack".to_owned(),
            bus: None,
            at: Some(Emitter::Entity {
                id: pawn,
                origin: stands,
            }),
        };
        assert_eq!(anchored, [(Recipients::Local, clack)], "{role:?}");
        logs.assert_nothing_above(Level::Info);
    }
}

/// A rifle whose reload fires `beat` a third of the way in, a pistol beside it, and
/// the frame the rifle's clip has just passed that event.
fn just_marked() -> (MachineRig, Reactions) {
    let gun = |name| {
        let actions = [Action::Reload, Action::PutAway, Action::Draw];
        let mut gun = weapon(name, &actions, |weapon| {
            weapon.resource = reloading(ReloadStyle::Magazine, 500);
            (weapon.lower_ms, weapon.raise_ms) = (100, 100);
        });
        mirror_in_view(&mut gun, 0.0);
        gun
    };
    let mut rifle = gun("rifle");
    let clips = rifle.weapon.as_mut().unwrap().clips.as_mut().unwrap();
    let events = &mut clips.view.reload.as_mut().unwrap().events;
    events.get_mut("early").unwrap().emits = Some("beat".to_owned());
    let mut rig = MachineRig::with_views(vec![rifle, gun("pistol")]);
    let reactions = Reactions::new(&rig.ctx, SchedulerRole::Host);
    reactions.define(vec![beat()]);
    rig.edit_weapon(0, |weapon| weapon.magazine -= 1);
    rig.tick(Press::Nothing);
    rig.view_frame(0.5);
    rig.tick(Press::Reload);
    for _ in 0..30 {
        rig.view_frame(0.5);
        if rig.actions.view_emits().next().is_some() {
            let at_once = reactions.mark(rig.actions.view_emits());
            assert_eq!(presented(&at_once), ["playSound"]);
            return (rig, reactions);
        }
        rig.tick(Press::Nothing);
    }
    panic!("the reload passes its event");
}

fn beat() -> postretro_entities::NamedReaction {
    let steps = vec![
        sound("thump"),
        system("closeDialog", json!({})),
        wait(400),
        rumble(),
    ];
    sequence("beat", steps)
}

#[test]
fn a_clip_marks_wait_outlives_the_action_and_dies_with_the_level() {
    // Another weapon comes up in place of the one whose clip it was.
    let (mut rig, reactions) = just_marked();
    rig.tick(Press::Select(1));
    for _ in 0..20 {
        rig.view_frame(0.5);
        let more = reactions.mark(rig.actions.view_emits());
        assert!(more.is_empty(), "the reload is cut: {more:?}");
        rig.tick(Press::Nothing);
    }
    let (held, _) = rig.view_frame(0.5).action().unwrap_or((Action::Idle, 0.0));
    assert_ne!(held, Action::Reload);
    assert_eq!(presented(&reactions.land()), ["rumble"]);

    // The pawn is gone.
    let (mut rig, reactions) = just_marked();
    rig.ctx.registry.borrow_mut().despawn(rig.pawn).unwrap();
    rig.observe(&TickOutcome::default());
    rig.present_at(0.5);
    assert_eq!(rig.actions.view_emits().count(), 0);
    assert_eq!(presented(&reactions.land()), ["rumble"]);

    // A reload of the mod drops it, then so does leaving the level. Each lets the
    // step it cannot run be told of again.
    let mut app = test_app();
    let ctx = script_ctx(&app);
    let scheduler = app.session.as_ref().unwrap().scripting.scheduler.clone();
    let pawn = spawn(&ctx, glam::Vec3::ZERO);
    let logs = LogCapture::start();
    let warned = || {
        let records = logs.records();
        let told = records
            .iter()
            .filter(|log| log.message.contains("`closeDialog` does not run"));
        told.count()
    };
    let ends: [fn(&mut crate::App); 2] = [
        |app| app.rebuild_reactions_after_staged_commit(),
        |app| app.unload_level(),
    ];
    let reactions = Reactions::over(&ctx, scheduler, SchedulerRole::Host);
    reactions.define(vec![beat()]);
    for (told, end) in ends.into_iter().enumerate() {
        for _ in 0..2 {
            assert_eq!(presented(&reactions.mark([(pawn, "beat")])), ["playSound"]);
        }
        assert_eq!(warned(), told + 1, "once until then");
        assert_eq!(reactions.scheduler.pending_len(), 1);
        end(&mut app);
        assert_eq!(reactions.scheduler.pending_len(), 0);
        assert!(reactions.land().is_empty(), "nothing is left to land");
    }
    let reactions = Reactions::over(&ctx, reactions.scheduler.clone(), SchedulerRole::Host);
    reactions.define(vec![beat()]);
    let pawn = spawn(&ctx, glam::Vec3::ZERO);
    reactions.mark([(pawn, "beat")]);
    assert_eq!(warned(), 3, "another level");
}

/// Passed again while its tail waits, a mark repeats only what comes before the wait.
/// Gameplay's tail of the same reaction is another one, whichever came first.
#[test]
fn a_clip_marks_tail_and_gameplays_do_not_absorb_each_other() {
    for role in ROLES {
        for clip_first in [true, false] {
            let ctx = ScriptCtx::new();
            let pawn = spawn(&ctx, glam::Vec3::ZERO);
            let reactions = Reactions::new(&ctx, role);
            let steps = vec![sound("thump"), wait(100), rumble()];
            reactions.define(vec![sequence("beat", steps)]);
            let marked_twice = || {
                let at_once = reactions.mark([(pawn, "beat"), (pawn, "beat")]);
                assert_eq!(presented(&at_once), ["playSound", "playSound"]);
            };
            if clip_first {
                marked_twice();
                assert_eq!(reactions.scheduler.pending_len(), 1, "{role:?}");
            }
            let fired = reactions.gameplay("beat", OWN_STATE);
            assert_eq!(presented(&fired), ["playSound"]);
            if !clip_first {
                marked_twice();
            }
            assert_eq!(reactions.scheduler.pending_len(), 2, "{role:?}");
            assert_eq!(presented(&reactions.land()), ["rumble", "rumble"]);
        }
    }
}
