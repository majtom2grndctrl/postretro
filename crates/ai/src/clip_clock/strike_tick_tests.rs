// Strike attacks through the real fixed tick: the bodies a sweep meets after
// the tick has moved them, and a swing beside whatever its NPC wields.
// See: context/lib/entity_model.md §7c

use super::*;
use postretro_foundation::{AttackParams, StrikeDescriptor};

const BLADE: &str = "equipment.blade";
const DAMAGE: f32 = 8.0;
/// In reach of an enemy at the scene's first slot, off to its target's side.
const IN_ARC: Vec3 = Vec3::new(1.4, 0.0, -0.9);
const FAR: Vec3 = Vec3::new(9.0, 0.0, 0.0);

fn strike(damage: f32) -> StrikeDescriptor {
    serde_json::from_value(json!({ "name": "claw", "arc": 90, "reach": 2, "damage": damage }))
        .unwrap()
}

fn swinging(damage: f32) -> AttackParams {
    AttackParams {
        strike: Some(Box::new(strike(damage))),
        damage: None,
        max_range: None,
        ..contact_attack(0.0)
    }
}

fn stand(scene: &mut Scene, body: EntityId) {
    let hitbox = Hitbox {
        half_extents: Vec3::new(0.2, 0.9, 0.2),
        offset: Vec3::ZERO,
    };
    set_enemy_hitbox(&mut scene.reg, body, hitbox);
}

fn health(scene: &Scene, body: EntityId) -> f32 {
    player_hp(&scene.reg, body)
}

fn attacks_in(events: &TickEvents) -> usize {
    events
        .ai
        .iter()
        .filter(|event| event.address.as_deref() == Some(ENEMY_ATTACK_EVENT))
        .count()
}

// ---------------------------------------------------------------------------
// The bodies a sweep meets
// ---------------------------------------------------------------------------

/// One enemy that swings once, on its first tick, and its player in reach.
fn one_swing() -> (Scene, EntityId) {
    let graph = clip_graph(
        "jab",
        vec![("jab", act("idle", Some(untimed(JAB))))],
        vec![],
        vec![(JAB, swinging(DAMAGE))],
    );
    let mut scene = Scene::new(vec![]);
    let enemy = scene.spawn(0, &graph, "jab");
    let pawn = scene.pawn;
    stand(&mut scene, enemy);
    stand(&mut scene, pawn);
    (scene, enemy)
}

#[test]
fn a_swing_meets_bodies_where_the_rest_of_its_tick_left_them() {
    // Moved in, or away, by an effect that runs after the AI has chosen.
    let (mut scene, enemy) = one_swing();
    let pawn = scene.pawn;
    let mover = spawn_player(&mut scene.reg, FAR);
    stand(&mut scene, mover);
    let events = full_tick_with_after_ai_effect(&mut scene, vec![], |registry| {
        set_enemy_position(registry, mover, IN_ARC);
        set_enemy_position(registry, pawn, FAR);
    });
    assert_eq!(health(&scene, mover), 100.0 - DAMAGE, "displaced into it");
    assert_eq!(health(&scene, pawn), 100.0, "displaced out of it");
    let shooters: Vec<_> = events.weapon.iter().map(|cue| cue.shooter).collect();
    assert_eq!(shooters, [Some(enemy)], "its one impact cue names it");

    // Spawned.
    let (mut scene, _) = one_swing();
    let mut spawned = None;
    full_tick_with_after_ai_effect(&mut scene, vec![], |registry| {
        let body = spawn_player(registry, IN_ARC);
        set_enemy_hitbox(
            registry,
            body,
            Hitbox {
                half_extents: Vec3::new(0.2, 0.9, 0.2),
                offset: Vec3::ZERO,
            },
        );
        spawned = Some(body);
    });
    assert_eq!(health(&scene, spawned.unwrap()), 100.0 - DAMAGE, "spawned");

    // Dead.
    let (mut scene, _) = one_swing();
    let corpse = spawn_player(&mut scene.reg, IN_ARC);
    stand(&mut scene, corpse);
    full_tick_with_after_ai_effect(&mut scene, vec![], |registry| {
        let mut health = registry
            .get_component::<HealthComponent>(corpse)
            .unwrap()
            .clone();
        health.current = 0.0;
        registry.set_component(corpse, health).unwrap();
    });
    let health = scene.reg.get_component::<HealthComponent>(corpse).unwrap();
    assert!(health.contributor_ledger.entries().is_empty(), "dead");
}

