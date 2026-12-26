// A knockdown against everything around it: script switches, death and
// revival, a save, dormancy and the aggro gate.
// See: context/lib/entity_model.md §7c

use super::*;
use postretro_sim::npc_tiers::NpcTier;

/// Ticks a dormant enemy may wait for its next decide: 2 s.
const DORMANT_DECIDE: usize = 120;

/// A hit's effects, run in this order.
fn on_hit(effects: Vec<serde_json::Value>) -> Vec<ImpactEventDescriptor> {
    vec![policy("hit", "champion", effects)]
}

fn when_killed(effects: Vec<serde_json::Value>) -> serde_json::Value {
    serde_json::json!({
        "when": {
            "op": "le",
            "a": { "op": "input", "name": "@impact.healthAfter" },
            "b": { "op": "const", "value": 0.0 },
        },
        "do": effects,
    })
}

fn set_health(value: f32) -> serde_json::Value {
    on_target(
        "setHealth",
        serde_json::json!({ "value": { "op": "const", "value": value } }),
    )
}

/// An enemy seated under `held`, whose hits run `policies`.
fn seated(policies: Vec<ImpactEventDescriptor>) -> (Fight, EntityId) {
    let (mut fight, enemy) = engaged(&recipe_on("held"), policies);
    fight.bind_life_states(enemy);
    fight.mark("held");
    fight.run_to(enemy, SIT, 120);
    (fight, enemy)
}

#[test]
fn script_switches_leave_a_knockdown_alone() {
    const AT: usize = 8;
    let hurt = serde_json::json!({ "state": HURT });
    let run = |scripted: bool| {
        let effects = if scripted {
            vec![play_anim(HURT)]
        } else {
            vec![]
        };
        let mut policies = on_hit(effects);
        policies.push(poise());
        let (mut fight, enemy) = engaged(&recipe(), policies);
        let log = fight.run_with(enemy, WHOLE, |fight, tick| {
            let down = fight.brain(enemy).is_staggered();
            if tick == AT {
                fight.shoot(enemy, Gun::of(65.0));
            } else if down && tick % 3 == 0 {
                fight.shoot(enemy, Gun::of(1.0));
            }
            if scripted && down {
                fight.script("setAnimationState", hurt.clone());
            }
        });
        (log, fight.health_of(enemy))
    };
    let (alone, health) = run(false);
    let (scripted, scripted_health) = run(true);
    assert_eq!(health, scripted_health, "fixture: the same hits land");
    assert!(health < 900.0, "fixture: many of them: {health}");
    let fell = fell_at(&alone);
    assert_eq!(fell_at(&scripted), fell);
    // The hit that breaks it still flinches, until the entry.
    assert!(scripted[AT..fell].iter().all(|seen| seen.drawn == HURT));
    let up = alone.iter().rposition(Seen::down).unwrap() + 1;
    assert_eq!(route(&alone[fell..=up]), [FALL, SIT, RISE, ENGAGE]);
    assert_eq!(scripted[fell..up], alone[fell..up]);
    assert_eq!(scripted[up].path, ENGAGE, "up on the same tick");
}

