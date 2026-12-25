// What a staggered enemy keeps and where it looks: its target through cover,
// its heading while the target walks around it, and where the recipe leaves an
// enemy whose target is gone.
// See: context/lib/entity_model.md §7c

use super::*;
use postretro_foundation::{BRAIN_TARGET_DIED_INPUT, FacingPolicy, MotionVerb};
use postretro_sim::npc_tiers::NpcTier;

/// Longer than the 2 s awareness drain, several times over.
const COVERED: usize = 600;

fn activity<'a>(
    graph: &'a mut BehaviorGraphDescriptor,
    name: &str,
) -> &'a mut BehaviorActivityDescriptor {
    graph.envelope.activities.get_mut(name).unwrap()
}

/// `recipe_on("held")` with the knockdown inside `engage`, which offers its
/// attack around it.
fn nested_recipe() -> BehaviorGraphDescriptor {
    let mut graph = recipe_on("held");
    graph.envelope.transitions.remove("*");
    graph.envelope.transitions.remove("knockdown");
    let down = graph.envelope.activities.remove("knockdown").unwrap();
    let mut engage = act("aim", Some(untimed(BLAST)));
    engage.layers.insert(
        "combat".to_string(),
        nested(
            "stand",
            vec![("stand", act("aim", None)), ("knockdown", down)],
            vec![
                ("*", vec![edge("knockdown", has_status("held"))]),
                (
                    "knockdown",
                    vec![edge("stand", and(not(has_status("held")), guard_done()))],
                ),
            ],
        ),
    );
    graph.envelope.activities.insert(ENGAGE.to_string(), engage);
    graph
}

#[test]
fn cover_does_not_end_a_knockdown() {
    let run = |staggered: bool| {
        let mut graph = recipe_on("held");
        graph
            .envelope
            .transitions
            .get_mut("*")
            .unwrap()
            .insert(0, edge(IDLE, not(brain_input(BRAIN_HAS_TARGET_INPUT))));
        activity(&mut graph, "knockdown").staggered = staggered;
        let (mut fight, enemy) = engaged(&graph, vec![]);
        fight.mark("held");
        fight.run_to(enemy, SIT, 120);
        fight.cover(true);
        let log = fight.run(enemy, COVERED);
        (fight, enemy, log)
    };
    let (mut fight, enemy, log) = run(true);
    assert_eq!(route(&log), [SIT], "{:?}", paths(&log));
    assert!(log.iter().all(|seen| seen.target == Some(fight.pawn)));
    // And back into the fight once it is up.
    fight.clear("held");
    fight.cover(false);
    let log = fight.run(enemy, 120);
    assert_eq!(route(&log), [SIT, RISE, ENGAGE], "{:?}", paths(&log));

    // The same graph without `staggered`: its row for a lost target wins.
    let (_, _, log) = run(false);
    assert_eq!(route(&log)[..2], [SIT, IDLE], "{:?}", paths(&log));
}

/// The yaws of an enemy on `graph`, seated, while the target it keeps walks
/// once around it.
fn circled(graph: &BehaviorGraphDescriptor) -> Vec<f32> {
    let (mut fight, enemy) = engaged(graph, vec![]);
    fight.mark("held");
    while !fight.run(enemy, 1)[0]
        .path
        .ends_with("knockdown/stages/sit")
    {}
    let center = fight.position_of(enemy);
    let pawn = fight.pawn;
    let mut yaws = vec![fight.yaw_of(enemy)];
    let log = fight.run_with(enemy, 240, |fight, tick| {
        let angle = (tick as f32 / 240.0) * std::f32::consts::TAU;
        let spot = center + Vec3::new(4.0 * angle.cos(), 0.4, 4.0 * angle.sin());
        fight.place(pawn, spot);
        yaws.push(fight.yaw_of(enemy));
    });
    assert!(
        log.iter().all(|seen| seen.target == Some(pawn)),
        "fixture: it keeps its target"
    );
    assert!(
        log.iter()
            .all(|seen| seen.path.ends_with("knockdown/stages/sit"))
    );
    yaws
}