#[test]
fn a_swing_meets_a_body_steering_carried_into_it_this_tick() {
    let rest = || clip_graph("rest", vec![("rest", act("idle", None))], vec![], vec![]);
    for carried in [false, true] {
        let (mut scene, _) = one_swing();
        let body = scene.spawn(1, &rest(), "rest");
        stand(&mut scene, body);
        set_crossfire_faction(
            &mut scene.reg,
            body,
            postretro_entities::PLAYER_FACTION_INDEX,
        );
        // A metre past the reach, carried a metre and a half toward it.
        set_enemy_position(&mut scene.reg, body, Vec3::new(3.2, 0.0, -0.3));
        if carried {
            scene.set_agent(body, |agent| {
                agent.knockback_velocity = Vec3::new(-1.5 / DT, 0.0, 0.0);
            });
        }
        let before = health(&scene, body);
        full_tick(&mut scene, vec![]);
        assert_eq!(health(&scene, body) < before, carried, "carried {carried}");
    }
}

// ---------------------------------------------------------------------------
// Beside what the NPC wields
// ---------------------------------------------------------------------------

/// The scene's enemy swinging `attack` on every leaf of a graph that swaps
/// leaves every 50 ms, wielding a rifle and carrying a pistol and a blade.
fn armed(attack: AttackParams) -> (Scene, EntityId) {
    let swing = || act("idle", Some(untimed(JAB)));
    let swap = |to| vec![edge(to, after_ms(50.0))];
    let graph = clip_graph(
        "idle",
        vec![("idle", swing()), ("again", swing())],
        vec![("idle", swap("again")), ("again", swap("idle"))],
        vec![(JAB, attack)],
    );
    let (mut scene, enemy) = switch_scene(&graph, &[], 200, 200, false);
    let mut blade = projectile_weapon_descriptor(BLADE, 2.0, 3.0, 0.0);
    blade.weapon = swinging(3.0).built_in_weapon();
    let weapon = blade.weapon.as_mut().unwrap();
    (weapon.lower_ms, weapon.raise_ms) = (200, 200);
    scene.descriptors.insert(0, blade);
    let carried = vec![FIRST.to_string(), NEXT.to_string(), BLADE.to_string()];
    let owner = scene.descriptors.last_mut().unwrap();
    owner.equipment = Some(vec![
        serde_json::from_value(json!({ "set": { "name": "kit", "weapons": carried } })).unwrap(),
    ]);
    scene
        .reg
        .install_npc_equipment(
            enemy,
            NpcEquipmentItems {
                carried_weapons: carried,
                wielded_weapon: Some(FIRST.into()),
                ..Default::default()
            },
            NpcEquipmentSpawn {
                draw_seed: 1,
                key: None,
                spawner: None,
            },
        )
        .unwrap();
    let pawn = scene.pawn;
    stand(&mut scene, enemy);
    stand(&mut scene, pawn);
    (scene, enemy)
}