// Its brain has stopped at zero health, in a body life state and with a
// despawn queued, so the script owns the mesh again.
#[test]
fn a_script_draws_a_staggered_body_whose_brain_has_stopped() {
    // The killing hit's death clip.
    let (mut fight, enemy) = seated(on_hit(vec![when_killed(vec![play_anim(DEATH)])]));
    fight.shoot(enemy, Gun::of(5000.0));
    let log = fight.run(enemy, 30);
    assert_eq!(draws(&log), [(DEATH, 30)], "the killing hit");

    // A level script on a body that is down.
    let (mut fight, enemy) = seated(vec![]);
    assert!(fight.reg().enter_npc_life_state(enemy, "down"));
    fight.script("setAnimationState", serde_json::json!({ "state": DEATH }));
    let log = fight.run(enemy, 30);
    assert_eq!(draws(&log), [(DEATH, 30)], "a body life state");

    // One policy on a hit that leaves it health: the clip draws only after the
    // effect that stops the brain.
    let down = on_target("setLifeState", serde_json::json!({ "state": "down" }));
    let despawn = on_target("despawn", serde_json::json!({ "afterMs": 1000.0 }));
    for (label, stop) in [("setLifeState", down), ("despawn", despawn)] {
        for (order, effects, expected) in [
            (
                "stopped, then played",
                vec![stop.clone(), play_anim(DEATH)],
                DEATH,
            ),
            (
                "played, then stopped",
                vec![play_anim(DEATH), stop],
                SIT_CLIP,
            ),
        ] {
            let (mut fight, enemy) = seated(on_hit(effects));
            fight.shoot(enemy, Gun::of(5.0));
            let log = fight.run(enemy, 30);
            assert_eq!(fight.health_of(enemy), 995.0, "fixture: it lives");
            assert_eq!(draws(&log), [(expected, 30)], "{label}: {order}");
        }
    }
}

// Healed on the killing hit it is staggered still, so a clip played after the
// heal is ignored, and one played before it goes with the body it was drawn on.
#[test]
fn a_seated_enemy_healed_on_the_killing_hit_stays_seated() {
    for effects in [
        vec![set_health(500.0), play_anim(HURT)],
        vec![play_anim(HURT), set_health(500.0)],
    ] {
        let label = format!("{effects:?}");
        let (mut fight, enemy) = seated(on_hit(vec![when_killed(effects)]));
        fight.shoot(enemy, Gun::of(5000.0));
        fight.run(enemy, 1);
        assert_eq!(fight.health_of(enemy), 500.0, "fixture: healed");
        let log = fight.run(enemy, 60);
        assert_eq!(route(&log), [SIT], "{label}");
        assert_eq!(draws(&log), [(SIT_CLIP, 60)], "{label}");
        assert!(log.iter().all(|seen| !seen.flinching), "{label}");
    }
}

#[test]
fn markers_across_death_and_revival() {
    // The hit that takes it to zero health applies no marker, so a revival a
    // moment later stands it up.
    let (mut fight, enemy) = engaged(&recipe_on("broken"), on_hit(vec![apply_broken()]));
    fight.bind_life_states(enemy);
    fight.shoot(enemy, Gun::of(5000.0));
    fight.run(enemy, 1);
    assert_eq!(fight.health_of(enemy), 0.0, "fixture: it died");
    assert!(!fight.has(enemy, BROKEN), "a body takes no marker");
    crate::impact_effects::set_health(&mut fight.reg(), enemy, 500.0, None);
    let log = fight.run(enemy, 60);
    assert_eq!(fight.health_of(enemy), 500.0, "fixture: it is back");
    assert!(log.iter().all(|seen| !seen.down()), "{:?}", paths(&log));

    // A settled death clears one applied before it.
    let (mut fight, enemy) = engaged(&recipe_on("held"), vec![]);
    fight.mark("held");
    fight.shoot(enemy, Gun::of(5000.0));
    fight.run(enemy, 2);
    assert_eq!(fight.health_of(enemy), 0.0, "fixture: it died");
    assert!(!fight.has(enemy, HELD), "the death settled");

    // Revived from `down`, it is knocked down by a marker still live, and by
    // none that ran out meanwhile.
    for (marker, falls) in [("held", true), ("broken", false)] {
        let (mut fight, enemy) = engaged(&recipe_on(marker), vec![]);
        fight.bind_life_states(enemy);
        fight.mark(marker);
        assert!(fight.reg().enter_npc_life_state(enemy, "down"));
        let log = fight.run(enemy, 150);
        assert!(
            log.iter().all(|seen| !seen.down()),
            "a body decides nothing"
        );
        assert!(fight.reg().enter_npc_life_state(enemy, "living"));
        let log = fight.run(enemy, 8);
        assert_eq!(
            log.last().unwrap().path == FALL,
            falls,
            "{marker}: {:?}",
            paths(&log)
        );
    }

    // Healed on the killing hit, with a marker applied before it: whichever
    // part of a decide interval the hit lands on.
    for offset in 0..4 {
        let (mut fight, enemy) = engaged(
            &recipe_on("held"),
            on_hit(vec![when_killed(vec![set_health(500.0)])]),
        );
        fight.run(enemy, offset);
        fight.mark("held");
        fight.shoot(enemy, Gun::of(5000.0));
        let log = fight.run(enemy, 8);
        assert_eq!(fight.health_of(enemy), 500.0, "fixture: healed");
        assert!(fight.has(enemy, HELD), "the marker outlives the hit");
        assert_eq!(log.last().unwrap().path, FALL, "offset {offset}");
    }
}

