use postretro_entities::{ImpactEventDescriptor, ScriptCtx};
use serde_json::{Value, json};

use super::*;
use crate::impact_policy::ImpactPolicyRuntime;

mod provisional_recovery;

fn declare_states(ctx: &ScriptCtx) -> LifeStatesDescriptor {
    let mut data = ctx.data_registry.borrow_mut();
    data.default_npc_life_states = Some(states(0, 1, 2));
    data.rebuild_life_state_table();
    data.default_npc_life_states.clone().unwrap()
}

fn policy(id: &str, tag: &str, rows: Vec<Value>) -> ImpactEventDescriptor {
    ImpactEventDescriptor {
        id: id.into(),
        is_override: false,
        levels: Vec::new(),
        filter_tag: Some(tag.into()),
        policy: rows,
    }
}

fn set_state(state: &str) -> Value {
    json!({"primitive":"setLifeState","target":"@impact.target","args":{"state":state}})
}

fn in_state(state: &str) -> Value {
    json!({"op":"input", "name":format!("@impact.target.inLifeState:{state}")})
}

fn despawn_now() -> Value {
    json!({"primitive":"despawn", "target":"@impact.target","args":{}})
}

// Regression: raw `after_ms` was ignored, making delayed NPC states immediate.
#[test]
fn npc_life_state_raw_after_ms_preserves_immediate_zero_and_positive_delays() {
    for delay_ms in [None, Some(0), Some(3000)] {
        let ctx = ScriptCtx::new();
        let block = declare_states(&ctx);
        let id = spawn(&mut ctx.registry.borrow_mut(), Some(&block));
        let mut effect = set_state("down");
        if let Some(delay_ms) = delay_ms {
            effect["args"]["after_ms"] = json!(delay_ms);
        }
        let capture = LogCapture::start();
        let mut impact = ImpactPolicyRuntime::new(ctx.clone());
        impact.replace_global_events(vec![policy("delayed-down", "wave", vec![effect])]);

        let mut registry = ctx.registry.borrow_mut();
        hit(&mut registry, id, 1.0);
        impact.evaluate_pending_in_registry(&mut registry);
        if delay_ms.is_none() {
            assert_eq!(drain_states(&mut registry), ["down"]);
        } else {
            assert_eq!(
                registry.npc_life_state_id(id),
                block.state_ids.get("alive").copied()
            );
            assert!(drain_states(&mut registry).is_empty());
            if delay_ms == Some(3000) {
                tick_deferred_effects(&mut registry, 2.0);
                assert_eq!(
                    registry.npc_life_state_id(id),
                    block.state_ids.get("alive").copied()
                );
                assert!(drain_states(&mut registry).is_empty());
                tick_deferred_effects(&mut registry, 1.0);
            } else {
                tick_deferred_effects(&mut registry, 0.0);
            }
            assert_eq!(drain_states(&mut registry), ["down"]);
        }
        assert_eq!(
            registry.npc_life_state_id(id),
            block.state_ids.get("down").copied()
        );
        capture.assert_nothing_above(log::Level::Info);
    }
}