#[test]
fn a_staggered_enemy_holds_its_facing() {
    let holds = |label: &str, graph: &BehaviorGraphDescriptor| {
        let yaws = circled(graph);
        assert!(
            yaws.iter().all(|yaw| *yaw == yaws[0]),
            "{label}: {:?}",
            yaws.iter().find(|yaw| **yaw != yaws[0])
        );
    };
    let turns = |label: &str, graph: &BehaviorGraphDescriptor| {
        let yaws = circled(graph);
        let farthest = yaws
            .iter()
            .map(|yaw| (yaw - yaws[0]).abs())
            .fold(0.0, f32::max);
        assert!(farthest > 1.0, "{label}: turned {farthest} rad at most");
    };
    holds("at the root", &recipe_on("held"));
    holds("inside an engaging activity", &nested_recipe());

    // An activity around it that faces the target decides nothing.
    let mut outer = nested_recipe();
    activity(&mut outer, ENGAGE).facing = Some(FacingPolicy::Target);
    holds("an outer `target`", &outer);

    // Its own does, at either place, and so does one stage's.
    let mut own = recipe_on("held");
    activity(&mut own, "knockdown").facing = Some(FacingPolicy::Target);
    turns("its own `target`", &own);
    let stage = |graph: &mut BehaviorGraphDescriptor, facing| {
        let knockdown = activity(graph, "knockdown");
        let Some(BehaviorLayerDescriptor::Graph(stages)) = knockdown.layers.get_mut("stages")
        else {
            panic!("fixture: the stages");
        };
        stages.activities.get_mut("sit").unwrap().facing = Some(facing);
    };
    let mut inner = recipe_on("held");
    stage(&mut inner, FacingPolicy::Target);
    turns("a stage's `target`", &inner);
    stage(&mut own, FacingPolicy::Travel);
    holds("a stage's `travel` inside its own `target`", &own);

    // The rule is the declaration's: the same nesting without it keeps aiming.
    let mut plain = nested_recipe();
    let Some(BehaviorLayerDescriptor::Graph(combat)) =
        activity(&mut plain, ENGAGE).layers.get_mut("combat")
    else {
        panic!("fixture: the combat layer");
    };
    combat.activities.get_mut("knockdown").unwrap().staggered = false;
    turns("without `staggered`", &plain);
}

// Walking one way while it watches the target: it may turn toward its travel
// for the entry tick, and is at rest after it.
#[test]
fn a_moving_enemy_turns_toward_its_travel_for_the_entry_tick_only() {
    let mut graph = recipe_on("held");
    let engage = activity(&mut graph, ENGAGE);
    engage.motion = Some(MotionVerb::MoveToAnchor);
    engage.facing = Some(FacingPolicy::Target);
    let mut fight = Fight::new(vec![]);
    let enemy = fight.spawn(ENEMY_CELL, &graph);
    fight.edit_brain(enemy, |brain| brain.home_anchor += Vec3::Z * 25.0);
    fight.run(enemy, SETTLE);
    let before = fight.position_of(enemy);
    fight.run(enemy, 1);
    let step = fight.position_of(enemy) - before;
    assert!(step.z > 0.01, "fixture: it walks: {step}");

    fight.mark("held");
    let mut yaws = vec![fight.yaw_of(enemy)];
    let mut log = Vec::new();
    for _ in 0..60 {
        log.extend(fight.run(enemy, 1));
        yaws.push(fight.yaw_of(enemy));
    }
    let fell = fell_at(&log);
    // `yaws[tick + 1]` is the heading `log[tick]` left.
    let entry = yaws[fell + 1] - yaws[fell];
    assert!(
        entry.abs() <= crate::facing::FACING_TURN_RATE * DT + 1.0e-4,
        "one tick's turn: {entry}"
    );
    assert!(
        yaws[fell + 1..].iter().all(|yaw| *yaw == yaws[fell + 1]),
        "then it holds: {yaws:?}"
    );
}