#[test]
fn a_restored_knockdown_gets_up_through_its_rise() {
    let rise_onward = |saved: bool| {
        let (mut fight, enemy) = engaged(&recipe(), vec![]);
        fight.mark("broken");
        fight.run_to(enemy, SIT, 120);
        fight.run(enemy, 5);
        // The target steps aside, so a turn toward it would show.
        let (pawn, center) = (fight.pawn, fight.position_of(enemy));
        fight.place(pawn, center + Vec3::new(4.0, 0.4, 4.0));
        if saved {
            fight.save_and_restore(enemy);
            assert_eq!(fight.brain(enemy).active_path_names().len(), 2);
        }
        let yaw = fight.yaw_of(enemy);
        let mut log = Vec::new();
        while log.last().is_none_or(|seen: &Seen| seen.path != ENGAGE) {
            assert!(log.len() < WHOLE, "it never got up: {:?}", paths(&log));
            log.extend(fight.run(enemy, 1));
            if log.last().unwrap().down() {
                assert_eq!(fight.yaw_of(enemy), yaw, "saved {saved}: it turned");
            }
        }
        // A restored one may rise on its first tick.
        assert!(
            [SIT, RISE, ENGAGE].ends_with(&route(&log)) && route(&log).len() > 1,
            "saved {saved}: {:?}",
            paths(&log)
        );
        assert_down_is_harmless(&log, "getting up");
        let seated = log.iter().take_while(|seen| seen.path == SIT).count();
        log.extend(fight.run(enemy, 90));
        assert!(
            log.iter().any(|seen| seen.attacked),
            "saved {saved}: it re-engages"
        );
        (seated, log.into_iter().skip(seated).collect::<Vec<_>>())
    };
    let (unsaved_seat, unsaved) = rise_onward(false);
    let (restored_seat, restored) = rise_onward(true);
    assert!(
        restored_seat <= 4 && restored_seat < unsaved_seat,
        "the marker is not saved: {restored_seat} against {unsaved_seat}"
    );
    // A load may shift which ticks decide, and so when the rise is read as over
    // by less than a decide. What it draws may not differ.
    let rise = |log: &[Seen]| paths(log)[0].1;
    let (longer, shorter) = (
        rise(&restored).max(rise(&unsaved)),
        rise(&restored).min(rise(&unsaved)),
    );
    assert!(longer - shorter < 4, "{longer} against {shorter}");
    assert_eq!(restored[..shorter], unsaved[..shorter], "the same rise");
}

