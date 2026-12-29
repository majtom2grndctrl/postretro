// Turns ending outside their own rules: the holder leaving the AI set, and a
// serialize-and-restore.

use super::*;
use postretro_entities::components::inventory::Inventory;

/// A marked standing attacker: it requests while `strike` is on its path,
/// ready to fire or not, so a returning enemy asks again.
fn marked_striker() -> BehaviorGraphDescriptor {
    graph(
        "strike",
        vec![
            ("strike", marked(striking("attack"), "attack")),
            ("away", idle()),
        ],
        vec![],
        vec![("attack", blow(1.0, 60_000.0))],
    )
}

#[derive(Clone, Copy, Debug)]
enum Exit {
    Quiescence,
    InventoryOwnership,
    KilledInTheSweep,
    AggroClosing,
    GraphReseat,
}

// B36 / P5: no turn leaks across any way a holder leaves the AI set. It stops
// counting from the tick it leaves, a waiter is granted no later than the
// next tick, and a returning enemy re-requests with a fresh clock.
#[test]
fn turn_releases_on_every_ai_set_exit() {
    for exit in [
        Exit::Quiescence,
        Exit::InventoryOwnership,
        Exit::KilledInTheSweep,
        Exit::AggroClosing,
        Exit::GraphReseat,
    ] {
        let graph = marked_striker();
        let mut reg = EntityRegistry::new();
        let mut runtime = AiRuntime::deciding_every_tick();
        set_limits(&mut runtime, &[1]);
        let pawn = spawn_player(&mut reg, player_spot());
        let holder = spawn_at(&mut reg, 0, &graph, "strike");
        let waiter = spawn_at(&mut reg, 3, &graph, "strike");

        tick(&mut reg, &mut runtime);
        assert_eq!(held(&reg, holder), vec!["attack"], "{exit:?}");
        assert_eq!(wait_since(&reg, waiter), Some(1), "{exit:?}");

        match exit {
            Exit::Quiescence => set_hp(&mut reg, holder, 0.0),
            Exit::InventoryOwnership => {
                let mut inventory = Inventory::default();
                inventory.wieldables[9] = Some(holder);
                reg.set_component(pawn, inventory).unwrap();
            }
            Exit::KilledInTheSweep => {
                // A player-faction brain beside the holder strikes it dead,
                // after this tick's arbitration counted it.
                set_enemy_hitbox(&mut reg, holder, THIN_BODY);
                let mut lethal = striker(60_000.0);
                lethal
                    .attacks
                    .insert("attack".to_string(), blow(100.0, 60_000.0));
                let killer = spawn_enemy(
                    &mut reg,
                    attacker_spot(0) - Vec3::X,
                    authored_brain(&lethal, "strike"),
                    50.0,
                );
                reg.entity_state_mut(killer).unwrap().set(
                    FACTION_STATE_FIELD,
                    postretro_entities::PLAYER_FACTION_INDEX,
                );
            }
            Exit::AggroClosing => set_enemy_aggro_armed(&mut reg, holder, false),
            Exit::GraphReseat => {
                let mut brain = reg.get_component::<BrainComponent>(holder).unwrap().clone();
                brain.graph = std::sync::Arc::new((*brain.graph).clone());
                reg.set_component(holder, brain).unwrap();
            }
        }
        tick(&mut reg, &mut runtime);
        if matches!(exit, Exit::KilledInTheSweep) {
            assert_eq!(
                reg.get_component::<HealthComponent>(holder)
                    .unwrap()
                    .current,
                0.0,
                "fixture: the holder is struck dead"
            );
            assert!(held(&reg, waiter).is_empty(), "it still counted this tick");
            tick(&mut reg, &mut runtime);
        }
        let granted_at = if matches!(exit, Exit::KilledInTheSweep) {
            3
        } else {
            2
        };
        assert_eq!(
            held(&reg, waiter),
            vec!["attack"],
            "{exit:?}: the waiter is granted"
        );

        // The holder returns.
        match exit {
            Exit::Quiescence | Exit::KilledInTheSweep => set_hp(&mut reg, holder, 50.0),
            Exit::InventoryOwnership => reg.set_component(pawn, Inventory::default()).unwrap(),
            Exit::AggroClosing => set_enemy_aggro_armed(&mut reg, holder, true),
            Exit::GraphReseat => {}
        }
        let returned_at = if matches!(exit, Exit::GraphReseat) {
            granted_at
        } else {
            tick(&mut reg, &mut runtime);
            granted_at + 1
        };
        assert!(
            held(&reg, holder).is_empty(),
            "{exit:?}: nothing leaked back"
        );
        assert_eq!(
            requested(&reg, holder).as_deref(),
            Some("attack"),
            "{exit:?}"
        );
        assert_eq!(
            wait_since(&reg, holder),
            Some(returned_at),
            "{exit:?}: a returning enemy re-requests on a fresh clock"
        );
        assert_eq!(held(&reg, waiter), vec!["attack"], "{exit:?}");
    }
}

