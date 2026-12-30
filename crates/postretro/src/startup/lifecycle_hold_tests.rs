//! What holds between a swap's first frame and its last, by whole frames with
//! real ticks: nothing of the level acts, the mod's reactions do, and what they
//! ask of the level waits for it.
//! See: context/lib/boot_sequence.md §3 (The hold)

use postretro_entities::components::billboard_emitter::BillboardEmitterComponent;
use postretro_entities::components::health::{
    DamageContext, DamageProducer, HealthComponent, apply_damage_with_context,
};
use postretro_entities::presentation_overrides::PresentationComponent;
use postretro_entities::{
    ComponentKind, ComponentValue, EntityId, GroupKind, NamedReaction, ReactionDescriptor,
    SequenceStep, SequenceTarget, SlotValue, Transform,
};
use postretro_foundation::DamagePayload;
use postretro_level_loader::LevelWorld;
use postretro_test_log_capture::LogCapture;
use winit::event::MouseButton;
use winit::keyboard::KeyCode;

use super::lifecycle_commit_crowd_fixtures::{
    answered, baked_for_a_tall_agent, mark_of, spawn_a_shot,
};
use super::lifecycle_commit_run_fixtures::*;
use super::lifecycle_commit_tests::trigger_record;
use super::lifecycle_hold_test_fixtures::*;
use super::lifecycle_test_fixtures::script_ctx;
use super::seam_test_fixtures::*;
use super::*;
use crate::input::{Action, PhysicalInput};
use crate::scripting::builtins::entity_spawner;
use crate::startup::LevelRequest;

/// Out of the arrival door's box, in its cell's open air.
const PAST_THE_DOOR: Vec3 = Vec3::new(63.5, 1.2, 40.0);

/// In the arrival cell's open air, clear of the mat.
const OFF_THE_MAT: Vec3 = Vec3::new(63.5, 1.2, 56.0);

const TICK: f32 = 1.0 / 60.0;

/// A level whose door says `arrived`, with a touch trigger under it that says
/// `stepped`, and a mover that sets off by itself.
fn announcing_level() -> LevelWorld {
    let script = data_script(serde_json::json!([
        level_note("levelLoad"),
        level_note("arrived"),
        level_note("stepped"),
    ]));
    crowd_past_the_door(&script, |world| {
        world.seams.seams[0].reactions.on_arrive = "arrived".to_string();
        world.kinematic_geometry.movers[0].start_on_spawn = true;
        let mut mat = trigger_record("mat", 0);
        mat.aabb_min = [58.0, 0.0, -4.0];
        mat.aabb_max = [67.0, 4.0, 50.0];
        mat.on_fire = "stepped".to_string();
        world.trigger_volumes.push(mat);
    })
}

/// Every component of what the level holds still but its drawn meshes, whose
/// poses run on.
fn held_things(hold: &Hold) -> Vec<(EntityId, ComponentValue)> {
    let ctx = script_ctx(&hold.app);
    let registry = ctx.registry.borrow();
    let mut things = registry_dump(&hold.app);
    things.retain(|(id, value)| registry.is_held(*id) && !matches!(value, ComponentValue::Mesh(_)));
    things
}

fn mover_position(hold: &Hold) -> Vec3 {
    let ctx = script_ctx(&hold.app);
    let registry = ctx.registry.borrow();
    let mut movers = registry.iter_with_kind(ComponentKind::KinematicMover);
    let (id, _) = movers.next().expect("the level's mover");
    registry.get_component::<Transform>(id).unwrap().position
}