#[test]
fn a_marker_with_no_duration_holds_until_cleared() {
    const LONG: usize = 900;
    // Dormant, where no player perceives it.
    let mut fight = Fight::new(vec![]);
    let dormant = fight.spawn(UNSEEN_CELL, &recipe_on("held"));
    fight.run(dormant, 300);
    assert_eq!(fight.tier(dormant), Some(NpcTier::Dormant), "fixture");
    fight.mark("held");
    let fell = fell_at(&fight.run(dormant, DORMANT_DECIDE + 1));
    assert!(fell <= DORMANT_DECIDE, "down within 2 s: {fell}");
    let log = fight.run(dormant, LONG);
    assert_eq!(*route(&log).last().unwrap(), SIT);
    assert!(log.iter().all(Seen::down), "{:?}", paths(&log));
    fight.clear("held");
    let log = fight.run(dormant, LONG);
    assert_eq!(*route(&log).last().unwrap(), IDLE, "{:?}", paths(&log));

    // Perceived, with and without a target.
    for covered in [false, true] {
        let mut fight = Fight::new(vec![]);
        fight.cover(covered);
        let enemy = fight.spawn(ENEMY_CELL, &recipe_on("held"));
        fight.run(enemy, SETTLE);
        fight.mark("held");
        fight.run_to(enemy, SIT, 120);
        let log = fight.run(enemy, LONG);
        assert_eq!(route(&log), [SIT], "covered {covered}: {:?}", paths(&log));
        assert_eq!(log[0].target.is_none(), covered, "fixture");
        fight.clear("held");
        let log = fight.run(enemy, 120);
        let end = if covered { IDLE } else { ENGAGE };
        assert_eq!(route(&log)[..2], [SIT, RISE], "covered {covered}");
        assert_eq!(*route(&log).last().unwrap(), end, "covered {covered}");
    }

    // Behind a closed gate, until the gate opens.
    let (mut fight, enemy) = engaged(&recipe_on("held"), vec![]);
    fight.script("updateNpcState", serde_json::json!({ "aggro": false }));
    fight.run(enemy, 8);
    fight.mark("held");
    let log = fight.run(enemy, 300);
    assert_eq!(route(&log), [IDLE], "the gate is closed: {:?}", paths(&log));
    fight.script("updateNpcState", serde_json::json!({ "aggro": true }));
    let log = fight.run(enemy, 8);
    assert!(fell_at(&log) <= 4, "down once it opens: {:?}", paths(&log));
}

// Closing the gate stands a staggered enemy down at once, and one opened with
// the marker still live knocks it down from its first stage again.
#[test]
fn a_gate_closed_mid_knockdown_ends_it_and_opened_starts_it_afresh() {
    let (mut fight, enemy) = seated(vec![]);
    fight.script("updateNpcState", serde_json::json!({ "aggro": false }));
    let log = fight.run(enemy, 60);
    assert_eq!(route(&log), [IDLE], "at once: {:?}", paths(&log));
    assert!(log.iter().all(|seen| seen.target.is_none()));
    assert!(fight.has(enemy, HELD), "fixture: the marker is live");
    fight.script("updateNpcState", serde_json::json!({ "aggro": true }));
    let log = fight.run(enemy, 90);
    let fell = fell_at(&log);
    assert!(fell <= 4, "{:?}", paths(&log));
    assert_eq!(route(&log[fell..]), [FALL, SIT]);
    assert!(log[fell].clip_time < 0.02, "from its start");

    // Closed and opened between two of its runs, too.
    let (mut fight, enemy) = seated(vec![]);
    for aggro in [false, true] {
        fight.script("updateNpcState", serde_json::json!({ "aggro": aggro }));
    }
    let log = fight.run(enemy, 60);
    let fell = log
        .iter()
        .position(|seen| seen.path == FALL)
        .unwrap_or_else(|| panic!("no fresh fall: {:?}", paths(&log)));
    assert!(fell <= 4, "{:?}", paths(&log));
}

// A dormant enemy decides once in four of its intervals, and this marker lasts
// one: applied at each of the four, it lands from one and does nothing from the
// others.
#[test]
fn a_marker_that_ends_before_the_decide_does_nothing() {
    let interval = BRIEF_MS * 60 / 1000;
    let mut landed = 0;
    for phase in 0..4 {
        let mut fight = Fight::new(vec![]);
        let enemy = fight.spawn(UNSEEN_CELL, &recipe_on("brief"));
        fight.run(enemy, 300 + phase * interval);
        assert_eq!(fight.tier(enemy), Some(NpcTier::Dormant), "fixture");
        fight.mark("brief");
        let log = fight.run(enemy, 2 * DORMANT_DECIDE);
        if log.iter().any(Seen::down) {
            landed += 1;
        } else {
            assert_eq!(draws(&log), [(IDLE, log.len())], "phase {phase}");
        }
    }
    assert_eq!(landed, 1);
}
