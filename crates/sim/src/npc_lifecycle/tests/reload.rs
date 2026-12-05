//! Staged NPC descriptor commits through the next death sweep.
//! See: context/lib/scripting.md §12 (NPC life states).

use std::collections::HashSet;

use postretro_entities::ScriptCtx;
use postretro_scripting_core::primitives_registry::PrimitiveRegistry;
use postretro_scripting_core::runtime::{ScriptRuntime, ScriptRuntimeConfig};
use serde_json::json;

use super::*;
use crate::scripting::builtins::{
    apply_data_archetype_dispatch, data_archetype_test_fixtures::placement,
};

#[test]
fn npc_reload_removing_life_states_rearms_only_positive_health_corpses() {
    let root = tempfile::tempdir().unwrap();
    let ctx = ScriptCtx::new();
    let mut runtime = ScriptRuntime::new(
        &PrimitiveRegistry::new(),
        &ScriptRuntimeConfig::default(),
        &ctx,
    )
    .unwrap();
    let mut commit = |states| staged_escort_manifest(root.path(), &ctx, &mut runtime, states);
    let initial = commit(json!({ "alive": {}, "dead": { "body": "corpse" } }));
    let tags = ["positive", "depleted"];
    let actors = tags.map(|tag| {
        let mut placed = placement("escort", &[("enabled_on_spawn", "1")]);
        placed.tags.push(tag.into());
        placed
    });
    let [positive, depleted] = {
        let mut r = ctx.registry.borrow_mut();
        r.set_map_corpse_budget(Some(2));
        apply_data_archetype_dispatch(&actors, &[initial], &HashSet::new(), &mut r, None);
        let ids = tags.map(|tag| {
            r.query_by_component_and_tag(ComponentKind::Brain, Some(tag))
                .next()
                .unwrap()
                .0
        });
        for (id, damage) in ids.into_iter().zip([1.0, 10.0]) {
            hit(&mut r, id, damage);
            write(&mut r, id, "dead", None);
        }
        assert_eq!(drain_states(&mut r), ["dead", "dead"]);
        ids
    };
    settle(&ctx.registry);
    let depleted_before = {
        let r = ctx.registry.borrow();
        assert_eq!(r.counted_corpse_count(), 2);
        for id in [positive, depleted] {
            let health = r.get_component::<HealthComponent>(id).unwrap();
            assert!(health.death_handled);
            assert!(health.pending_kill_credit.is_some());
            assert_eq!(health.contributor_ledger.total_recorded_hits(), 1);
        }
        r.get_component::<HealthComponent>(depleted)
            .unwrap()
            .clone()
    };

    commit(serde_json::Value::Null);
    {
        let mut r = ctx.registry.borrow_mut();
        assert!(drain_states(&mut r).is_empty());
        assert!(r.npc_life_state_id(positive).is_none());
        assert!(r.npc_life_state_id(depleted).is_none());
        assert!(!r.npc_is_dead(positive));
        let health = r.get_component::<HealthComponent>(positive).unwrap();
        assert!(!health.death_handled);
        assert!(health.pending_kill_credit.is_none());
        assert_eq!(health.contributor_ledger.total_recorded_hits(), 0);
        assert!(r.npc_is_dead(depleted));
        assert_eq!(
            r.get_component::<HealthComponent>(depleted).unwrap(),
            &depleted_before,
        );
        assert!(r.refuses_stateless_revive(depleted, 10.0));
    }
    settle(&ctx.registry);
    assert_eq!(ctx.registry.borrow().counted_corpse_count(), 1);
}

#[test]
fn npc_reload_sweep_retains_progress_and_admits_new_body_profiles_as_newest() {
    let root = tempfile::tempdir().unwrap();
    let ctx = ScriptCtx::new();
    let mut runtime = ScriptRuntime::new(
        &PrimitiveRegistry::new(),
        &ScriptRuntimeConfig::default(),
        &ctx,
    )
    .unwrap();
    let mut commit = |states| staged_escort_manifest(root.path(), &ctx, &mut runtime, states);
    let initial = commit(json!({
        "alive": {}, "dead": { "body": "corpse" }, "missing": { "body": "corpse" },
        "preserved": { "body": "corpse" }, "ready": {},
    }));
    let tags = ["unsettled", "removed-state", "retained", "new-body"];
    let actors = tags.map(|tag| {
        let mut placed = placement("escort", &[("enabled_on_spawn", "1")]);
        placed.tags.push(tag.into());
        placed
    });
    let ([unsettled, removed_state, retained, new_body], mut progress) = {
        let mut r = ctx.registry.borrow_mut();
        r.set_map_corpse_budget(Some(3));
        apply_data_archetype_dispatch(&actors, &[initial], &HashSet::new(), &mut r, None);
        let ids = tags.map(|tag| {
            r.query_by_component_and_tag(ComponentKind::Brain, Some(tag))
                .next()
                .expect("the tagged map NPC spawned")
                .0
        });
        let mut progress = init_progress(
            &r,
            &[
                ("unsettled", "first"),
                ("removed-state", "second"),
                ("new-body", "new"),
            ],
        );
        for (id, state) in ids
            .into_iter()
            .zip(["dead", "missing", "preserved", "ready"])
        {
            write(&mut r, id, state, None);
        }
        assert_eq!(sweep(&mut r, &mut progress, None), ["first", "second"]);
        assert_eq!(r.counted_corpse_count(), 3);
        assert_eq!(
            drain_states(&mut r),
            ["dead", "missing", "preserved", "ready"]
        );
        (ids, progress)
    };

    let capture = LogCapture::start();
    commit(json!({
        "alive": {}, "before": {}, "dead": {}, "preserved": { "body": "corpse", "shots": "stop" },
        "ready": { "body": "corpse" },
    }));
    let mut r = ctx.registry.borrow_mut();
    assert!(drain_states(&mut r).is_empty());
    assert_eq!(r.npc_body(unsettled), NpcBody::Living);
    assert_eq!(r.npc_body(removed_state), NpcBody::Living);
    capture.assert_logged(log::Level::Warn, "state `missing` removed by reload");
    assert_eq!(r.npc_body(retained), NpcBody::Corpse);
    assert!(!r.rays_pass(retained));
    assert_eq!(r.npc_body(new_body), NpcBody::Corpse);
    write(&mut r, retained, "preserved", None);
    assert!(drain_states(&mut r).is_empty());
    assert_eq!(
        r.counted_corpse_count(),
        3,
        "the sweep owns slot membership"
    );

    assert_eq!(sweep(&mut r, &mut progress, None), ["new"]);
    assert_eq!(r.counted_corpse_count(), 2);
    r.set_map_corpse_budget(Some(1));
    assert!(sweep(&mut r, &mut progress, None).is_empty());
    assert!(r.is_leaving_frame(retained));
    assert!(!r.is_leaving_frame(new_body));
    assert!(!r.is_leaving_frame(unsettled));
    assert!(!r.is_leaving_frame(removed_state));
    for id in [unsettled, removed_state] {
        write(&mut r, id, "ready", None);
    }
    assert!(
        sweep(&mut r, &mut progress, None).is_empty(),
        "former corpses keep their first progress credit"
    );
}