// Production change this catches: a tick step that runs what
// the map placed, a seam or trigger that arms before the last frame, stages that
// finish after the frame's ticks, or an `arrive` that fires each tick or never.
#[test]
fn nothing_of_a_level_acts_until_the_tick_after_its_level_load() {
    for ticks_on_the_last_frame in [0, 1, 3] {
        let mut hold = Hold::before(announcing_level(), ModSet::default());
        assert!(hold.swap(1).is_empty());
        for _ in 0..8 {
            // After the frame's own stage, and after its tick.
            let (before, heard) = hold.play_seeing(1, held_things);
            assert!(before.len() > 10, "the level is there");
            assert!(heard.is_empty());
            assert_eq!(held_things(&hold), before);
            assert!(hold.held());
        }
        let host = local_pawn(&hold.app);
        assert!(hold.app.seam_stage.is_latched(host, 0));

        let acted = ["stepped", "arrived"];
        let parked = mover_position(&hold);
        let last = hold.finish(ticks_on_the_last_frame);
        if ticks_on_the_last_frame == 0 {
            assert_eq!(last, ["levelLoad"]);
            assert_eq!(hold.play(1), acted);
        } else {
            assert_eq!(last, ["levelLoad", "stepped", "arrived"]);
        }
        assert!(mover_position(&hold).distance(parked) > 1.0, "it set off");
        assert!(hold.play(3).is_empty(), "each once");
        let host = local_pawn(&hold.app);
        assert!(hold.app.seam_stage.is_latched(host, 0), "it never left");
        assert!(hold.app.level_requests.is_empty());
    }
}

// A level small enough to need one stepper frame before its last.
#[test]
fn a_level_acts_on_the_ticks_of_its_last_frame() {
    let mut hold = Hold::before(announcing_level(), ModSet::default());
    assert!(hold.swap(3).is_empty());
    assert_eq!(hold.finish(1), ["levelLoad", "stepped", "arrived"]);
}

// Production change this catches: a seam stage that does not
// follow the players through a hold, or a last frame that latches them anew.
#[test]
fn leaving_the_door_unlatches_it_and_coming_back_goes_through() {
    enum Then {
        Stays,
        Leaves,
        ComesBack,
    }
    for then in [Then::Stays, Then::Leaves, Then::ComesBack] {
        let mut hold = Hold::before(announcing_level(), ModSet::default());
        hold.swap(1);
        let host = local_pawn(&hold.app);
        let arrival = transform(&hold.app, host).position;
        if !matches!(then, Then::Stays) {
            place(&hold.app, host, PAST_THE_DOOR, 0.0, Vec3::ZERO);
            assert!(hold.play(1).is_empty());
            assert!(!hold.app.seam_stage.is_latched(host, 0));
        }
        if matches!(then, Then::ComesBack) {
            place(&hold.app, host, arrival, 0.0, Vec3::ZERO);
            assert!(hold.play(1).is_empty());
            assert!(hold.app.level_requests.is_empty(), "nothing is armed yet");
        }
        assert_eq!(hold.finish(1), ["levelLoad", "stepped", "arrived"]);
        let back = hold.app.level_requests.front();
        if matches!(then, Then::ComesBack) {
            assert!(matches!(
                back,
                Some(LevelRequest::Seam { catalog_id, seam, .. })
                    if catalog_id == SOURCE && seam == DOOR
            ));
        } else {
            assert!(back.is_none());
        }
    }
}

/// Damage past any health here, on `id`. Whether it landed.
fn strike(hold: &Hold, id: EntityId) -> bool {
    let ctx = script_ctx(&hold.app);
    let blow = DamagePayload {
        amount: 1000.0,
        impulse: Vec3::new(4.0, 0.0, 0.0),
        damage_type: None,
    };
    let from = DamageContext::new("script", DamageProducer::InTick);
    apply_damage_with_context(&mut ctx.registry.borrow_mut(), id, &blow, from)
}

fn marked(hold: &Hold, mark: &str) -> EntityId {
    let ctx = script_ctx(&hold.app);
    let registry = ctx.registry.borrow();
    let mut placed = registry.iter_with_kind(ComponentKind::MapOrdinal);
    placed
        .find(|(id, _)| mark_of(&registry, *id).as_deref() == Some(mark))
        .unwrap_or_else(|| panic!("`{mark}` has spawned"))
        .0
}