#[test]
fn npc_life_state_reads_the_snapshot_and_missing_names_fail_the_policy_bind() {
    let ctx = ScriptCtx::new();
    let mut block = declare_states(&ctx);
    std::sync::Arc::make_mut(&mut block.npc_states).remove("solid");
    std::sync::Arc::make_mut(&mut block.state_ids).remove("solid");
    let id = spawn(&mut ctx.registry.borrow_mut(), Some(&block));
    let capture = LogCapture::start();
    let mut impact = ImpactPolicyRuntime::new(ctx.clone());
    let write_health = |value| {
        json!({
            "primitive":"setHealth", "target":"@impact.target",
            "args":{"value":{"op":"const","value":value}}
        })
    };
    impact.replace_global_events(vec![
        policy(
            "step-down",
            "wave",
            vec![
                json!({"when":in_state("alive"),"do":[set_state("down")]}),
                json!({"when":in_state("down"),"do":[write_health(8)]}),
                json!({"when":in_state("solid"),"do":[write_health(10)]}),
            ],
        ),
        policy(
            "missing-state",
            "wave",
            vec![json!({
                "when":in_state("unregistered"),"do":[write_health(10)],
            })],
        ),
    ]);
    capture.assert_logged(
        log::Level::Warn,
        "policy `missing-state` was skipped during bind",
    );
    capture.assert_logged(log::Level::Error, "unknown life state `unregistered`");
    let mut r = ctx.registry.borrow_mut();
    hit(&mut r, id, 3.0);
    impact.evaluate_pending_in_registry(&mut r);
    assert_eq!(health(&r, id), 7.0);
    assert_eq!(drain_states(&mut r), ["down"]);

    hit(&mut r, id, 3.0);
    impact.evaluate_pending_in_registry(&mut r);
    assert_eq!(health(&r, id), 8.0);
    assert!(drain_states(&mut r).is_empty());

    write(&mut r, id, "dead", None);
    hit(&mut r, id, 3.0);
    impact.evaluate_pending_in_registry(&mut r);
    assert_eq!(health(&r, id), 5.0);
    assert_eq!(drain_states(&mut r), ["dead"]);
}

#[test]
fn npc_deferred_state_removed_by_reload_warns_at_landing() {
    let mut r = EntityRegistry::new();
    let block = states(0, 1, 2);
    let id = spawn(&mut r, Some(&block));
    write(&mut r, id, "solid", Some(3000.0));
    let mut changed = states(4, 5, 6);
    std::sync::Arc::make_mut(&mut changed.npc_states).remove("solid");
    std::sync::Arc::make_mut(&mut changed.state_ids).remove("solid");
    let capture = LogCapture::start();
    r.bind_npc_life_states(id, Some(&changed), Some("alive"));
    assert!(capture.records().is_empty());
    tick_deferred_effects(&mut r, 3.0);
    assert_eq!(r.npc_life_state_id(id), Some(4));
    assert!(drain_states(&mut r).is_empty());
    assert!(
        capture
            .records()
            .iter()
            .any(|record| { record.message.contains("does not declare state `solid`") })
    );
}

#[test]
fn npc_corpse_revival_preserves_progress_and_eviction_clears_pending_revive() {
    for budget in [0, 1] {
        let mut r = EntityRegistry::new();
        r.set_mod_corpse_budget(Some(budget));
        let id = spawn(&mut r, Some(&states(0, 1, 2)));
        let mut progress = init_progress(&r, &[("wave", "wave-clear")]);
        hit(&mut r, id, 10.0);
        write(&mut r, id, "down", Some(500.0));
        apply_effect(
            &mut r,
            id,
            &ImpactEffect::SetHealth {
                value: 10.0,
                after_ms: Some(3000.0),
            },
        );
        write(&mut r, id, "alive", Some(3000.0));

        assert!(sweep(&mut r, &mut progress, None).is_empty());
        assert_eq!(r.npc_body(id), NpcBody::Living);
        assert_eq!(r.counted_corpse_count(), 0);
        tick_deferred_effects(&mut r, 0.5);
        assert!(sweep(&mut r, &mut progress, None).is_empty());
        assert_eq!(r.npc_body(id), NpcBody::Down);
        assert_eq!(r.counted_corpse_count(), 0);

        write(&mut r, id, "dead", None);
        assert_eq!(sweep(&mut r, &mut progress, None), ["wave-clear"]);
        assert_eq!(r.counted_corpse_count(), budget as usize);
        run_end_of_frame_removal_pass(&mut r, |removal| {
            assert_eq!(removal.entity, id);
            assert!(removal.report_to_progress(&mut progress).is_empty());
        });
        tick_deferred_effects(&mut r, 2.5);
        assert!(sweep(&mut r, &mut progress, None).is_empty());
        assert_eq!(r.counted_corpse_count(), 0);
        if budget == 0 {
            assert!(!r.exists(id));
            assert_eq!(drain_states(&mut r), ["down", "dead"]);
        } else {
            assert_eq!(r.npc_life_state_id(id), Some(0));
            assert_eq!(health(&r, id), 10.0);
            assert_eq!(drain_states(&mut r), ["down", "dead", "alive"]);
            write(&mut r, id, "dead", None);
            assert!(sweep(&mut r, &mut progress, None).is_empty());
        }
    }
}