// B38 / P11: a serialize-and-restore drops every turn and wait clock; the
// first restored tick arbitrates from scratch.
#[test]
fn restore_drops_turns_and_wait_clocks() {
    let graph = marked_striker();
    let mut reg = EntityRegistry::new();
    let mut runtime = AiRuntime::deciding_every_tick();
    set_limits(&mut runtime, &[1]);
    let pawn = spawn_player(&mut reg, player_spot());
    // The earlier slot asks second, so only a restored-from-scratch line
    // would grant it first.
    let late = spawn_at(&mut reg, 0, &graph, "away");
    let holder = spawn_at(&mut reg, 1, &graph, "strike");
    tick(&mut reg, &mut runtime);
    enter(&mut reg, late, "strike");
    for _ in 0..3 {
        tick(&mut reg, &mut runtime);
    }
    assert_eq!(held(&reg, holder), vec!["attack"]);
    assert_eq!(wait_since(&reg, late), Some(2));

    let mut restored = restore(&reg, &[pawn, late, holder]);
    for enemy in [late, holder] {
        assert_eq!(
            turns(&restored, enemy),
            AttackTurnState::default(),
            "no turn, request or clock survives"
        );
    }

    let mut restored_runtime = AiRuntime::deciding_every_tick();
    set_limits(&mut restored_runtime, &[1]);
    tick(&mut restored, &mut restored_runtime);
    assert_eq!(
        held(&restored, late),
        vec!["attack"],
        "both ask fresh on the first tick, so the earlier slot wins"
    );
    assert!(held(&restored, holder).is_empty());
    assert_eq!(wait_since(&restored, holder), Some(1));
}

// B38 / P11: a serialize-and-restore drops every refreshing count, so a slam
// waiting on a refreshing `heavy` is granted on the first restored tick.
#[test]
fn restore_drops_refreshing_counts() {
    use super::refresh::{heavy_refreshing, install_budgets, slam_and_jab};
    let budgets = |reg: &mut EntityRegistry| {
        install_budgets(reg, (3, 0.0), (1, 4000.0), serde_json::json!({}));
    };
    let graph = slam_and_jab();
    let mut reg = EntityRegistry::new();
    budgets(&mut reg);
    let mut runtime = AiRuntime::deciding_every_tick();
    let pawn = spawn_player(&mut reg, player_spot());
    let holder = spawn_at(&mut reg, 0, &graph, "slam_act");
    let waiter = spawn_at(&mut reg, 1, &graph, "slam_act");
    tick(&mut reg, &mut runtime);
    assert_eq!(held(&reg, holder), vec!["slam"]);
    enter(&mut reg, holder, "idle");
    tick(&mut reg, &mut runtime);
    assert!(
        held(&reg, waiter).is_empty(),
        "fixture: heavy is refreshing"
    );
    assert_eq!(heavy_refreshing(&runtime, pawn), 1);

    let mut restored = restore(&reg, &[pawn, holder, waiter]);
    // Level load registers the mod's budgets again.
    budgets(&mut restored);
    let mut restored_runtime = AiRuntime::deciding_every_tick();
    assert_eq!(restored_runtime.turns.refreshing_entries(), 0);
    tick(&mut restored, &mut restored_runtime);
    assert_eq!(
        held(&restored, waiter),
        vec!["slam"],
        "no refreshing count survives the restore"
    );
    assert_eq!(heavy_refreshing(&restored_runtime, pawn), 0);
}

