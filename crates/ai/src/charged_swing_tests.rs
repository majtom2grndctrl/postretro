// A carried melee weapon whose primary charges: one charge, held to its full,
// for one swing, whatever the attack asks for meanwhile.
// See: context/lib/entity_model.md §7c, §Components (Weapon vocabulary)

use super::super::stance_lowering::behavior_from_typescript;
use super::*;
use postretro_foundation::ActivationCharge;

const MAUL: &str = "enemy.maul";
/// 200 ms, in ticks: the swing starts this long after its press.
const CHARGE: usize = 12;
const RECOVERY_MS: f32 = 800.0;

fn full_charge() -> ActivationCharge {
    ActivationCharge {
        min_ms: 0.0,
        full_ms: 200.0,
        interrupted_by: None,
        view: None,
        body: None,
    }
}

/// A maul charging for [`CHARGE`] ticks and doubling its damage, its window
/// open for `window_ms` from the release.
fn maul(window_ms: u32) -> EntityTypeDescriptor {
    let strike = claw(json!({
        "window": { "startMs": 0, "endMs": window_ms }, "scale": { "damage": 2 },
    }));
    let mut weapon = swinging(RECOVERY_MS, strike).built_in_weapon().unwrap();
    weapon.primary.charge = Some(full_charge());
    let mut maul = projectile_weapon_descriptor(MAUL, 2.0, DAMAGE, 0.0);
    maul.weapon = Some(weapon);
    maul
}

/// One enemy attacking with the maul as `action`, its clip's `hit` at 0.5 s and
/// its player in reach throughout.
fn mauling(action: ActionVerb, window_ms: u32) -> (Scene, EntityId) {
    let (mut scene, enemy) = swing_scene(
        one_shot("attack_jab", 1.0, &[("hit", 0.5)]),
        action,
        crate::weapon_attack(MAUL),
        vec![],
    );
    scene.descriptors = vec![maul(window_ms)];
    (scene, enemy)
}

#[test]
fn a_charge_runs_to_its_full_and_swings_once() {
    // Pressed on entry with no clip moment, and at one on tick 30.
    for (action, pressed) in [(untimed(JAB), 0), (hit_jab(), 30)] {
        let (mut scene, enemy) = mauling(action, 0);
        let pawn = scene.pawn;
        assert!(swings(&mut scene, pressed + CHARGE, |_, _| {}).is_empty());
        assert_eq!(health(&scene, pawn), 100.0, "it strikes no one charging");
        assert_eq!(cooldown(&scene, enemy, JAB), 0.0);

        assert!(attacked(&scene.tick()), "at its full charge");
        assert_eq!(health(&scene, pawn), 100.0 - 2.0 * DAMAGE, "scaled by it");
        assert_eq!(cooldown(&scene, enemy, JAB), RECOVERY_MS);
        assert_eq!(scene.brain(enemy).activity_attack_count(0), Some(1));
        assert!(swings(&mut scene, 90, |_, _| {}).is_empty(), "and once");
    }
}

/// [`mauling`] at two moments of its clip, `first` and `second` seconds in.
fn mauling_twice(first: f32, second: f32) -> (Scene, EntityId) {
    let action = ActionVerb::Attack {
        name: JAB.to_string(),
        at: Some(["hit", "hit_2"].into()),
        at_default: false,
    };
    let (mut scene, enemy) = swing_scene(
        one_shot("attack_jab", 2.0, &[("hit", first), ("hit_2", second)]),
        action,
        crate::weapon_attack(MAUL),
        vec![],
    );
    scene.descriptors = vec![maul(0)];
    (scene, enemy)
}

fn maul_recovery(scene: &Scene, enemy: EntityId) -> f32 {
    let maul = scene.runtime.weapons.weapon(enemy, MAUL).unwrap();
    maul.cooldown_remaining_ms
}