#[test]
fn npc_level_teardown_drops_queued_revives_entries_and_corpse_ages() {
    let mut r = EntityRegistry::new();
    let table = states(0, 1, 2);
    let [alive, down, corpse] = [(); 3].map(|_| spawn(&mut r, Some(&table)));
    hit(&mut r, alive, 10.0);
    hit(&mut r, down, 10.0);
    write(&mut r, down, "down", None);
    write(&mut r, down, "alive", Some(3000.0));
    write(&mut r, corpse, "dead", None);
    let mut progress = init_progress(&r, &[("wave", "wave-clear")]);
    assert!(sweep(&mut r, &mut progress, None).is_empty());
    assert_eq!(r.counted_corpse_count(), 1);

    let capture = LogCapture::start();
    r.clear_for_level_unload();
    tick_deferred_effects(&mut r, 3.0);
    assert!([alive, down, corpse].into_iter().all(|id| !r.exists(id)));
    assert!(r.take_active_deferred_effects().is_empty());
    assert!(r.take_npc_death_order().is_empty());
    assert_eq!(r.counted_corpse_count(), 0);
    assert!(drain_states(&mut r).is_empty());
    assert!(capture.records().is_empty());
}

#[test]
fn breakable_wreckage_counts_only_at_removal_and_remains_revivable() {
    let mut r = EntityRegistry::new();
    r.set_mod_corpse_budget(Some(0));
    let [timed, lingering, repaired] = ["timed", "lingering", "repaired"].map(|tag| {
        let id = r.try_spawn(Transform::default(), &[tag.into()]).unwrap();
        r.set_component(
            id,
            HealthComponent::from_descriptor(&HealthDescriptor {
                max: 10.0,
                ..Default::default()
            }),
        )
        .unwrap();
        hit(&mut r, id, 10.0);
        id
    });
    let mut progress = init_progress(
        &r,
        &[
            ("timed", "timed-gone"),
            ("lingering", "lingering-gone"),
            ("repaired", "repaired-gone"),
        ],
    );
    apply_effect(
        &mut r,
        timed,
        &ImpactEffect::Despawn {
            after_ms: Some(2000.0),
        },
    );

    let capture = LogCapture::start();
    assert!(sweep(&mut r, &mut progress, None).is_empty());
    assert_eq!(r.counted_corpse_count(), 0);
    apply_effect(
        &mut r,
        repaired,
        &ImpactEffect::SetHealth {
            value: 10.0,
            after_ms: None,
        },
    );
    assert_eq!(health(&r, repaired), 10.0);

    tick_deferred_effects(&mut r, 1.0);
    assert!(sweep(&mut r, &mut progress, None).is_empty());
    assert!(!r.is_leaving_frame(timed));
    tick_deferred_effects(&mut r, 1.0);
    assert!(sweep(&mut r, &mut progress, None).is_empty());

    let mut fired = Vec::new();
    run_end_of_frame_removal_pass(&mut r, |removal| {
        assert_eq!(removal.entity, timed);
        fired.extend(removal.report_to_progress(&mut progress));
    });
    assert_eq!(fired, ["timed-gone"]);
    assert!(!r.exists(timed));
    assert_eq!(health(&r, lingering), 0.0);
    assert_eq!(health(&r, repaired), 10.0);
    assert_eq!(r.counted_corpse_count(), 0);
    assert!(capture.records().is_empty());
}

