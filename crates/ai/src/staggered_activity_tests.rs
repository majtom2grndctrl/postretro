// A staggered activity at the shipped tick: hits, level scripts and guards put
// the recipe's enemy down, and what it does until it gets up. Entries that cut
// an attack short are in `stagger_entry_tests.rs`.
// See: context/lib/entity_model.md §7c

use super::*;

#[path = "staggered_activity_test_fixtures.rs"]
mod fight;

#[path = "staggered_recipe_fixtures.rs"]
mod recipe;

#[path = "staggered_attack_tests.rs"]
mod attacks;

#[path = "staggered_lifecycle_tests.rs"]
mod lifecycle;

#[path = "staggered_target_tests.rs"]
mod target;

#[path = "staggered_script_tests.rs"]
mod script;

use fight::*;
use postretro_foundation::{
    BRAIN_DAMAGE_IN_ACTIVITY_INPUT, BRAIN_HEALTH_INPUT, KnockbackDescriptor,
};
use recipe::*;

/// Ticks within which a fresh enemy has noticed the pawn and attacked it.
const SETTLE: usize = 120;
/// The whole recipe knockdown, with room: the marker's 2 s, then the rise.
const WHOLE: usize = 260;

fn number(value: f32) -> IrNode {
    IrNode::Const {
        value: IrValue::Number(value),
    }
}

fn damage_at_least(points: f32) -> IrNode {
    IrNode::Ge {
        a: Box::new(brain_input(BRAIN_DAMAGE_IN_ACTIVITY_INPUT)),
        b: Box::new(number(points)),
    }
}

/// An enemy on `graph` that has engaged the pawn, under `policies`.
fn engaged(
    graph: &BehaviorGraphDescriptor,
    policies: Vec<ImpactEventDescriptor>,
) -> (Fight, EntityId) {
    engaged_in(Fight::new(policies), graph)
}

/// [`engaged`], in a fight already set up.
fn engaged_in(mut fight: Fight, graph: &BehaviorGraphDescriptor) -> (Fight, EntityId) {
    let enemy = fight.spawn(ENEMY_CELL, graph);
    let log = fight.run(enemy, SETTLE);
    let last = log.last().unwrap();
    assert!(last.path.starts_with(ENGAGE), "fixture: {:?}", paths(&log));
    assert_eq!(last.target, Some(fight.pawn), "fixture");
    assert!(log.iter().any(|seen| seen.attacked), "fixture: it attacks");
    (fight, enemy)
}

/// The recipe end to end, from the engaged enemy `start` gives: two hits short
/// of the limit build the total, the third breaks it, and hits on the enemy
/// while it is down cost it health and nothing else.
fn assert_poise_fight(label: &str, start: impl Fn() -> (Fight, EntityId)) {
    let hits_down = |hits: &'static [usize]| {
        let (mut fight, enemy) = start();
        for total in [25.0, 50.0] {
            fight.shoot(enemy, Gun::of(25.0));
            fight.run(enemy, 1);
            assert_eq!(fight.poise_of(enemy), total, "{label}");
            assert!(!fight.has(enemy, BROKEN), "{label}");
        }
        fight.shoot(enemy, Gun::of(25.0));
        let log = fight.run_with(enemy, WHOLE, |fight, tick| {
            if hits.contains(&tick) {
                fight.shoot(enemy, Gun::of(25.0));
            }
        });
        let poise = fight.poise_of(enemy);
        (log, fight.health_of(enemy), poise)
    };
    let (alone, health, poise) = hits_down(&[]);
    assert_eq!((health, poise), (925.0, 0.0), "{label}");
    assert_eq!(
        route(&alone),
        [ENGAGE, FALL, SIT, RISE, ENGAGE],
        "{label}: {:?}",
        paths(&alone)
    );
    assert_down_is_harmless(&alone, label);
    assert!(alone.iter().all(|seen| !seen.flinching), "{label}");
    let up = alone.iter().rposition(Seen::down).unwrap();
    assert!(
        alone[up..].iter().any(|seen| seen.attacked),
        "{label}: it attacks once up"
    );

    // While it falls, sits, and sits again, all while the marker lives.
    let (beaten, health, poise) = hits_down(&[10, 40, 60, 90, 110]);
    assert_eq!(
        health,
        925.0 - 5.0 * 25.0,
        "{label}: every hit lands in full"
    );
    assert_eq!(poise, 0.0, "{label}: and adds nothing to the total");
    assert_eq!(beaten, alone, "{label}: nor to the knockdown");
}