// Production change this catches: a chokepoint that asks nothing of the
// hold, or a kill the level's progress counts before it is whole.
#[test]
fn an_early_placement_takes_no_harm_and_its_later_death_counts_once() {
    let script = data_script(serde_json::json!([
        { "name": "count", "progress": { "tag": "pack", "at": 1.0, "fire": "cleared" } },
        level_note("cleared"),
    ]));
    let world = crowd_past_the_door(&script, |_| {});
    let mut hold = Hold::before(world, ModSet::default());
    hold.swap(1);
    let early = marked(&hold, "pack 1");
    assert!(!strike(&hold, early));
    assert!(hold.play(1).is_empty());
    {
        let ctx = script_ctx(&hold.app);
        let registry = ctx.registry.borrow();
        let health = registry.get_component::<HealthComponent>(early).unwrap();
        assert_eq!(health.current, 100.0);
    }

    assert!(hold.finish(0).is_empty());
    for later in ["pack 0", "pack 2"] {
        assert!(strike(&hold, marked(&hold, later)));
    }
    assert!(hold.play(1).is_empty(), "the early one lives, and counts");
    assert!(strike(&hold, early));
    let mut heard = hold.play(1);
    heard.extend(hold.play(1));
    assert_eq!(heard, ["cleared"]);
}

// Production change this catches: a swap that leaves the mod's set
// unbound until the last frame, one that binds the level's with it, or a last
// frame that binds the mod's again as new.
#[test]
fn the_mods_reactions_answer_a_players_death_while_the_level_is_held() {
    // Seen on its first tick by a player who is hurt already.
    let script = data_script_of(
        r#"return {
            reactions: [
                { name: "levelLoad", primitive: "note", args: { what: "levelLoad" } },
                { name: "ofTheLevel", primitive: "note", args: { what: "ofTheLevel" } },
            ],
            playerEvents: [{
                edge: "becomes",
                condition: {
                    op: "lt",
                    a: { op: "input", name: "player.health" },
                    b: { op: "const", value: 30 },
                },
                fire: ["ofTheLevel"],
            }],
        };"#,
    );
    let mod_set = ModSet {
        reactions: vec![note("event"), note("crossing")],
        crossings: vec![crossing_low_health(&["crossing"])],
        player_events: vec![when_health_is_low(&["event"])],
    };
    let mut hold = Hold::before(crowd_past_the_door(&script, |_| {}), mod_set);
    assert!(hold.swap(1).is_empty());
    assert!(strike(&hold, local_pawn(&hold.app)));
    assert_eq!(hold.play(1), ["event", "crossing"]);
    for _ in 0..5 {
        assert!(hold.play(1).is_empty());
    }
    assert_eq!(hold.finish(1), ["levelLoad", "ofTheLevel"]);
    assert!(hold.play(1).is_empty());
}

// Production change this catches: player starts that are published after the
// swap frame, a respawn that waits for the level or ends the hold, or one that
// measures the player by the size its nav was baked for.
#[test]
fn a_player_who_dies_while_the_level_is_held_respawns_at_its_start() {
    let script = data_script(serde_json::json!([level_note("levelLoad")]));
    let world = || {
        crowd_past_the_door(&script, |world| {
            world.navmesh = Some(baked_for_a_tall_agent());
        })
    };
    let loaded = Hold::loaded(world(), ModSet::default());
    let start = transform(&loaded.app, local_pawn(&loaded.app)).position;

    let mod_set = ModSet {
        reactions: vec![respawn_players("again")],
        player_events: vec![when_health_is_low(&["again"])],
        ..Default::default()
    };
    let mut hold = Hold::before(world(), mod_set);
    hold.swap(1);
    let host = local_pawn(&hold.app);
    assert!(transform(&hold.app, host).position.distance(start) > 10.0);
    assert!(strike(&hold, host));
    // One tick sees the death, and the next begins with the respawn.
    assert!(hold.play(1).is_empty());
    assert!(hold.play(1).is_empty());

    assert_eq!(local_pawn(&hold.app), host);
    let stands = transform(&hold.app, host).position;
    // The tick after the respawn has pulled it down a little.
    assert!(stands.distance(start) < 0.05, "{stands} is not {start}");
    {
        let ctx = script_ctx(&hold.app);
        let registry = ctx.registry.borrow();
        let health = registry.get_component::<HealthComponent>(host).unwrap();
        assert_eq!(health.current, 100.0);
    }
    assert!(hold.held());
    assert!(hold.play(1).is_empty());
    assert_eq!(hold.finish(1), ["levelLoad"]);
    assert!(hold.play(1).is_empty());
}

