// Death, a downed state and a revival, each landing on a flinch.
// See: context/lib/entity_model.md §7c

use super::*;
use postretro_entities::{LifeStatesDescriptor, NpcBody, NpcLifeStateProfile};

/// A living state and a downed one.
fn life_states() -> LifeStatesDescriptor {
    let profile = |body| NpcLifeStateProfile {
        body,
        ..Default::default()
    };
    LifeStatesDescriptor {
        initial: "living".into(),
        states: BTreeMap::new(),
        rejoin: BTreeMap::new(),
        npc_states: Arc::new(BTreeMap::from([
            ("living".into(), profile(NpcBody::Living)),
            ("down".into(), profile(NpcBody::Down)),
        ])),
        state_ids: Arc::new(BTreeMap::from([("living".into(), 0), ("down".into(), 1)])),
        table_revision: 1,
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Revival {
    ImmediateHeal,
    DeferredHeal,
    Grant,
    LifeState,
}

fn stop(scene: &mut Scene, enemy: EntityId, revival: Revival) {
    match revival {
        Revival::LifeState => {
            assert!(scene.reg.enter_npc_life_state(enemy, "down"));
        }
        _ => set_hp(&mut scene.reg, enemy, 0.0),
    }
}

fn revive(scene: &mut Scene, enemy: EntityId, revival: Revival) {
    let reg = &mut scene.reg;
    match revival {
        Revival::ImmediateHeal => crate::impact_effects::set_health(reg, enemy, 25.0, None),
        Revival::DeferredHeal => {
            crate::impact_effects::set_health(reg, enemy, 25.0, Some(1.0));
            crate::impact_effects::tick_deferred_effects(reg, DT);
        }
        Revival::Grant => {
            let _ = postretro_entities::components::grant::grant_health(reg, enemy, 25.0);
        }
        Revival::LifeState => {
            assert!(reg.enter_npc_life_state(enemy, "living"));
        }
    }
}

// Its target steps into reach as it comes back, so it strikes on the first
// tick it may.
#[test]
fn a_revived_enemy_drops_its_flinch() {
    const STOPPED: usize = AT + 4;
    const BACK: usize = AT + 10;
    for revival in [
        Revival::ImmediateHeal,
        Revival::DeferredHeal,
        Revival::Grant,
        Revival::LifeState,
    ] {
        for death_clip in [true, false] {
            let label = format!("{revival:?}, death clip {death_clip}");
            let mut scene = Scene::new(long_specs());
            let pawn = scene.pawn;
            set_enemy_position(&mut scene.reg, pawn, Vec3::new(9.0, 0.0, 0.0));
            let graph = clip_graph(
                "jab",
                vec![("jab", act("idle", Some(untimed(JAB))))],
                vec![],
                vec![(JAB, contact_attack(10.0))],
            );
            let enemy = scene.spawn(0, &graph, "jab");
            let block = life_states();
            scene.reg.bind_npc_life_states(enemy, Some(&block), None);
            let mut log = Vec::new();
            let hits = scene.hits_with(BACK + 3, |scene, tick| {
                if tick > 0 {
                    log.push(seen(scene, enemy));
                }
                if tick == AT {
                    scene.switch(enemy, "reel");
                }
                if tick == STOPPED {
                    stop(scene, enemy, revival);
                    if death_clip {
                        scene.switch(enemy, "death");
                    }
                }
                if tick == BACK {
                    revive(scene, enemy, revival);
                    set_enemy_position(&mut scene.reg, pawn, player_spot());
                    assert_eq!(scene.brain(enemy).clip_clock.flinch, None, "{label}");
                }
            });
            log.push(seen(&scene, enemy));
            let down = if death_clip { "death" } else { "reel" };
            assert_draws(&log, STOPPED..BACK, down, &label);
            assert_draws(&log, BACK..BACK + 3, "idle", &label);
            assert!(log[BACK..].iter().all(|seen| !seen.flinching), "{label}");
            assert_eq!(hits, vec![BACK + 1], "{label}: the tick after the redraw");
        }
    }
}

/// A flinch may already be playing when the enemy goes down: `reel` from
/// [`AT`] when `flinching`, then `down` runs ahead of tick 12.
fn after_going_down(
    flinching: bool,
    mut down: impl FnMut(&mut Scene, EntityId),
) -> (Vec<Seen>, usize) {
    const DOWN: usize = 12;
    let (mut scene, enemy) = idle_scene(long_specs());
    let log = run(&mut scene, enemy, 70, |scene, tick| {
        if flinching && tick == AT {
            scene.switch(enemy, "reel");
        }
        if tick == DOWN {
            down(scene, enemy);
            let health = scene.reg.get_component::<HealthComponent>(enemy).unwrap();
            assert_eq!(health.current, 25.0, "fixture: healed");
        }
    });
    (log, DOWN)
}

// The heal is the moment the enemy comes back: what played before it belonged
// to the body, and what plays after it is a flinch.
#[test]
fn heal_and_reaction_on_the_killing_hit_read_in_order() {
    for flinching in [false, true] {
        // A policy on the killing hit heals it, then plays a reaction.
        let mut policies = ImpactPolicyRuntime::new(ScriptCtx::new());
        policies.replace_global_events(vec![ImpactEventDescriptor {
            id: "phoenix".to_string(),
            is_override: false,
            levels: Vec::new(),
            filter_tag: Some("phoenix".to_string()),
            policy: vec![
                serde_json::json!({
                    "primitive": "setHealth",
                    "target": "@impact.target",
                    "args": { "value": { "op": "const", "value": 25.0 } },
                }),
                serde_json::json!({
                    "primitive": "playAnim",
                    "target": "@impact.target",
                    "args": { "clip": REACTION },
                }),
            ],
        }]);
        let (log, hit) = after_going_down(flinching, |scene, enemy| {
            scene
                .reg
                .set_tags(enemy, vec!["phoenix".to_string()])
                .unwrap();
            apply_damage_with_context(
                &mut scene.reg,
                enemy,
                &DamagePayload {
                    amount: 500.0,
                    impulse: Vec3::ZERO,
                    damage_type: None,
                },
                DamageContext::new("test.weapon", DamageProducer::InTick),
            );
            policies.evaluate_pending_in_registry(&mut scene.reg);
        });
        let ends = hit + REACTION_TICKS;
        assert_draws(&log, hit..ends, REACTION, "played after the heal");
        assert_draws(&log, ends..70, "idle", "to its own end");

        // The reaction first, as a killing hit's own policy before a later
        // effect heals it.
        let (log, hit) = after_going_down(flinching, |scene, enemy| {
            set_hp(&mut scene.reg, enemy, 0.0);
            let _ = crate::impact_effects::play_animation(&mut scene.reg, enemy, REACTION);
            crate::impact_effects::set_health(&mut scene.reg, enemy, 25.0, None);
        });
        assert_draws(&log, hit..70, "idle", "played before the heal");
    }
}

// An earlier enemy's strike can stop this one and bring it back inside the
// apply that already holds its outcome, a redraw owed there or not.
// Regression: with a redraw owed, the death clip read as a reaction.
#[test]
fn an_enemy_killed_and_revived_mid_apply_drops_the_switch_made_between() {
    for owes_redraw in [false, true] {
        let mut scene = Scene::new(long_specs());
        let striker = clip_graph(
            "wait",
            vec![
                ("wait", act("idle", None)),
                ("strike", act("idle", Some(untimed("slam")))),
            ],
            vec![],
            vec![("slam", contact_attack(10_000.0))],
        );
        let striker = scene.spawn(0, &striker, "wait");
        let enemy = scene.spawn(1, &standing(act("idle", None)), "only");
        let mut struck = false;
        for tick in 0..8 {
            if tick == AT {
                scene.enter(striker, "strike");
                if owes_redraw {
                    postretro_entities::components::brain::note_replaced_mesh(
                        &mut scene.reg,
                        enemy,
                    );
                }
            }
            scene.tick_with_impact(|reg| {
                struck = true;
                set_hp(reg, enemy, 0.0);
                let _ = switch_animation_state(reg, enemy, "death");
                crate::impact_effects::set_health(reg, enemy, 25.0, None);
            });
            assert_eq!(struck, tick >= AT, "fixture: tick {tick}");
            let seen = seen(&scene, enemy);
            assert_eq!(
                (seen.drawn.as_str(), seen.flinching),
                ("idle", false),
                "owes a redraw {owes_redraw}, tick {tick}"
            );
        }
    }
}