#[test]
fn the_poise_recipe_puts_the_enemy_down_once_and_it_re_engages() {
    assert_poise_fight("fixture", || engaged(&recipe(), vec![poise()]));
}

#[test]
fn every_route_into_a_staggered_activity_behaves_the_same() {
    /// The tick the enemy is brought down ahead of.
    const AT: usize = 8;
    // Stages on their own clocks, so a route with no marker plays them all.
    let graph = |route: &str| {
        let mut down = knockdown("broken");
        down.layers.insert(
            "stages".to_string(),
            nested(
                "fall",
                vec![
                    ("fall", act(FALL_CLIP, None)),
                    ("sit", act(SIT_CLIP, None)),
                    ("rise", act(RISE_CLIP, None)),
                ],
                vec![
                    ("fall", vec![edge("sit", guard_done())]),
                    ("sit", vec![edge("rise", after_ms(700.0))]),
                ],
            ),
        );
        let engage = act("aim", Some(untimed(BLAST)));
        let mut blast = contact_attack(BLAST_COOLDOWN_MS);
        blast.max_range = Some(50.0);
        let mut out = vec![edge(IDLE, not(brain_input(BRAIN_HAS_TARGET_INPUT)))];
        let mut wildcard = vec![];
        match route {
            // A stance's `breakOn`, as lowering writes it: first of its rows.
            "breakOn" => out.insert(0, edge("knockdown", damage_at_least(60.0))),
            "health guard" => out.push(edge(
                "knockdown",
                IrNode::Le {
                    a: Box::new(brain_input(BRAIN_HEALTH_INPUT)),
                    b: Box::new(number(950.0)),
                },
            )),
            _ => wildcard.push(edge("knockdown", has_status("broken"))),
        }
        clip_graph(
            IDLE,
            vec![
                (IDLE, act("idle", None)),
                (ENGAGE, engage),
                ("knockdown", down),
            ],
            vec![
                ("*", wildcard),
                (
                    IDLE,
                    vec![edge(ENGAGE, brain_input(BRAIN_HAS_TARGET_INPUT))],
                ),
                (ENGAGE, out),
                ("knockdown", vec![edge(ENGAGE, after_ms(2600.0))]),
            ],
            vec![(BLAST, blast)],
        )
    };
    let down = |route: &str| {
        let (mut fight, enemy) = engaged(&graph(route), vec![poise()]);
        let log = fight.run_with(enemy, 200, |fight, tick| {
            if tick == AT {
                match route {
                    "level script" => fight.mark("broken"),
                    _ => fight.shoot(enemy, Gun::of(65.0)),
                }
            }
        });
        let fell = fell_at(&log);
        assert!((AT..AT + 6).contains(&fell), "{route}: fell on {fell}");
        assert!(log[AT..fell].iter().all(|seen| seen.path == ENGAGE));
        let log: Vec<Seen> = log.into_iter().skip(fell).take_while(Seen::down).collect();
        assert_down_is_harmless(&log, route);
        log
    };
    let hit = down("hit");
    assert_eq!(route(&hit), [FALL, SIT, RISE], "{:?}", paths(&hit));
    assert_eq!(
        draws(&hit)
            .into_iter()
            .map(|(state, _)| state)
            .collect::<Vec<_>>(),
        [FALL_CLIP, SIT_CLIP, RISE_CLIP]
    );
    for route in ["level script", "breakOn", "health guard"] {
        assert_eq!(down(route), hit, "{route}");
    }
}

// The activity around the knockdown offers the attack, through its selector.
#[test]
fn an_attack_offered_around_a_knockdown_waits_for_its_end() {
    let (mut fight, enemy) = engaged(&nested_recipe(), vec![]);
    fight.mark("held");
    let log = fight.run(enemy, WHOLE);
    let fell = fell_at(&log);
    assert!(fell < 6, "{:?}", paths(&log));
    assert!(log[fell..].iter().all(Seen::down), "{:?}", paths(&log));
    assert_down_is_harmless(&log, "held down");

    fight.clear("held");
    let log = fight.run(enemy, 200);
    assert_down_is_harmless(&log, "getting up");
    let up = log.iter().rposition(Seen::down).unwrap();
    assert!(up < 100, "fixture: it gets up: {:?}", paths(&log));
    assert!(log[up..].iter().any(|seen| seen.attacked), "once it is up");
}