// Each blow lands on its own full charge, and both share the first one's
// recovery. A run every tick and one that spans a charge's end agree.
#[test]
fn a_charge_at_each_moment_lands_every_blow_on_the_first_ones_recovery() {
    // Pressed on ticks 24 and 40, landing on 36 and 52.
    let elapsed = (60 - 24 - CHARGE) as f32 * 1000.0 * DT;
    for every in [1, 5, 10, 20, 30] {
        let (mut scene, enemy) = mauling_twice(0.4, 2.0 / 3.0);
        let pawn = scene.pawn;
        run_every(&mut scene, every, 60);
        let label = format!("a run every {every} ticks");
        assert_eq!(health(&scene, pawn), 100.0 - 4.0 * DAMAGE, "{label}");
        assert_eq!(scene.brain(enemy).activity_attack_count(0), Some(2));
        for left in [cooldown(&scene, enemy, JAB), maul_recovery(&scene, enemy)] {
            let expected = RECOVERY_MS - elapsed;
            assert!((left - expected).abs() < 1.0, "{label}: {left} ms left");
        }
    }
}

// Pressed on ticks 24, 30 and 40: the second finds the first still charging.
#[test]
fn a_moment_refused_mid_charge_drops_no_later_one() {
    for every in [1, 10, 30] {
        let (mut scene, _) = swing_scene(
            one_shot(
                "attack_jab",
                2.0,
                &[("hit", 0.4), ("hit_2", 0.5), ("hit_3", 2.0 / 3.0)],
            ),
            ActionVerb::Attack {
                name: JAB.to_string(),
                at: Some(["hit", "hit_2", "hit_3"].into()),
                at_default: false,
            },
            crate::weapon_attack(MAUL),
            vec![],
        );
        scene.descriptors = vec![maul(0)];
        let pawn = scene.pawn;
        run_every(&mut scene, every, 60);
        let label = format!("a run every {every} ticks");
        assert_eq!(health(&scene, pawn), 100.0 - 4.0 * DAMAGE, "{label}");
    }
}

// ---------------------------------------------------------------------------
// A charge that outlives its entry
// ---------------------------------------------------------------------------

/// The tick a slam is left on, mid-charge.
const LEFT: usize = 9;

/// A slam with [`MAUL`], pressed on tick 0 with no `at` or on tick 6 at its
/// clip's `hit`, left on tick [`LEFT`] for `next`. That is `jab`, a strike of
/// its own that needs no turn, or `again`, a second slam. Either has moments on
/// ticks 21 and 36.
fn leaves_mid_charge(
    maul: EntityTypeDescriptor,
    timed_press: bool,
    next: &str,
) -> (Scene, EntityId) {
    let at_two = |attack: &str| ActionVerb::Attack {
        name: attack.to_string(),
        at: Some(["hit", "hit_2"].into()),
        at_default: false,
    };
    let press = if timed_press {
        timed("slam", "hit")
    } else {
        untimed("slam")
    };
    let graph = clip_graph(
        "slam",
        vec![
            ("slam", act("attack_slam", Some(press))),
            ("again", act("attack_again", Some(at_two("slam")))),
            ("jab", act("attack_jab", Some(at_two(JAB)))),
        ],
        vec![("slam", vec![edge(next, after_ms(140.0))])],
        vec![
            ("slam", crate::weapon_attack(MAUL)),
            (JAB, swinging(9000.0, claw(json!({})))),
        ],
    );
    let two = [("hit", 0.2), ("hit_2", 0.45)];
    let mut scene = Scene::new(vec![
        one_shot("attack_slam", 1.0, &[("hit", 0.1)]),
        one_shot("attack_again", 1.0, &two),
        one_shot("attack_jab", 1.0, &two),
    ]);
    scene.descriptors = vec![maul];
    let enemy = scene.spawn(0, &graph, "slam");
    let pawn = scene.pawn;
    stand(&mut scene, enemy);
    stand(&mut scene, pawn);
    draw_nothing(&mut scene, enemy, JAB);
    (scene, enemy)
}