// Production change this catches: a held level whose players stand still, or a
// swap that makes them press a held key again.
#[test]
fn a_player_moves_by_the_key_it_holds_through_every_frame_of_a_swap() {
    let script = data_script(serde_json::json!([]));
    let mut hold = Hold::before(crowd_past_the_door(&script, |_| {}), ModSet::default());
    // It crosses moving along -z, so the key alone turns it round.
    hold.hold_facing_z(PhysicalInput::Key(KeyCode::KeyW));
    hold.swap(1);
    let host = local_pawn(&hold.app);
    for _ in 0..8 {
        let position = transform(&hold.app, host).position;
        let speed = movement(&hold.app, host).velocity.z;
        hold.play(1);
        assert!(hold.held());
        assert!(transform(&hold.app, host).position.distance(position) > 1e-3);
        assert!(movement(&hold.app, host).velocity.z > speed);
    }
    let position = transform(&hold.app, host).position;
    hold.finish(1);
    hold.play(1);
    assert!(transform(&hold.app, host).position.distance(position) > 1e-3);
    let input = &mut hold.app.session.as_mut().unwrap().input_system;
    let forward = input.snapshot().axis_value(Action::MoveForward);
    assert!(forward.abs() > 0.5, "still held");
}

/// The one projectile in flight, and where it is.
fn shot_in_flight(hold: &Hold) -> Option<(EntityId, Vec3)> {
    let ctx = script_ctx(&hold.app);
    let registry = ctx.registry.borrow();
    let mut shots = registry.iter_with_kind(ComponentKind::Projectile);
    let (shot, _) = shots.next()?;
    assert!(shots.next().is_none(), "one press, one shot");
    let transform = registry.get_component::<Transform>(shot).unwrap();
    Some((shot, transform.position))
}

// Production change this catches: a gun that waits for the level, or a shot of
// a player's that is held with it.
#[test]
fn a_shot_fired_on_the_swap_frame_flies_and_lands_while_the_level_is_held() {
    let script = data_script(serde_json::json!([level_note("levelLoad")]));
    let wall = Vec3::new(63.5, 1.7, 5.0);
    let world = wall_at(crowd_past_the_door(&script, |_| {}), wall);
    let mod_set = ModSet {
        reactions: vec![note("activate"), note("impact")],
        ..Default::default()
    };
    let mut hold = Hold::armed_before(world, mod_set);
    hold.hold_facing_z(PhysicalInput::MouseButton(MouseButton::Left));
    assert_eq!(hold.swap(1), ["activate"]);

    let mut flown = 0;
    let landed = loop {
        let (shot, from) = shot_in_flight(&hold).expect("it flies");
        assert!(!script_ctx(&hold.app).registry.borrow().is_held(shot));
        let heard = hold.play(1);
        assert!(hold.held());
        if !heard.is_empty() {
            break heard;
        }
        let (_, to) = shot_in_flight(&hold).expect("it has not landed");
        let step = Vec3::Z * SHOT_SPEED * TICK;
        assert!((to - from).distance(step) < 1e-3, "{from} to {to}");
        flown += 1;
        assert!(flown < 8, "it flew past the wall");
    };
    assert_eq!(landed, ["impact"]);
    assert!(flown > 1);
    assert!(shot_in_flight(&hold).is_none());
    assert_eq!(hold.finish(0), ["levelLoad"]);
}

fn alarm_set() -> ModSet {
    ModSet {
        reactions: vec![note("event"), note("crossing")],
        crossings: vec![crossing_the_alarm(&["crossing"])],
        player_events: vec![when_the_alarm_goes(&["event"])],
    }
}