// Thrown while it turned to a target walking past: it turns back to the yaw it
// had when the launch began, and never on to the target.
#[test]
fn an_enemy_in_flight_turns_to_the_yaw_its_launch_began_with() {
    let mut graph = recipe_on("held");
    activity(&mut graph, ENGAGE).facing = Some(FacingPolicy::Target);
    let (mut fight, enemy) = engaged(&graph, vec![]);
    let launched_at = fight.yaw_of(enemy);
    fight.shoot(
        enemy,
        Gun {
            knockback: Some(KnockbackDescriptor {
                speed: 14.0,
                upward_bias: 1.0,
            }),
            ..Gun::of(5.0)
        },
    );
    fight.run(enemy, 1);
    let (pawn, center) = (fight.pawn, fight.position_of(enemy));
    fight.place(pawn, center + Vec3::new(0.0, 0.4, 8.0));
    fight.run(enemy, 10);
    let turned = fight.yaw_of(enemy);
    assert!(
        (turned - launched_at).abs() > 0.3,
        "fixture: it turned to the target in the air: {turned}"
    );
    fight.mark("held");
    let mut away = (turned - launched_at).abs();
    for tick in 0..120 {
        let seen = fight.run(enemy, 1).remove(0);
        let now = (fight.yaw_of(enemy) - launched_at).abs();
        if seen.down() {
            assert!(now <= away + 1.0e-4, "tick {tick}: {now} from {away}");
        }
        away = now;
    }
    assert!(away < 1.0e-3, "it holds the launch's yaw: {away} off");
}

#[test]
fn a_knockdown_without_a_target_ends_in_idle() {
    let whole = [FALL, SIT, RISE, ENGAGE, IDLE];
    // A player it cannot see perceives its room: it runs at the full rate and
    // never had a target.
    let mut fight = Fight::new(vec![]);
    fight.cover(true);
    let enemy = fight.spawn(ENEMY_CELL, &recipe());
    fight.run(enemy, SETTLE);
    assert_eq!(fight.tier(enemy), Some(NpcTier::Idle), "fixture: perceived");
    fight.mark("broken");
    let log = fight.run(enemy, 2 * WHOLE);
    assert!(log.iter().all(|seen| seen.target.is_none()));
    assert_eq!(route(&log)[0], IDLE);
    assert_eq!(route(&log)[1..], whole, "never had one: {:?}", paths(&log));
    assert_down_is_harmless(&log, "never had one");

    // Its target disconnects while it is down, and the player still there is
    // out of its sight.
    let mut fight = Fight::new(vec![]);
    fight.cover(true);
    let enemy = fight.spawn(ENEMY_CELL, &recipe());
    let guest = fight.join(5);
    let log = fight.run(enemy, SETTLE);
    assert_eq!(log.last().unwrap().target, Some(guest), "fixture");
    fight.mark("broken");
    let mut log = fight.run_to(enemy, SIT, 120);
    assert_eq!(log.last().unwrap().target, Some(guest), "kept while down");
    fight.reg().despawn(guest).unwrap();
    let after = fight.run(enemy, 2 * WHOLE);
    assert!(
        after.iter().all(|seen| seen.target.is_none()),
        "lost at once"
    );
    log.extend(after);
    assert_eq!(route(&log)[1..], whole, "disconnected: {:?}", paths(&log));
    assert_down_is_harmless(&log, "disconnected");
}

// A dead target is still its target, so a graph can read `targetDied` from a
// knockdown on the decide it could from an engaging activity.
#[test]
fn a_target_that_dies_is_read_as_in_an_engaging_activity() {
    let died = |down: bool| {
        let mut graph = recipe_on("held");
        for from in [ENGAGE, "knockdown"] {
            graph
                .envelope
                .transitions
                .get_mut(from)
                .unwrap()
                .push(edge("gloat", brain_input(BRAIN_TARGET_DIED_INPUT)));
        }
        graph
            .envelope
            .activities
            .insert("gloat".to_string(), act("idle", None));
        // The marker would else put it straight back down.
        graph.envelope.transitions.remove("*");
        graph
            .envelope
            .transitions
            .get_mut(ENGAGE)
            .unwrap()
            .push(edge("knockdown", has_status("held")));
        let (mut fight, enemy) = engaged(&graph, vec![]);
        if down {
            fight.mark("held");
        }
        let log = fight.run(enemy, 80);
        assert_eq!(log.last().unwrap().down(), down, "fixture");
        let pawn = fight.pawn;
        set_hp(&mut fight.reg(), pawn, 0.0);
        let log = fight.run(enemy, 8);
        (
            log.iter().position(|seen| seen.path == "gloat"),
            log.iter().map(|seen| seen.target).collect::<Vec<_>>(),
        )
    };
    let engaging = died(false);
    assert!(engaging.0.is_some_and(|tick| tick < 4), "{engaging:?}");
    assert_eq!(died(true), engaging);
}