/// Ticks 0 to 69 of `scene`, whose `enemy` enters `next` on [`LEFT`], running
/// every tick or from there on every 30th. The ticks it struck or shot on.
fn play_out(scene: &mut Scene, enemy: EntityId, next: &str, long: bool) -> Vec<usize> {
    let mut struck = Vec::new();
    for tick in 0..70 {
        let runs = !long || tick <= LEFT || (tick - LEFT) % 30 == 0;
        let run = if runs {
            AiRun::RunDormant { decide: true }
        } else {
            AiRun::Skip
        };
        if attacked(&tick_as(scene, run)) {
            struck.push(tick);
        }
        let expected = if tick < LEFT { "slam" } else { next };
        assert_eq!(scene.state(enemy), expected, "fixture, tick {tick}");
    }
    struck
}

fn maul_recovering_for(recovery_ms: f32) -> EntityTypeDescriptor {
    let mut maul = maul(0);
    maul.weapon.as_mut().unwrap().primary.recovery_ms = recovery_ms;
    maul
}

// The slam's own pass is numbered as the jab's is, and starts no cooldown of it.
#[test]
fn a_charged_blow_landing_in_another_attacks_entry_leaves_that_entry_alone() {
    for (timed_press, blow) in [(false, CHARGE), (true, 6 + CHARGE)] {
        for long in [false, true] {
            let label = format!("timed {timed_press}, long {long}");
            let (mut scene, enemy) =
                leaves_mid_charge(maul_recovering_for(2000.0), timed_press, "jab");
            let pawn = scene.pawn;
            let struck = play_out(&mut scene, enemy, "jab", long);
            if !long {
                assert_eq!(struck, [blow, 21, 36], "{label}");
            }
            assert_eq!(health(&scene, pawn), 100.0 - 4.0 * DAMAGE, "{label}");
            let jabs = scene.brain(enemy).activity_attack_count(0);
            assert_eq!(jabs, Some(2), "{label}");
            for (attack, full, from) in [("slam", 2000.0, blow), (JAB, 9000.0, 21)] {
                let left = cooldown(&scene, enemy, attack);
                let expected = full - (69 - from) as f32 * 1000.0 * DT;
                assert!((left - expected).abs() < 1.0, "{label}, {attack}: {left}");
            }
        }
    }
}

// The new entry strikes at both its moments, or at the second alone while the
// weapon recovers from the old blow at the first.
#[test]
fn a_charged_blow_landing_in_a_new_entry_of_its_attack_leaves_it_every_moment() {
    for (timed_press, blow) in [(false, CHARGE), (true, 6 + CHARGE)] {
        for (recovery_ms, blows) in [(0.0, vec![33, 48]), (200.0, vec![48])] {
            for long in [false, true] {
                let label = format!("timed {timed_press}, {recovery_ms} ms, long {long}");
                let maul = maul_recovering_for(recovery_ms);
                let (mut scene, enemy) = leaves_mid_charge(maul, timed_press, "again");
                let pawn = scene.pawn;
                let struck = play_out(&mut scene, enemy, "again", long);
                if !long {
                    assert_eq!(struck, [vec![blow], blows.clone()].concat(), "{label}");
                }
                let landed = 1 + blows.len();
                let lost = 2.0 * DAMAGE * landed as f32;
                assert_eq!(health(&scene, pawn), 100.0 - lost, "{label}");
                let slams = scene.brain(enemy).activity_attack_count(0);
                assert_eq!(slams, Some(blows.len() as u32), "{label}");
            }
        }
    }
}

#[test]
fn a_charged_shot_landing_in_a_new_entry_of_its_attack_leaves_it_every_moment() {
    for (timed_press, shot) in [(false, CHARGE), (true, 6 + CHARGE)] {
        let mut gun = projectile_weapon_descriptor(MAUL, 4.0, 1.0, 0.0);
        gun.weapon.as_mut().unwrap().primary.charge = Some(full_charge());
        let (mut scene, enemy) = leaves_mid_charge(gun, timed_press, "again");
        let shots = play_out(&mut scene, enemy, "again", false);
        assert_eq!(shots, [shot, 33, 48], "timed {timed_press}");
        assert_eq!(scene.brain(enemy).activity_attack_count(0), Some(2));
    }
}

// ---------------------------------------------------------------------------
// Targets and turns
// ---------------------------------------------------------------------------