/// Serialize every component of `ids` and deserialize them into a fresh
/// registry under the same ids, as a save and load would.
fn restore(reg: &EntityRegistry, ids: &[EntityId]) -> EntityRegistry {
    let kinds = [
        ComponentKind::Transform,
        ComponentKind::PlayerMovement,
        ComponentKind::Mesh,
        ComponentKind::Health,
        ComponentKind::Agent,
        ComponentKind::Brain,
        ComponentKind::EntityState,
    ];
    let mut restored = EntityRegistry::new();
    for &id in ids {
        let saved: Vec<serde_json::Value> = kinds
            .iter()
            .filter_map(|&kind| {
                reg.iter_with_kind(kind)
                    .find(|(entity, _)| *entity == id)
                    .map(|(_, value)| serde_json::to_value(value).expect("component serializes"))
            })
            .collect();
        let restored_id = restored.spawn(Transform::default());
        assert_eq!(restored_id, id, "fixture: restore keeps entity ids");
        for value in saved {
            let value: ComponentValue =
                serde_json::from_value(value).expect("component deserializes");
            restored.set_component_value(restored_id, value).unwrap();
        }
    }
    restored
}

/// A standing shooter whose `attack` fires a three-shot burst of
/// `enemy.burst`.
fn burst_shooter() -> BehaviorGraphDescriptor {
    graph(
        "strike",
        vec![("strike", striking("attack"))],
        vec![],
        vec![("attack", weapon("enemy.burst"))],
    )
}

fn projectile_shots(
    reg: &mut EntityRegistry,
    runtime: &mut AiRuntime,
    descriptors: &[EntityTypeDescriptor],
    ticks: usize,
) -> usize {
    (0..ticks)
        .map(|_| tick_with(reg, runtime, descriptors).projectile_spawns.len())
        .sum()
}

// Held enemies keep their execution, but never fire it without a turn. A
// shooter picked up mid-burst keeps the burst while held; the drop returns
// it holding nothing, and the kept burst does not resume. Regression: the
// drop cleared its turns, no ended turn reported the burst, and its last two
// shots fired holding no turn.
#[test]
fn dropped_enemy_does_not_resume_a_kept_burst() {
    let descriptors = [burst_weapon("enemy.burst", 3, 64.0, 160.0)];
    let rival_graph = marked_graph(vec![("attack", blow(1.0, 60_000.0))]);
    let mut reg = EntityRegistry::new();
    let mut runtime = AiRuntime::deciding_every_tick();
    set_limits(&mut runtime, &[1]);
    let pawn = spawn_player(&mut reg, player_spot());
    let shooter = spawn_at(&mut reg, 0, &burst_shooter(), "strike");
    let rival = spawn_at(&mut reg, 1, &rival_graph, "idle");
    assert_eq!(
        projectile_shots(&mut reg, &mut runtime, &descriptors, 1),
        1,
        "fixture: the burst starts on the grant tick"
    );
    assert_eq!(held(&reg, shooter), vec!["attack"]);

    // The pawn picks the shooter up; the rival takes the only turn.
    let mut inventory = Inventory::default();
    inventory.wieldables[9] = Some(shooter);
    reg.set_component(pawn, inventory).unwrap();
    enter(&mut reg, rival, "attack_act");
    assert_eq!(
        projectile_shots(&mut reg, &mut runtime, &descriptors, 4),
        0,
        "a held enemy fires nothing"
    );
    assert_eq!(
        runtime.weapons.executing_attack(shooter),
        Some("attack"),
        "a held enemy keeps its execution"
    );
    assert_eq!(held(&reg, rival), vec!["attack"], "fixture: the turn moved");

    reg.set_component(pawn, Inventory::default()).unwrap();
    assert_eq!(
        projectile_shots(&mut reg, &mut runtime, &descriptors, 30),
        0,
        "the kept burst never fires without a turn"
    );
    assert_eq!(runtime.weapons.executing_attack(shooter), None);
    assert!(
        held(&reg, shooter).is_empty(),
        "fixture: the rival holds on"
    );
    assert_eq!(
        held(&reg, rival),
        vec!["attack"],
        "fixture: no turn is free for the shooter"
    );
}