#[test]
fn npc_present_state_decides_immediate_despawn_credit_in_both_impact_drains() {
    for producer in [DamageProducer::InTick, DamageProducer::AppDrain] {
        for (rows, eligible, warns) in [
            ("despawn-first", true, false),
            ("corpse-first", true, false),
            ("no-state", false, true),
        ] {
            let ctx = ScriptCtx::new();
            let table = declare_states(&ctx);
            let id = spawn(&mut ctx.registry.borrow_mut(), Some(&table));
            let mut impact = ImpactPolicyRuntime::new(ctx.clone());
            let rows_json = match rows {
                "despawn-first" => vec![
                    json!({"do":[despawn_now()]}),
                    json!({"do":[set_state("dead")]}),
                ],
                "corpse-first" => vec![json!({"do":[set_state("dead"), despawn_now()]})],
                _ => vec![json!({"do":[despawn_now()]})],
            };
            impact.replace_global_events(vec![policy("death", "wave", rows_json)]);
            let mut r = ctx.registry.borrow_mut();
            let mut progress = init_progress(&r, &[("wave", "wave-clear")]);
            let capture = LogCapture::start();
            let amount = if eligible { 1.0 } else { 10.0 };
            assert!(apply_damage_with_context(
                &mut r,
                id,
                &DamagePayload {
                    amount,
                    impulse: Vec3::ZERO,
                    damage_type: None
                },
                DamageContext::new("test", producer),
            ));
            impact.evaluate_pending_in_registry(&mut r);
            let mut fired = if producer == DamageProducer::InTick {
                sweep(&mut r, &mut progress, None)
            } else {
                Vec::new()
            };
            assert_eq!(r.counted_corpse_count(), 0);
            r.set_tags(id, vec!["changed".into()]).unwrap();
            run_end_of_frame_removal_pass(&mut r, |removal| {
                assert_eq!(removal.is_kill(), eligible);
                fired.extend(removal.report_to_progress(&mut progress));
            });
            let entries = r.take_npc_life_state_entries();
            if eligible {
                assert_eq!(fired, ["wave-clear"]);
                assert_eq!(entries.len(), 1);
                assert_eq!(entries[0].tags, ["wave"]);
            } else {
                assert!(fired.is_empty());
                assert!(entries.is_empty());
            }
            assert_eq!(
                capture
                    .records()
                    .iter()
                    .any(|record| record.message.contains("without a corpse life state")),
                warns
            );
        }
    }
}

#[test]
fn npc_undeclared_removals_warn_once_and_keep_credit_from_a_previous_corpse() {
    use postretro_entities::provenance::{DescriptorProvenance, DescriptorSpawnPath};

    for case in [
        "alive",
        "down",
        "deferred-zero",
        "previous-corpse",
        "stateless",
    ] {
        let mut r = EntityRegistry::new();
        let table = states(0, 1, 2);
        let actors = [(); 2].map(|_| {
            let id = spawn(&mut r, (case != "stateless").then_some(&table));
            r.set_component(
                id,
                DescriptorProvenance {
                    canonical_name: "sentry".into(),
                    owned_components: Default::default(),
                    map_overrides: Default::default(),
                    spawn_path: DescriptorSpawnPath::MapPlacement,
                },
            )
            .unwrap();
            id
        });
        let mut progress = init_progress(&r, &[("wave", "wave-clear")]);
        let capture = LogCapture::start();
        for id in actors {
            hit(&mut r, id, 10.0);
            if case == "down" {
                write(&mut r, id, "down", None);
            } else if case == "previous-corpse" {
                write(&mut r, id, "dead", None);
            }
        }
        if case == "previous-corpse" {
            assert_eq!(sweep(&mut r, &mut progress, None), ["wave-clear"]);
            for id in actors {
                write(&mut r, id, "alive", None);
            }
        }
        drain_states(&mut r);
        for id in actors {
            apply_effect(&mut r, id, &ImpactEffect::Despawn { after_ms: None });
            if case == "deferred-zero" {
                write(&mut r, id, "dead", Some(0.0));
            }
        }
        tick_deferred_effects(&mut r, 1.0 / 60.0);
        if case != "stateless" {
            assert!(sweep(&mut r, &mut progress, None).is_empty());
        }
        let mut fired = Vec::new();
        run_end_of_frame_removal_pass(&mut r, |removal| {
            assert_eq!(removal.is_kill(), case == "stateless", "{case}");
            fired.extend(removal.report_to_progress(&mut progress));
        });
        assert_eq!(fired.len(), usize::from(case == "stateless"), "{case}");
        assert_eq!(r.counted_corpse_count(), 0);
        assert!(drain_states(&mut r).is_empty());
        let warning = "without a corpse life state";
        if case == "stateless" {
            capture.assert_not_logged(log::Level::Warn, warning);
        } else {
            capture.assert_logged_once(log::Level::Warn, warning);
            capture.assert_logged(log::Level::Warn, "sentry");
        }
    }
}