// Production change this catches: a swap that forgets what a condition
// last was, or a loading screen that starts to remember it.
#[test]
fn a_condition_met_before_the_swap_fires_nothing_until_it_is_met_anew() {
    let script = data_script(serde_json::json!([level_note("levelLoad")]));
    let world = || crowd_past_the_door(&script, |_| {});
    let mut hold = Hold::before(world(), alarm_set());
    hold.alarm(true);
    assert_eq!(hold.play(1), ["event", "crossing"]);
    assert!(hold.swap(1).is_empty());
    assert!(hold.play(1).is_empty());
    assert_eq!(hold.finish(1), ["levelLoad"]);
    assert!(hold.play(1).is_empty());
    assert!(hold.alarm_anew().is_empty());
    assert_eq!(hold.play(1), ["event", "crossing"]);

    // Every player starts unobserved behind a loading screen, and a crossing
    // arms on the value as it is.
    hold.load(world());
    assert_eq!(hold.play(1), ["levelLoad", "event"]);
}

// The mod's reaction would answer the event, were it still bound.
#[test]
fn an_event_of_the_level_left_fires_nothing_while_the_next_is_held() {
    let script = data_script(serde_json::json!([level_note("levelLoad")]));
    let mod_set = ModSet {
        reactions: vec![note("event")],
        ..Default::default()
    };
    let mut hold = Hold::before(crowd_past_the_door(&script, |_| {}), mod_set);
    {
        let ctx = script_ctx(&hold.app);
        let mut data = ctx.data_registry.borrow_mut();
        data.set_level_player_events(vec![when_the_alarm_goes(&["event"])]);
        data.recompose(&[]);
    }
    hold.app.rebuild_player_events(true);
    hold.alarm(true);
    assert_eq!(hold.play(1), ["event"]);
    hold.alarm(false);
    assert!(hold.play(1).is_empty());

    assert!(hold.swap(1).is_empty());
    hold.alarm(true);
    assert!(hold.play(1).is_empty());
    assert_eq!(hold.finish(1), ["levelLoad"]);
}

fn step(id: SequenceTarget, primitive: &str, args: serde_json::Value) -> SequenceStep {
    SequenceStep {
        id,
        primitive: primitive.to_string(),
        args,
    }
}

fn saying(what: &str) -> SequenceStep {
    let args = serde_json::json!({ "what": what });
    step(SequenceTarget::System, "note", args)
}

/// Says `before`, waits a tenth of a second, does `last`.
fn paused(name: &str, before: &str, interruptible: bool, last: SequenceStep) -> NamedReaction {
    let wait = serde_json::json!({ "durationMs": 100.0, "interruptible": interruptible });
    NamedReaction {
        name: name.to_string(),
        unnamed: false,
        descriptor: ReactionDescriptor::Sequence(vec![
            saying(before),
            step(SequenceTarget::Wait, "wait", wait),
            last,
        ]),
    }
}

/// Says `before`, waits, says `after`.
fn beat() -> NamedReaction {
    paused("beat", "before", false, saying("after"))
}

// Regression: with no swap under way, a frame's request drain read the script
// time its ticks were still to set.
#[test]
fn only_a_swaps_frames_open_on_their_own_script_time() {
    let script = data_script(serde_json::json!([]));
    let mut hold = Hold::before(crowd_past_the_door(&script, |_| {}), ModSet::default());
    let read = |hold: &Hold| script_ctx(&hold.app).presentation_script_time.get();
    hold.play(1);
    let last = read(&hold);
    let (opened, _) = hold.play_seeing(2, read);
    assert_eq!(opened, last);
    assert_ne!(read(&hold), last);

    hold.swap(1);
    let last = read(&hold);
    let (opened, _) = hold.play_seeing(2, read);
    assert_ne!(opened, last);
    assert_eq!(opened, read(&hold));
}

// Production change this catches: a wait that outlives the level
// it began in, or a level clock's restart that drops the ones begun since.
#[test]
fn a_wait_ends_with_the_level_it_began_in() {
    let script = data_script(serde_json::json!([level_note("levelLoad")]));
    let mod_set = ModSet {
        reactions: vec![beat()],
        crossings: vec![crossing_the_alarm(&["beat"])],
        ..Default::default()
    };
    let mut hold = Hold::before(crowd_past_the_door(&script, |_| {}), mod_set);
    hold.alarm(true);
    assert_eq!(hold.play(1), ["before"]);
    let log = LogCapture::start();
    assert!(hold.swap(1).is_empty());
    log.assert_logged_once(log::Level::Warn, "[Scheduler] dropping 1 pending");
    assert!(hold.play(8).is_empty(), "the rest of the first is gone");

    assert!(hold.alarm_anew().is_empty());
    assert_eq!(hold.play(1), ["before"]);
    assert_eq!(hold.finish(1), ["levelLoad"]);
    assert_eq!(hold.play(8), ["after"]);
    log.assert_logged_once(log::Level::Warn, "[Scheduler] dropping");
}

