// What ends an open window from outside the swing, and whose cooldown a strike
// attack waits on.
// See: context/lib/entity_model.md §7c

use super::super::stance_lowering::behavior_from_typescript;
use super::*;

// P33: a leap (6000 ms), landing in the slam's stance, then the slam (1800 ms),
// ending in the leap's. The slam starts as soon after its stance is entered as
// one no leap came before, and the second leap waits out its own cooldown.
#[test]
fn a_slam_after_a_leap_waits_for_no_cooldown_but_its_own() {
    let graph = |first: &str| {
        behavior_from_typescript(
            "leap-then-slam",
            &format!(
                r#"import {{ brain, defineAttack, defineEntity, defineMod, defineStance, defineStrike }} from "postretro";
                const crouch = defineStance({{ animation: "crouch", holdMs: 100 }});
                const overhead = defineStance({{ animation: "overhead", holdMs: 100 }});
                const pounce = defineStrike({{ arc: 90, reach: 2, damage: 18 }});
                const smash = defineStrike({{ arc: 90, reach: 2, damage: 14 }});
                const leap = defineAttack({{
                  strike: pounce, cooldownMs: 6000, queueRange: 6,
                  beginningStance: crouch, endingStance: overhead,
                  release: {{ animation: "leap_strike", motion: "leap", speed: 4 }},
                  recover: {{ animation: "crouch", ms: 200 }},
                }});
                const slam = defineAttack({{
                  strike: smash, cooldownMs: 1800,
                  beginningStance: overhead, endingStance: crouch,
                  release: {{ animation: "smash_strike" }},
                }});
                export default defineMod({{ name: "Leap", id: "leap", version: "1", entities: [
                  defineEntity({{ canonicalName: "brute", components: {{ behavior: {{
                    initial: "approach", moveSpeed: 3,
                    activities: {{ approach: {{ animation: "walk", motion: "hold" }} }},
                    transitions: {{
                      approach: [{{ to: {first} }}],
                      crouch: [{{ to: leap }}, {{ to: "approach", when: brain.timeInActivityMs.ge(90000) }}],
                      overhead: [{{ to: slam }}, {{ to: "approach", when: brain.timeInActivityMs.ge(90000) }}],
                    }},
                  }} }} }}),
                ] }});"#
            ),
        )
    };
    // The ticks each attack swung on, and those its stance was entered on.
    let run = |first: &str| {
        let mut scene = Scene::new(vec![
            looping("crouch", 2.0, &[]),
            looping("overhead", 2.0, &[]),
            one_shot("leap_strike", 0.6, &[("hit", 0.4)]),
            one_shot("smash_strike", 0.6, &[("hit", 0.4)]),
        ]);
        let enemy = scene.spawn(0, &graph(first), "approach");
        let pawn = scene.pawn;
        stand(&mut scene, enemy);
        stand(&mut scene, pawn);
        let (mut leaps, mut slams, mut overheads) = (Vec::new(), Vec::new(), Vec::new());
        let mut state = scene.state(enemy);
        for tick in 0..460 {
            let before = health(&scene, pawn);
            scene.tick();
            match before - health(&scene, pawn) {
                0.0 => {}
                18.0 => leaps.push(tick),
                14.0 => slams.push(tick),
                lost => panic!("tick {tick}: {lost}"),
            }
            heal(&mut scene, pawn);
            let entered = scene.state(enemy);
            if entered != state && entered == "overhead" {
                overheads.push(tick);
            }
            state = entered;
        }
        (leaps, slams, overheads)
    };
    let (_, slams, overheads) = run("overhead");
    let undelayed = slams[0] - overheads[0];
    let (leaps, slams, overheads) = run("crouch");
    assert!(leaps[0] < slams[0], "fixture: {leaps:?}, {slams:?}");
    assert_eq!(
        slams[0] - overheads[0],
        undelayed,
        "the slam's own first clear tick: {slams:?}, entered {overheads:?}"
    );
    // Its hold, its flight to the hit and a few decides past 6000 ms.
    assert_eq!(leaps.len(), 2, "{leaps:?}");
    let between = leaps[1] - leaps[0];
    assert!((360..=400).contains(&between), "its own 6000 ms: {leaps:?}");
}

// A window open from tick 30 to 54. What closes it leaves the body it struck
// struck, and one that steps in later whole.
#[test]
fn a_reseat_and_a_level_change_close_an_open_window() {
    #[derive(Debug, Clone, Copy, PartialEq)]
    enum Close {
        Nothing,
        Reseat,
        LevelChange,
    }
    for close in [Close::Nothing, Close::Reseat, Close::LevelChange] {
        let strike = claw(json!({ "window": { "startMs": 0, "endMs": 400 } }));
        let (mut scene, enemy) = jab_at_half(swinging(9000.0, strike));
        let pawn = scene.pawn;
        let late = second_player(&mut scene, AWAY);
        for tick in 0..60 {
            match tick {
                34 if close == Close::Reseat => {
                    let resting =
                        clip_graph("rest", vec![("rest", act("idle", None))], vec![], vec![]);
                    let mut brain = scene.brain(enemy);
                    brain.graph = BrainComponent::from_graph(&resting).graph;
                    scene.reg.set_component(enemy, brain).unwrap();
                }
                // As the engine clears a level's state.
                34 if close == Close::LevelChange => {
                    scene.runtime.cancel_weapon_activations();
                    scene.runtime.clear_level_state();
                }
                36 => place(&mut scene, late, Vec3::new(1.4, 0.0, -0.9)),
                _ => {}
            }
            scene.tick();
        }
        assert_eq!(
            health(&scene, pawn),
            100.0 - DAMAGE,
            "{close:?}: struck once"
        );
        let expected = if close == Close::Nothing {
            100.0 - DAMAGE
        } else {
            100.0
        };
        assert_eq!(health(&scene, late), expected, "{close:?}");
    }
}

// A blow already landing lands on whoever stands there, though the body flies
// off and its clip has given way to the airborne one. The launch ends only the
// moments to come.
#[test]
fn a_launch_leaves_an_open_window_open() {
    let strike = claw(json!({ "window": { "startMs": 0, "endMs": 400 } }));
    let mut graph = jab_graph(hit_jab(), vec![]);
    graph
        .attacks
        .insert(JAB.to_string(), swinging(9000.0, strike));
    let mut scene = Scene::new(vec![
        one_shot("attack_jab", 1.0, &[("hit", 0.5)]),
        looping("jump_loop", 1.0, &[]),
    ]);
    let enemy = scene.spawn(0, &graph, "jab");
    let pawn = scene.pawn;
    stand(&mut scene, enemy);
    stand(&mut scene, pawn);
    let late = second_player(&mut scene, AWAY);
    // The window is open from tick 30 to 54.
    for tick in 0..60 {
        match tick {
            34 => scene.set_agent(enemy, |agent| {
                agent.knockback_velocity = Vec3::new(0.0, 2.0, 0.0);
                agent.ground = postretro_foundation::GroundRef::Airborne;
            }),
            50 => {
                assert_eq!(mesh_state(&scene, enemy), "jump_loop", "fixture");
                place(&mut scene, late, Vec3::new(1.4, 0.0, -0.9));
            }
            _ => {}
        }
        scene.tick();
    }
    assert_eq!(health(&scene, pawn), 100.0 - DAMAGE);
    assert_eq!(health(&scene, late), 100.0 - DAMAGE);
}