#[test]
fn npc_provisional_deaths_cancel_before_start_and_end_of_tick_sweeps() {
    let mut r = EntityRegistry::new();
    let table = states(0, 1, 2);
    let stated = spawn(&mut r, Some(&table));
    let stateless = spawn(&mut r, None);
    r.set_mod_corpse_budget(Some(0));
    let mut progress = init_progress(&r, &[("wave", "wave-clear")]);

    write(&mut r, stated, "dead", None);
    write(&mut r, stated, "alive", None);
    hit(&mut r, stateless, 10.0);
    apply_effect(
        &mut r,
        stateless,
        &ImpactEffect::SetHealth {
            value: 10.0,
            after_ms: Some(0.0),
        },
    );
    tick_deferred_effects(&mut r, 1.0 / 60.0);

    assert!(sweep(&mut r, &mut progress, None).is_empty());
    assert_eq!(r.counted_corpse_count(), 0);
    assert!(!r.is_leaving_frame(stated));
    assert!(!r.is_leaving_frame(stateless));
    assert_eq!(drain_states(&mut r), ["dead", "alive"]);
    assert_eq!(health(&r, stateless), 10.0);
}

#[test]
fn npc_declared_table_replaces_the_default_and_brainless_entities_ignore_it() {
    let mut r = EntityRegistry::new();
    r.set_default_npc_life_states(Some(states(0, 1, 2)));
    let mut local = states(3, 4, 5);
    std::sync::Arc::make_mut(&mut local.npc_states).remove("down");
    std::sync::Arc::make_mut(&mut local.state_ids).remove("down");
    let ordinary = spawn(&mut r, None);
    let specialized = spawn(&mut r, Some(&local));
    let scenery = r.spawn(Transform::default());
    r.bind_npc_life_states(scenery, None, None);
    assert_eq!(r.npc_life_state_id(ordinary), Some(0));
    assert_eq!(r.npc_life_state_id(specialized), Some(3));
    assert_eq!(r.npc_life_state_id(scenery), None);
    assert!(drain_states(&mut r).is_empty());
    let capture = LogCapture::start();
    write(&mut r, specialized, "down", None);
    assert_eq!(r.npc_life_state_id(specialized), Some(3));
    assert!(
        capture
            .records()
            .iter()
            .any(|record| { record.message.contains("does not declare state `down`") })
    );
    write(&mut r, ordinary, "down", None);
    assert_eq!(r.npc_life_state_id(ordinary), Some(1));
}