// A graph reseat mid-burst clears the shooter's turns, and arbitration stops
// the burst by attack name: the replacement keeps the burst's weapon under
// another attack, or keeps the attack at another index. Regression: the
// ended turn's old index was compared with the execution's index in the new
// graph, so the burst fired on holding no turn. Through the whole tick the
// weapon controller also reinstalls its weapons on a rebind, which cancels
// as well, so this drives arbitration with the execution kept.
#[test]
fn graph_reseat_mid_burst_cancels_execution_by_name() {
    for moved in [false, true] {
        let descriptors = [burst_weapon("enemy.burst", 3, 64.0, 160.0)];
        let undrawn = drawing(blow(1.0, 60_000.0), vec![]);
        let replacement = if moved {
            graph(
                "strike",
                vec![("strike", striking("aaa"))],
                vec![],
                vec![("aaa", undrawn), ("attack", weapon("enemy.burst"))],
            )
        } else {
            graph(
                "strike",
                vec![("strike", striking("other"))],
                vec![],
                vec![("other", undrawn), ("volley", weapon("enemy.burst"))],
            )
        };
        assert_eq!(
            attack_index(&replacement, "attack"),
            moved.then_some(1),
            "fixture: moved {moved}"
        );
        let mut reg = EntityRegistry::new();
        let mut runtime = AiRuntime::deciding_every_tick();
        let pawn = spawn_player(&mut reg, player_spot());
        let shooter = spawn_at(&mut reg, 0, &burst_shooter(), "strike");
        assert_eq!(
            projectile_shots(&mut reg, &mut runtime, &descriptors, 1),
            1,
            "moved {moved}: fixture: the burst starts"
        );
        assert_eq!(runtime.weapons.executing_attack(shooter), Some("attack"));

        let mut brain = reg
            .get_component::<BrainComponent>(shooter)
            .unwrap()
            .clone();
        brain.graph = std::sync::Arc::new(replacement);
        reg.set_component(shooter, brain.clone()).unwrap();
        runtime
            .programs
            .sync(&reg, &descriptors, 0, &mut HashSet::new());
        // The brain as compute leaves it after a reseat.
        assert!(brain.reseat_to_initial(), "fixture: moved {moved}");
        brain.attack_turns.clear();
        let target = TargetPawn {
            entity: pawn,
            position: player_spot(),
            life: 0,
        };
        let mut outcome = engaged_outcome(shooter, attacker_spot(0), brain, target);
        outcome.graph_reseated = true;
        crate::attack_turns::arbitrate_attack_turns(
            &mut [outcome],
            &[],
            &runtime.programs,
            &mut runtime.turns,
            &mut runtime.weapons,
        );
        assert_eq!(
            runtime.weapons.executing_attack(shooter),
            None,
            "moved {moved}: the reseat stops the burst"
        );
    }
}

// An invalid-path reseat keeps the graph and ends every turn, so it stops an
// undrawn burst too, though an undrawn attack may fire holding no turn.
// Regression: the reseat spared the ended-turn rule and the name check spared
// the undrawn attack, so its burst ran on past the reseat.
#[test]
fn invalid_path_reseat_mid_burst_cancels_an_undrawn_execution() {
    let descriptors = [burst_weapon("enemy.burst", 3, 64.0, 160.0)];
    let shooter_graph = graph(
        "strike",
        vec![("strike", striking("attack"))],
        vec![],
        vec![("attack", drawing(weapon("enemy.burst"), vec![]))],
    );
    let mut reg = EntityRegistry::new();
    let mut runtime = AiRuntime::deciding_every_tick();
    let pawn = spawn_player(&mut reg, player_spot());
    let shooter = spawn_at(&mut reg, 0, &shooter_graph, "strike");
    assert_eq!(
        projectile_shots(&mut reg, &mut runtime, &descriptors, 1),
        1,
        "fixture: the burst starts"
    );
    assert_eq!(runtime.weapons.executing_attack(shooter), Some("attack"));

    // The brain as compute leaves it after reseating an invalid path.
    let mut brain = reg
        .get_component::<BrainComponent>(shooter)
        .unwrap()
        .clone();
    brain.active_activity_path_len = 0;
    assert!(
        !brain.has_valid_active_path(),
        "fixture: the path is invalid"
    );
    assert!(brain.reseat_to_initial());
    brain.attack_turns.clear();
    let target = TargetPawn {
        entity: pawn,
        position: player_spot(),
        life: 0,
    };
    let mut outcome = engaged_outcome(shooter, attacker_spot(0), brain, target);
    outcome.graph_reseated = true;
    crate::attack_turns::arbitrate_attack_turns(
        &mut [outcome],
        &[],
        &runtime.programs,
        &mut runtime.turns,
        &mut runtime.weapons,
    );
    assert_eq!(
        runtime.weapons.executing_attack(shooter),
        None,
        "the reseat stops the undrawn burst"
    );
}