// Production change this catches: a check of the mod's set that takes a name or
// a trigger of the level's for a mistake before the level's set is there, or one
// that no longer finds a real mistake once it is.
#[test]
fn the_mods_reactions_name_what_the_level_has_yet_to_bring() {
    let script = data_script(serde_json::json!([
        level_note("levelLoad"),
        level_note("ofTheLevel"),
    ]));
    let world = crowd_past_the_door(&script, |world| {
        let mut far = trigger_record("far", 0);
        far.fire_mode = 1;
        far.on_fire = "guarded".to_string();
        world.trigger_volumes.push(far);
    });
    let of_the_level = serde_json::json!({ "event": "ofTheLevel" });
    let fire = step(SequenceTarget::Fire, "fire", of_the_level);
    let mod_set = ModSet {
        reactions: vec![
            paused("calling", "calls", false, fire),
            paused("guarded", "guards", true, saying("unbroken")),
        ],
        crossings: vec![crossing_the_alarm(&["calling", "guarded"])],
        player_events: vec![when_health_is_low(&["ofTheLevel", "ofNoLevel"])],
    };
    let mut hold = Hold::before(world, mod_set);
    let log = LogCapture::start();
    hold.swap(1);
    hold.alarm(true);
    assert_eq!(hold.play(1), ["calls", "guards"]);
    for level in [log::Level::Warn, log::Level::Error] {
        for mistake in ["(V3)", "(V6)", "matches no active reaction"] {
            log.assert_not_logged(level, mistake);
        }
    }

    assert_eq!(hold.finish(1), ["levelLoad"]);
    assert_eq!(hold.play(8), ["ofTheLevel", "unbroken"]);
    log.assert_not_logged(log::Level::Error, "(V3)");
    log.assert_not_logged(log::Level::Warn, "(V6)");
    log.assert_not_logged(log::Level::Warn, "`ofTheLevel` matches no active");
    log.assert_logged_once(log::Level::Warn, "`ofNoLevel` matches no active");
}

// Production change this catches: a family that reads zero through the hold, so
// that a condition on it ends and is met again, or one that no tick writes after.
#[test]
fn who_stands_on_a_tag_reads_the_same_until_the_levels_first_tick() {
    let stood = || {
        let mod_set = ModSet {
            reactions: vec![note("on"), note("off")],
            crossings: vec![crossing_onto("mat", "on"), crossing_off("mat", "off")],
            ..Default::default()
        };
        let mut hold = Hold::before(announcing_level(), mod_set);
        hold.occupy("mat", 1.0);
        assert_eq!(hold.play(0), ["on"]);
        assert!(hold.swap(1).is_empty());
        for ticks in [0, 1, 3] {
            assert!(hold.play(ticks).is_empty());
            assert_eq!(hold.occupants("mat"), SlotValue::Number(1.0));
        }
        hold
    };
    // The next level's mat is under the door.
    let mut stays = stood();
    assert_eq!(stays.finish(0), ["levelLoad"]);
    assert_eq!(stays.play(1), ["stepped", "arrived"]);
    assert_eq!(stays.occupants("mat"), SlotValue::Number(1.0));

    let mut leaves = stood();
    let host = local_pawn(&leaves.app);
    place(&leaves.app, host, OFF_THE_MAT, 0.0, Vec3::ZERO);
    assert_eq!(leaves.finish(0), ["levelLoad"]);
    let heard = leaves.play(1);
    assert!(heard.contains(&"off".to_string()), "{heard:?}");
    assert_eq!(leaves.occupants("mat"), SlotValue::Number(0.0));
}

