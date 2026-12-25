// Entering an activity that declares `staggered` ends the attack in progress.
// The arm-cannon mutant on its real body and clip library, broken mid-burst by
// a marker status its `"*"` row reads.
// See: context/lib/entity_model.md §7c

use super::*;
use crate::ai_tests::attack_turn_ticks::{held as held_turns, set_draws, set_limits};
use postretro_entities::components::statuses::StatusApplier;

const FIRE: &str = "fire";
const KNOCKDOWN: &str = "knockdown";
const BROKEN: u16 = 0;
const FALL_SECONDS: f32 = 0.8;

const STATES: &[(&str, &str, bool)] = &[
    ("idle", "idle", true),
    ("punch", "punch", false),
    ("knocked_back", "knocked_back", false),
];

fn has_marker() -> IrNode {
    brain_input("@status.broken")
}

fn marker_gone_and_played_out() -> IrNode {
    IrNode::And {
        a: Box::new(IrNode::Not {
            x: Box::new(has_marker()),
        }),
        b: Box::new(guard_done()),
    }
}

/// A burst at the root, and a root knockdown the marker enters from anywhere.
fn brute_graph(staggered: bool) -> BehaviorGraphDescriptor {
    volley_graph(
        FIRE,
        vec![
            (FIRE, firing("punch")),
            (
                KNOCKDOWN,
                BehaviorActivityDescriptor {
                    staggered,
                    ..act("knocked_back", None)
                },
            ),
        ],
        vec![
            ("*", vec![edge(KNOCKDOWN, has_marker())]),
            (KNOCKDOWN, vec![edge(FIRE, marker_gone_and_played_out())]),
        ],
    )
}

/// The brute's scene, with a zero-damage marker status registered.
fn brute_scene(weapon: EntityTypeDescriptor) -> Scene {
    let mount = MountDescriptor {
        item: RIFLE.to_string(),
        attachments: None,
        muzzle_socket: Some(CANNON_TIP.to_string()),
        holstered: None,
    };
    let mut scene = rig_scene(
        CANNON_BODY,
        STATES,
        &[CANNON_BODY],
        Some(vec![mount]),
        weapon,
        PLAYER,
    );
    let marker = serde_json::json!([
        { "kind": "status", "name": "broken", "damage": 0, "tickMs": 100 }
    ]);
    scene
        .reg
        .set_defense_vocabulary(Arc::new(postretro_foundation::defense::DefenseVocabulary {
            statuses: postretro_foundation::status::parse_statuses(Some(&marker), |_| None)
                .expect("a valid marker"),
            ..Default::default()
        }));
    scene.reg.set_status_applications_immediate(true);
    scene
}

fn apply_marker(scene: &mut Scene, enemy: EntityId) {
    let source = scene.reg.intern_status_source("weapon.test");
    scene
        .reg
        .apply_status(enemy, BROKEN, StatusApplier::Source(source), source, None)
        .expect("the marker lands");
}

/// The ticks of the first `ticks` on which a shot launched, marking the brute
/// ahead of tick `broken_at`.
fn shot_ticks(
    scene: &mut Scene,
    enemy: EntityId,
    ticks: usize,
    broken_at: Option<usize>,
) -> Vec<usize> {
    let open = CollisionWorld::new();
    (0..ticks)
        .filter(|&tick| {
            if Some(tick) == broken_at {
                apply_marker(scene, enemy);
            }
            !tick_in(scene, &open).projectile_spawns.is_empty()
        })
        .collect()
}

#[test]
fn entering_a_staggered_activity_mid_burst_cancels_the_rest_unspent() {
    let whole = {
        let mut scene = brute_scene(burst_rifle());
        let enemy = scene.spawn(0, &brute_graph(true), FIRE);
        shot_ticks(&mut scene, enemy, 30, None)
    };
    assert_eq!(whole.len(), 3, "fixture: a three-shot burst: {whole:?}");

    // Broken between two shots, and on the very tick the second is due.
    for broken_at in [whole[0] + 1, whole[1]] {
        let mut scene = brute_scene(burst_rifle());
        let enemy = scene.spawn(0, &brute_graph(true), FIRE);
        let shots = shot_ticks(&mut scene, enemy, 120, Some(broken_at));
        assert_eq!(shots, vec![whole[0]], "broken at {broken_at}");
        assert_eq!(
            magazine(&scene, enemy),
            29,
            "broken at {broken_at}: the owed shots are never spent"
        );
        assert_eq!(
            held(&scene, enemy, 0),
            0,
            "broken at {broken_at}: nor counted as held"
        );
        assert_eq!(scene.state(enemy), KNOCKDOWN);
        assert_eq!(enemy_animation(&scene.reg, enemy), "knocked_back");
    }
}

#[test]
fn an_activity_that_is_not_staggered_lets_the_burst_finish() {
    let mut scene = brute_scene(burst_rifle());
    let enemy = scene.spawn(0, &brute_graph(false), FIRE);
    let shots = shot_ticks(&mut scene, enemy, 30, Some(1));
    assert_eq!(scene.state(enemy), KNOCKDOWN, "fixture: it entered");
    assert_eq!(shots.len(), 3, "the burst outlives the entry: {shots:?}");
}

// The turn goes to a waiting enemy on the tick of the entry itself, though the
// burst it covered had shots left.
#[test]
fn entering_a_staggered_activity_mid_burst_frees_the_turn_that_tick() {
    let mut scene = brute_scene(burst_rifle());
    let graph = brute_graph(true);
    let first = scene.spawn(0, &graph, FIRE);
    let second = scene.spawn(1, &graph, FIRE);
    set_limits(&mut scene.runtime, &[1]);
    for enemy in [first, second] {
        let descriptors = scene.descriptors.clone();
        set_draws(
            &scene.reg,
            &mut scene.runtime,
            &descriptors,
            enemy,
            VOLLEY,
            &[(0, 1)],
        );
    }
    let open = CollisionWorld::new();
    for _ in 0..3 {
        tick_in(&mut scene, &open);
    }
    let holder = if held_turns(&scene.reg, first).is_empty() {
        second
    } else {
        first
    };
    let waiting = if holder == first { second } else { first };
    assert_eq!(held_turns(&scene.reg, holder), [VOLLEY], "fixture");
    assert!(held_turns(&scene.reg, waiting).is_empty(), "fixture");

    apply_marker(&mut scene, holder);
    tick_in(&mut scene, &open);
    assert_eq!(scene.state(holder), KNOCKDOWN);
    assert!(held_turns(&scene.reg, holder).is_empty());
    assert_eq!(held_turns(&scene.reg, waiting), [VOLLEY]);
}

#[test]
fn a_brute_that_gets_up_attacks_again() {
    let mut scene = brute_scene(rifle(3, 120.0, 100.0, 30));
    let enemy = scene.spawn(0, &brute_graph(true), FIRE);
    let shots = shot_ticks(&mut scene, enemy, 4, Some(2));
    assert_eq!(shots.len(), 1, "fixture: cut after one shot: {shots:?}");
    scene.reg.clear_status(enemy, BROKEN);

    let fall = (FALL_SECONDS / DT).ceil() as usize;
    let shots = shot_ticks(&mut scene, enemy, fall + 60, None);
    assert!(
        shots.first().is_some_and(|&tick| tick + 4 >= fall),
        "nothing fires until the fall has played out: {shots:?}"
    );
    assert_eq!(shots.len(), 3, "then a whole new burst: {shots:?}");
}