// One hit breaks poise and throws the enemy off the floor. It is down from the
// next decide on, in the air too; the airborne clip takes over after its usual
// delay, and the landing draws the stage the graph has reached, from its start.
#[test]
fn a_launching_break_gives_one_knockdown() {
    // Landing while it still falls, and once it sits.
    for (speed, stage, clip) in [(6.0, FALL, FALL_CLIP), (14.0, SIT, SIT_CLIP)] {
        let (mut fight, enemy) = engaged(&recipe(), vec![poise()]);
        fight.shoot(
            enemy,
            Gun {
                knockback: Some(KnockbackDescriptor {
                    speed,
                    upward_bias: 1.0,
                    direction: None,
                }),
                ..Gun::of(65.0)
            },
        );
        let log = fight.run(enemy, WHOLE);
        let label = format!("{speed} m/s: {:?} {:?}", paths(&log), draws(&log));
        assert_eq!(route(&log), [ENGAGE, FALL, SIT, RISE, ENGAGE], "{label}");
        assert_down_is_harmless(&log, &label);

        let drawn: Vec<&str> = draws(&log).into_iter().map(|(state, _)| state).collect();
        assert_eq!(drawn[..3], ["aim", FALL_CLIP, "jump_loop"], "{label}");
        let landed = log
            .iter()
            .rposition(|seen| seen.drawn == "jump_loop")
            .unwrap()
            + 1;
        assert_eq!(log[landed].path, stage, "{label}");
        assert_eq!(log[landed].drawn, clip, "{label}");
        let air = &log[fell_at(&log)..landed];
        assert!(air.iter().all(|seen| !seen.attacked), "{label}");
        if stage == FALL {
            // A one-shot is drawn from its first frame.
            assert!(log[landed].clip_time < 0.02, "{label}");
        }
    }
}

// The first pellet's marker is live for the rest of the same shot.
#[test]
fn pellets_of_one_shot_cause_one_knockdown() {
    let (mut fight, enemy) = engaged(&recipe(), vec![poise()]);
    fight.shoot(
        enemy,
        Gun {
            pellets: 8,
            ..Gun::of(65.0)
        },
    );
    let mut log = fight.run(enemy, 1);
    assert_eq!(fight.health_of(enemy), 1000.0 - 8.0 * 65.0);
    assert_eq!(fight.poise_of(enemy), 0.0, "only the first counted");
    assert!(fight.has(enemy, BROKEN));
    log.extend(fight.run(enemy, WHOLE));
    assert_eq!(route(&log), [ENGAGE, FALL, SIT, RISE, ENGAGE]);

    // Broken by a later pellet, the ones before it built the total.
    let (mut fight, enemy) = engaged(&recipe(), vec![poise()]);
    fight.shoot(
        enemy,
        Gun {
            pellets: 4,
            ..Gun::of(25.0)
        },
    );
    fight.run(enemy, 1);
    assert_eq!(fight.health_of(enemy), 900.0);
    assert_eq!(fight.poise_of(enemy), 0.0, "the fourth added nothing");
    assert!(fight.has(enemy, BROKEN));
}

#[test]
fn a_live_marker_does_not_restart_the_activity() {
    let run = |refreshed_at: Option<usize>| {
        let (mut fight, enemy) = engaged(&recipe(), vec![]);
        fight.mark("broken");
        fight.run_with(enemy, 100, |fight, tick| {
            if refreshed_at.is_some_and(|from| tick >= from) {
                fight.mark("broken");
            }
        })
    };
    let once = run(None);
    assert_eq!(route(&once), [ENGAGE, FALL, SIT], "{:?}", paths(&once));
    assert_eq!(run(Some(10)), once, "refreshed on every tick since");
}

#[test]
fn broken_while_rising_falls_again() {
    let (mut fight, enemy) = engaged(&recipe(), vec![]);
    fight.mark("broken");
    fight.run_to(enemy, RISE, WHOLE);
    fight.run(enemy, 10);
    fight.mark("broken");
    let log = fight.run(enemy, WHOLE);
    assert_eq!(
        route(&log),
        [RISE, FALL, SIT, RISE, ENGAGE],
        "{:?}",
        paths(&log)
    );
    assert_down_is_harmless(&log, "broken again");
}