// Production change this catches: a tick's command that runs over a
// held level, one that is lost, or one that runs twice.
#[test]
fn a_spawner_fired_while_the_level_is_held_spawns_once_it_is_whole() {
    let script = data_script(serde_json::json!([level_note("levelLoad")]));
    let mod_set = ModSet {
        reactions: vec![spawn_from("raid", WAVE)],
        player_events: vec![when_the_alarm_goes(&["raid"])],
        ..Default::default()
    };
    let mut hold = Hold::before(crowd_past_the_door(&script, |_| {}), mod_set);
    hold.alarm(true);
    hold.swap(1);
    assert_eq!(hold.count(RAIDER), 0);
    assert_eq!(waiting(&hold), 1, "on the swap frame's first tick");
    hold.alarm_anew();
    hold.play(1);
    assert_eq!(hold.count(RAIDER), 0);
    assert_eq!(waiting(&hold), 2);

    assert_eq!(hold.finish(0), ["levelLoad"]);
    assert_eq!(hold.count(RAIDER), 4, "two waves of two");
    assert_eq!(waiting(&hold), 0);
    hold.play(2);
    assert_eq!(hold.count(RAIDER), 4);
}

fn waiting(hold: &Hold) -> usize {
    script_ctx(&hold.app).held_commands.len()
}

// Production change this catches: a group resolved when the command was
// issued, commands that run ahead of `levelLoad` or out of order, a step on the
// players that waits, or a list the level's end leaves behind.
#[test]
fn a_command_to_the_levels_npcs_waits_and_reaches_all_of_them() {
    let script = data_script(serde_json::json!([level_note("levelLoad")]));
    let mod_set = || ModSet {
        reactions: vec![
            tell("pack", GroupKind::Npc, Some("pack")),
            tell("wave", GroupKind::Npc, Some("nobody")),
            tell("players", GroupKind::Player, None),
            note("chime"),
        ],
        player_events: vec![when_the_alarm_goes(&["pack", "wave", "players", "chime"])],
        ..Default::default()
    };
    let twice = || {
        let world = crowd_past_the_door(&script, |_| {});
        let mut hold = Hold::before(world, mod_set());
        hold.swap(1);
        hold.alarm(true);
        assert_eq!(hold.play(1), ["players 1", "chime"]);
        assert!(hold.alarm_anew().is_empty());
        assert_eq!(hold.play(1), ["players 1", "chime"]);
        assert_eq!(waiting(&hold), 4);
        hold
    };
    let mut hold = twice();
    let once_each = ["levelLoad", "pack 3", "pack 3"];
    assert_eq!(hold.finish(1), once_each, "and no NPC is `nobody`");
    assert!(hold.play(1).is_empty());

    let mut left = twice();
    left.app.enqueue_level_request(LevelRequest::Unload);
    left.app.change_levels();
    assert!(left.app.level.is_none());
    assert_eq!(waiting(&left), 0);
}

// Production change this catches: an `onComplete` that runs as its command is
// kept, one lost with it kept, one that runs ahead of it, or one that outlives
// the level.
#[test]
fn what_follows_a_command_that_waits_runs_after_it() {
    let script = data_script(serde_json::json!([level_note("levelLoad")]));
    let mod_set = || ModSet {
        reactions: vec![
            then(spawn_from("raid", WAVE), "raided"),
            then(tell("players", GroupKind::Player, None), "told"),
            then(tell("pack", GroupKind::Npc, Some("pack")), "packed"),
            note("raided"),
            note("told"),
            note("packed"),
        ],
        // One bound to the tick, the other fired by name.
        player_events: vec![when_the_alarm_goes(&["raid", "players"])],
        crossings: vec![crossing_the_alarm(&["pack"])],
    };
    let told = || {
        let world = crowd_past_the_door(&script, |_| {});
        let mut hold = Hold::before(world, mod_set());
        hold.swap(1);
        hold.alarm(true);
        assert_eq!(hold.play(1), ["players 1", "told"]);
        assert_eq!(waiting(&hold), 4, "two commands and what follows each");
        hold
    };
    let mut hold = told();
    let in_order = ["levelLoad", "raided", "pack 3", "packed"];
    assert_eq!(hold.finish(0), in_order);
    assert_eq!(hold.count(RAIDER), 2);
    assert!(hold.play(2).is_empty());

    let mut left = told();
    left.app.enqueue_level_request(LevelRequest::Unload);
    left.app.change_levels();
    assert_eq!(waiting(&left), 0, "they end with the level");
}