#[test]
fn npc_healed_at_full_health_in_a_corpse_state_stays_settled_and_evictable() {
    let mut r = EntityRegistry::new();
    let block = states(0, 1, 2);
    let id = spawn(&mut r, Some(&block));
    let mut progress = init_progress(&r, &[("wave", "wave-clear")]);
    let capture = LogCapture::start();
    r.set_mod_corpse_budget(Some(1));
    write(&mut r, id, "dead", None);
    assert_eq!(sweep(&mut r, &mut progress, None), ["wave-clear"]);
    assert_eq!(r.counted_corpse_count(), 1);
    assert_eq!(health(&r, id), 10.0);
    hit(&mut r, id, 2.0);
    apply_effect(
        &mut r,
        id,
        &ImpactEffect::SetHealth {
            value: 10.0,
            after_ms: None,
        },
    );
    assert!(sweep(&mut r, &mut progress, None).is_empty());
    assert_eq!(health(&r, id), 10.0);
    assert_eq!(r.npc_body(id), NpcBody::Corpse);
    assert_eq!(r.counted_corpse_count(), 1);
    assert!(!is_damage_target_eligible(&r, id));
    assert!(r.rays_pass(id));
    r.set_mod_corpse_budget(Some(0));
    assert!(sweep(&mut r, &mut progress, None).is_empty());
    assert!(r.is_leaving_frame(id));
    assert!(capture.records().is_empty());
}

#[test]
fn npc_settled_stateless_revive_refusal_covers_impact_reaction_and_trigger_grants() {
    use crate::trigger_commands::{BoundTarget, BoundTriggerCommand, TriggerFireContext};
    use postretro_entities::{GroupKind, GroupTarget};

    let ctx = ScriptCtx::new();
    let capture = LogCapture::start();
    let mut impact = ImpactPolicyRuntime::new(ctx.clone());
    impact.replace_global_events(vec![policy(
        "rocket-heal",
        "receiver",
        vec![json!({
            "do": [{
                "primitive": "grantHealth", "target": "@impact.source",
                "args": {"amount": {"op":"const","value":2}}
            }]
        })],
    )]);
    let mut r = ctx.registry.borrow_mut();
    let owner = spawn(&mut r, None);
    let receiver = r
        .try_spawn(Transform::default(), &["receiver".into()])
        .unwrap();
    r.set_component(
        receiver,
        HealthComponent::from_descriptor(&HealthDescriptor {
            max: 10.0,
            ..Default::default()
        }),
    )
    .unwrap();
    let impact_grant = |impact: &mut ImpactPolicyRuntime, r: &mut EntityRegistry| {
        let mut cause = DamageContext::new("rocket", DamageProducer::InTick);
        cause.attacker = Some(owner);
        assert!(apply_damage_with_context(
            r,
            receiver,
            &DamagePayload {
                amount: 1.0,
                impulse: Vec3::ZERO,
                damage_type: None,
            },
            cause
        ));
        impact.evaluate_pending_in_registry(r);
    };
    hit(&mut r, owner, 10.0);
    impact_grant(&mut impact, &mut r);
    assert_eq!(
        health(&r, owner),
        2.0,
        "a grant can cancel an unsettled death"
    );
    hit(&mut r, owner, 2.0);
    crate::scripting_systems::health::sweep_deaths(&mut r);
    impact_grant(&mut impact, &mut r);
    assert_eq!(health(&r, owner), 0.0);
    crate::grant::dispatch_health(
        &mut r,
        &[owner],
        &crate::grant::GrantHealthArgs { amount: 3.0 },
    )
    .unwrap();
    assert_eq!(health(&r, owner), 0.0);
    BoundTriggerCommand::GrantHealth {
        target: BoundTarget::Group(GroupTarget {
            kind: GroupKind::Npc,
            tag: Some("wave".into()),
        }),
        amount: 4.0,
    }
    .execute(
        &mut r,
        &mut ctx.slot_table.borrow_mut(),
        &Default::default(),
        &Default::default(),
        &TriggerFireContext::default(),
    );
    assert_eq!(health(&r, owner), 0.0);
    assert_eq!(
        capture
            .records()
            .iter()
            .filter(|record| record.message.contains("cannot revive"))
            .count(),
        1
    );
}
