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

/// A maul charging for [`CHARGE`] ticks and doubling its damage, its window
/// open for `window_ms` from the release.
fn maul(window_ms: u32) -> EntityTypeDescriptor {
    let strike = claw(json!({
        "window": { "startMs": 0, "endMs": window_ms }, "scale": { "damage": 2 },
    }));
    let mut weapon = swinging(RECOVERY_MS, strike).built_in_weapon().unwrap();
    weapon.primary.charge = Some(ActivationCharge {
        min_ms: 0.0,
        full_ms: 200.0,
        interrupted_by: None,
    });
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