/// `levelLoad` spawns three more of the pack, and the script keeps which
/// emitters it was told of.
fn reinforced_level() -> LevelWorld {
    let script = data_script_of(
        r#"
        const emitters = worldQuery({ component: "emitter" }).map((member) =>
            ({ id: member.id, primitive: "armTrigger", args: {} }));
        return { reactions: [
            { name: "levelLoad", primitive: "spawnFromSpawner", tag: "reserve" },
            { name: "seen", sequence: emitters },
        ] };
        "#,
    );
    crowd_past_the_door(&script, |world| {
        let keys = [
            ("mark", "reserve"),
            ("archetype", GRUNT),
            ("count", "3"),
            ("spawned_tags", "pack"),
        ];
        let reserve = placement(entity_spawner::CLASSNAME, 75.0, &["reserve"], &keys);
        world.map_entities.push(reserve);
    })
}

/// A shot a player fired: it lights its way and trails smoke.
fn carried_shot(hold: &Hold) -> EntityId {
    let ctx = script_ctx(&hold.app);
    ctx.registry.borrow_mut().set_players_spawn(true);
    let shot = spawn_a_shot(&hold.app);
    ctx.registry.borrow_mut().set_players_spawn(false);
    shot
}

// Production change this catches: reserved slots given back in
// another order or after `levelLoad`, a shot that takes one, or a query that
// lists a player's shot.
#[test]
fn a_swap_lists_its_npcs_and_emitters_as_a_loading_screen_does() {
    let mut loaded = Hold::loaded(reinforced_level(), ModSet::default());
    let pack = loaded.npcs("pack");
    assert_eq!(pack.len(), 6);
    let told = answered(&loaded.app);
    assert_eq!(told, ["glow 0", "glow 1", "glow 2"]);
    loaded.play(1);

    let mut hold = Hold::before(reinforced_level(), ModSet::default());
    hold.swap(1);
    // Two shots leave their slots in the order that would hand them out backward.
    let gone = [carried_shot(&hold), carried_shot(&hold)];
    let flying = carried_shot(&hold);
    hold.play(1);
    for shot in gone {
        let ctx = script_ctx(&hold.app);
        ctx.registry.borrow_mut().despawn(shot).unwrap();
    }
    hold.play(1);
    hold.finish(0);
    assert_eq!(hold.npcs("pack"), pack);
    assert_eq!(answered(&hold.app), told);
    let ctx = script_ctx(&hold.app);
    assert!(ctx.registry.borrow().exists(flying));
}

// Production change this catches: a joining peer sent an emitter as frames drew
// it before the host registered it.
#[test]
fn what_a_peer_is_sent_of_an_emitter_is_what_the_map_placed() {
    let script = data_script(serde_json::json!([]));
    let rate = LAMP_RATE.to_string();
    let world = crowd_past_the_door(&script, |world| {
        let keys = [("mark", "near lamp"), ("initial_rate_scale", rate.as_str())];
        world.map_entities.push(placement(LAMP, 62.0, &[], &keys));
    });
    let mut hold = Hold::before(world, ModSet::default());
    hold.swap(1);
    let lamp = marked(&hold, "near lamp");
    let ctx = script_ctx(&hold.app);
    {
        let mut registry = ctx.registry.borrow_mut();
        let mut drawn = registry
            .get_component::<BillboardEmitterComponent>(lamp)
            .unwrap()
            .clone();
        drawn.rate_scale = 77.0;
        registry.set_component(lamp, drawn).unwrap();
    }
    hold.finish(1);
    let kept = ctx.presentation_overrides.borrow();
    let PresentationComponent::Emitter(placed) =
        &kept.records[&(lamp, ComponentKind::BillboardEmitter)].component
    else {
        panic!("an emitter");
    };
    assert_eq!(placed.rate_scale, LAMP_RATE);
}