/// Run 60 full ticks, asking for `weapon` ahead of the tenth: for each phase of
/// the switch, whether a swing started in it.
fn swings_through_a_switch(
    scene: &mut Scene,
    enemy: EntityId,
    weapon: &str,
) -> [(&'static str, bool); 4] {
    let mut seen = [
        ("before", false),
        ("lowering", false),
        ("raising", false),
        ("after", false),
    ];
    for tick in 0..60 {
        let requests = if tick == 10 {
            vec![wield(enemy, weapon)]
        } else {
            vec![]
        };
        let swung = attacks_in(&full_tick(scene, requests)) > 0;
        let stage = match phase(scene, enemy) {
            Some(NpcEquipmentSwitchPhase::Lowering) => 1,
            Some(NpcEquipmentSwitchPhase::Raising) => 2,
            _ if hand(scene, enemy) == weapon => 3,
            _ => 0,
        };
        seen[stage].1 |= swung;
    }
    seen
}

#[test]
fn a_strike_swings_whatever_is_wielded_and_through_a_switch() {
    let capture = LogCapture::start();
    let (mut scene, enemy) = armed(swinging(DAMAGE));
    let seen = swings_through_a_switch(&mut scene, enemy, NEXT);
    assert!(seen.iter().all(|(_, swung)| *swung), "{seen:?}");
    let warnings: Vec<String> = capture
        .records()
        .into_iter()
        .filter(|record| record.level <= Level::Warn && record.message.contains(JAB))
        .map(|record| record.message)
        .collect();
    assert!(warnings.is_empty(), "nothing is missing: {warnings:?}");
}

#[test]
fn a_carried_melee_weapon_swings_only_while_wielded() {
    let attack = AttackParams {
        strike: None,
        weapon: Some(BLADE.to_string()),
        damage: None,
        max_range: None,
        cooldown_ms: None,
        ..contact_attack(0.0)
    };
    let (mut scene, enemy) = armed(attack);
    let seen = swings_through_a_switch(&mut scene, enemy, BLADE);
    assert_eq!(
        seen,
        [
            ("before", false),
            ("lowering", false),
            ("raising", false),
            ("after", true)
        ]
    );
    let pawn = scene
        .reg
        .get_component::<HealthComponent>(scene.pawn)
        .unwrap();
    let sources: Vec<&str> = pawn
        .contributor_ledger
        .entries()
        .iter()
        .map(|entry| entry.source_id.as_str())
        .collect();
    assert_eq!(sources, [BLADE], "the weapon's own name");
}

// Switching a carried melee weapon away ends the swing it has open: whom it
// struck stays struck, and a body that steps in afterwards is not.
#[test]
fn a_melee_weapon_switched_away_mid_window_strikes_no_one_more() {
    let attack = AttackParams {
        strike: None,
        weapon: Some(BLADE.to_string()),
        damage: None,
        max_range: None,
        cooldown_ms: None,
        ..contact_attack(0.0)
    };
    for switches in [false, true] {
        let (mut scene, enemy) = armed(attack.clone());
        let mut long = swinging(3.0);
        long.cooldown_ms = Some(9000.0);
        long.strike.as_mut().unwrap().window =
            serde_json::from_value(json!({ "startMs": 0, "endMs": 400 })).unwrap();
        let blade = scene.descriptors[0].weapon.as_mut().unwrap();
        blade.primary = long.built_in_weapon().unwrap().primary;
        let late = spawn_player(&mut scene.reg, FAR);
        stand(&mut scene, late);
        let mut requests = vec![wield(enemy, BLADE)];
        let started =
            (0..60).any(|_| attacks_in(&full_tick(&mut scene, std::mem::take(&mut requests))) > 0);
        assert!(started, "fixture: it swings the blade");
        let struck = health(&scene, scene.pawn);
        assert!(struck < 100.0, "fixture: at its target");

        for tick in 0..20 {
            let requests = if switches && tick == 2 {
                vec![wield(enemy, FIRST)]
            } else {
                vec![]
            };
            if tick == 6 {
                set_enemy_position(&mut scene.reg, late, IN_ARC);
            }
            full_tick(&mut scene, requests);
        }
        assert_eq!(health(&scene, scene.pawn), struck, "once");
        assert_eq!(health(&scene, late) < 100.0, !switches, "{switches}");
    }
}