// A swing under way needs no target: it hits whoever stands in it.
#[test]
fn a_target_that_leaves_mid_charge_stops_no_swing() {
    for disconnects in [false, true] {
        let (mut scene, _) = mauling(untimed(JAB), 0);
        let pawn = scene.pawn;
        let other = second_player(&mut scene, AWAY);
        let started = swings(&mut scene, 40, |scene, tick| {
            if tick == 5 {
                place(scene, other, Vec3::new(1.4, 0.0, -0.9));
                if disconnects {
                    scene.reg.despawn(pawn).unwrap();
                } else {
                    place(scene, pawn, AWAY);
                }
            }
        });
        assert_eq!(started, [CHARGE], "disconnects {disconnects}");
        assert_eq!(health(&scene, other), 100.0 - 2.0 * DAMAGE);
        if !disconnects {
            assert_eq!(health(&scene, pawn), 100.0);
        }
    }
}

// A stance's release whose clip has no `hit`, its window outlasting the release
// and the recovery: the turn is another's from the tick after the window.
#[test]
fn a_charged_release_with_no_hit_swings_and_frees_its_turn() {
    let mut graph = behavior_from_typescript(
        "charged-release",
        r#"import { brain, defineAttack, defineEntity, defineMod, defineStance, defineStrike } from "postretro";
        const ready = defineStance({ animation: "windup", holdMs: 200 });
        const slam = defineAttack({
          strike: defineStrike("blow", { arc: 90, reach: 2, damage: 8 }), cooldownMs: 1,
          beginningStance: ready, release: { animation: "strike" }, recover: { animation: "recoil" },
        });
        export default defineMod({ name: "Maul", id: "maul", version: "1", entities: [
          defineEntity({ canonicalName: "brute", components: { behavior: {
            initial: "approach", moveSpeed: 3,
            activities: { approach: { animation: "walk", motion: "hold" } },
            transitions: {
              approach: [{ to: ready }],
              ready: [{ to: slam }, { to: "approach", when: brain.timeInActivityMs.ge(90000) }],
            },
          } } }),
        ] });"#,
    );
    graph
        .attacks
        .insert("slam".to_string(), crate::weapon_attack(MAUL));
    let mut wants = act("idle", Some(untimed(JAB)));
    wants.attack_turn = Some(JAB.to_string());
    let waiting = clip_graph(
        "wants",
        vec![("wants", wants)],
        vec![],
        vec![(JAB, swinging(9000.0, claw(json!({}))))],
    );
    let mut scene = Scene::new(vec![
        looping("windup", 2.0, &[]),
        one_shot("strike", 0.6, &[]),
        one_shot("recoil", 0.4, &[]),
    ]);
    scene.descriptors = vec![maul(900)];
    let enemy = scene.spawn(0, &graph, "approach");
    let pawn = scene.pawn;
    stand(&mut scene, enemy);
    stand(&mut scene, pawn);
    draw_token_zero(&mut scene, enemy, "slam");
    one_token(&mut scene, 1);
    let entered = (0..60)
        .find(|_| {
            scene.tick();
            scene.state(enemy) == "slam_release"
        })
        .is_some();
    assert!(entered, "fixture: it releases");
    // Only now, so that the slam's turn comes first.
    let other = scene.spawn(1, &waiting, "wants");
    stand(&mut scene, other);
    draw_token_zero(&mut scene, other, JAB);

    let (mut slams, mut held, mut granted) = (Vec::new(), None, None);
    for tick in 1..120 {
        let before = health(&scene, pawn);
        scene.tick();
        if before - health(&scene, pawn) == 2.0 * DAMAGE {
            slams.push(tick);
        }
        if holds_turn(&scene, enemy) {
            held = Some(tick);
        }
        if granted.is_none() && holds_turn(&scene, other) {
            granted = Some(tick);
        }
    }
    assert_eq!(slams, [CHARGE], "counted from the release's entry");
    // 900 ms from the swing's start.
    let last = CHARGE + 54;
    assert_eq!((held, granted), (Some(last), Some(last + 1)));
}