// One hit runs a hurt clip and applies the marker. The clip may show until the
// next decide, and the entry draws over it. The marker waits for that decide, so
// neither order hides the clip.
#[test]
fn marker_and_play_anim_draw_the_activity() {
    let effects = [play_anim(HURT), apply_broken()];
    // Either order in one policy, and either order of two policies.
    let one = |a: usize, b: usize| {
        vec![policy(
            "hit",
            "champion",
            vec![effects[a].clone(), effects[b].clone()],
        )]
    };
    let two = |a: usize, b: usize| {
        vec![
            policy("first", "champion", vec![effects[a].clone()]),
            policy("second", "boss", vec![effects[b].clone()]),
        ]
    };
    for (label, policies) in [
        ("one policy, clip first", one(0, 1)),
        ("one policy, marker first", one(1, 0)),
        ("two policies, clip first", two(0, 1)),
        ("two policies, marker first", two(1, 0)),
    ] {
        // Whatever part of a decide interval the hit lands on.
        for offset in 0..4 {
            let label = format!("{label}, offset {offset}");
            let (mut fight, enemy) = engaged(&recipe(), policies.clone());
            fight.run(enemy, offset);
            fight.shoot(enemy, Gun::of(5.0));
            let log = fight.run(enemy, 40);
            let fell = fell_at(&log);
            assert!(fell <= 5, "{label}: fell on {fell}");
            assert_eq!(log[0].drawn, HURT, "{label}: the hit's own tick");
            assert!(
                log[..fell].iter().all(|seen| seen.drawn == HURT),
                "{label}: {:?}",
                draws(&log)
            );
            assert!(
                log[fell..]
                    .iter()
                    .all(|seen| seen.drawn == FALL_CLIP && !seen.flinching),
                "{label}: {:?}",
                draws(&log)
            );
            assert!(log[fell].clip_time < 0.02, "{label}: from its start");
        }
    }
}

// The engine holds no one down against the graph: each kind of authored row
// takes the enemy out on its next decide, the marker still live.
#[test]
fn authored_rows_outrank_a_stagger() {
    const OUT: &str = "out";
    let raised = || IrNode::Ge {
        a: Box::new(brain_input("@state.out")),
        b: Box::new(number(1.0)),
    };
    let graph = |kind: &str| {
        let mut graph = recipe_on("held");
        let envelope = &mut graph.envelope;
        envelope
            .activities
            .insert(OUT.to_string(), act("idle", None));
        let row = |when| edge(OUT, when);
        match kind {
            // Ahead of the marker's row, which would else win again at once.
            "wildcard" => envelope
                .transitions
                .get_mut("*")
                .unwrap()
                .insert(0, row(raised())),
            "own" => envelope
                .transitions
                .get_mut("knockdown")
                .unwrap()
                .push(row(damage_at_least(30.0))),
            _ => {
                // The knockdown inside `engage`, entered by a row in there and
                // left by a row of `engage` itself.
                envelope.transitions.remove("*");
                envelope.transitions.remove("knockdown");
                let down = envelope.activities.remove("knockdown").unwrap();
                let mut engage = act("aim", None);
                engage.layers.insert(
                    "combat".to_string(),
                    nested(
                        "stand",
                        vec![
                            ("stand", act("aim", Some(untimed(BLAST)))),
                            ("knockdown", down),
                        ],
                        vec![("*", vec![edge("knockdown", has_status("held"))])],
                    ),
                );
                envelope.activities.insert(ENGAGE.to_string(), engage);
                envelope
                    .transitions
                    .get_mut(ENGAGE)
                    .unwrap()
                    .push(row(raised()));
            }
        }
        graph
    };
    for kind in ["wildcard", "own", "outer"] {
        let mut fight = Fight::new(vec![]);
        let enemy = fight.spawn(ENEMY_CELL, &graph(kind));
        fight.run(enemy, SETTLE);
        fight.mark("held");
        let log = fight.run(enemy, 30);
        assert!(
            log.last().unwrap().path.ends_with("knockdown/stages/fall"),
            "{kind}: fixture: {:?}",
            paths(&log)
        );
        if kind == "own" {
            fight.shoot(enemy, Gun::of(35.0));
        } else {
            fight.reg().entity_state_mut(enemy).unwrap().set("out", 1.0);
        }
        let log = fight.run(enemy, 5);
        assert!(fight.has(enemy, HELD), "{kind}: the marker is live");
        assert!(
            log.iter().any(|seen| seen.path == OUT),
            "{kind}: {:?}",
            paths(&log)
        );
    }
}
