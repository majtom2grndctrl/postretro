//! NPC death settlement through the conditioned client HIT and state-slot lanes.
//! See: context/lib/networking.md §Combat authority.

use super::*;
use postretro_entities::components::{health::HealthComponent, weapon::WeaponComponent};
use postretro_entities::{
    BehaviorGraphDescriptor, DataRegistry, LifeStatesDescriptor, NpcBody, NpcEventDescriptor,
    NpcEventSource, NpcLifeStateProfile, ProgressDescriptor, ReplicationScope, SlotOwnership,
    SlotRecord, SlotSchema, SlotType, SlotValue,
};
use postretro_foundation::{ActivationLane, ImpactEventDescriptor, ShotId};
use std::collections::BTreeMap;

const KILLS: &str = "waves.kills";
const LOCAL_ENTRIES: &str = "waves.localEntries";
const STATEFUL: &str = "fixture-stateful";
const STATELESS: &str = "fixture-stateless";
const STATEFUL_PROGRESS: &str = "statefulProgress";
const STATELESS_PROGRESS: &str = "statelessProgress";

fn enemy_life_states() -> LifeStatesDescriptor {
    LifeStatesDescriptor {
        initial: "alive".into(),
        states: Default::default(),
        npc_states: BTreeMap::from([
            ("alive".into(), NpcLifeStateProfile::default()),
            (
                "dead".into(),
                NpcLifeStateProfile {
                    body: NpcBody::Corpse,
                    shots_pass: true,
                    ..Default::default()
                },
            ),
        ])
        .into(),
        rejoin: Default::default(),
        state_ids: Default::default(),
        table_revision: 0,
    }
}

fn add_enemies(data: &mut DataRegistry) {
    let prototype = data
        .entities
        .iter()
        .find(|descriptor| descriptor.canonical_name.as_deref() == Some("target_dummy"))
        .unwrap()
        .clone();
    let behavior: BehaviorGraphDescriptor = serde_json::from_value(json!({
        "initial": "idle",
        "activities": { "idle": { "motion": "hold" } },
        "transitions": {},
        "moveSpeed": 0.0,
    }))
    .unwrap();
    for (class, life_states, health) in [
        (STATELESS, None, 48.0),
        // The corpse state settles even though a pellet leaves this NPC at 48 HP.
        (STATEFUL, Some(enemy_life_states()), 96.0),
    ] {
        let mut descriptor = prototype.clone();
        descriptor.canonical_name = Some(class.into());
        descriptor.behavior = Some(std::sync::Arc::new(behavior.clone()));
        descriptor.life_states = life_states;
        descriptor.health.as_mut().unwrap().max = health;
        data.upsert_entity_type(descriptor);
    }
    data.rebuild_life_state_table();
}

fn install_slots(scripting: &mut crate::session::ScriptingCore, ctx: &ScriptCtx) {
    use postretro_scripting_core::store_identity::StoreIdentityLedger;

    let identity =
        StoreIdentityLedger::parse(include_str!("../../../../content/dev/identity.json"))
            .expect("the dev identity ledger is valid");
    assert!(identity.slots.contains_key(KILLS));
    scripting
        .script_runtime
        .commit_mod_identity_for_test("presentation.fixture", "1");
    scripting
        .script_runtime
        .commit_store_identity_for_test(identity, [KILLS.into(), LOCAL_ENTRIES.into()].into());
    for (slot, network) in [
        (KILLS, ReplicationScope::SharedGlobal),
        (LOCAL_ENTRIES, ReplicationScope::None),
    ] {
        ctx.slot_table
            .borrow_mut()
            .insert(
                slot.into(),
                SlotRecord::new(SlotSchema {
                    slot_type: SlotType::Number,
                    default: Some(SlotValue::Number(0.0)),
                    range: None,
                    persist: false,
                    readonly: false,
                    ownership: SlotOwnership::Mod,
                    network,
                    per_owner: false,
                    accumulate: None,
                }),
            )
            .unwrap();
    }
}

fn reactions() -> Vec<NamedReaction> {
    let count = [KILLS, LOCAL_ENTRIES]
        .into_iter()
        .map(|slot| SequenceStep {
            id: SequenceTarget::System,
            primitive: "setState".into(),
            args: json!({
                "slot":slot,
                "value":{"op":"add","a":{"op":"input","name":slot},"b":{"op":"const","value":1}}
            }),
        })
        .collect();
    let progress = [
        (STATELESS, STATELESS_PROGRESS),
        (STATEFUL, STATEFUL_PROGRESS),
    ]
    .into_iter()
    .map(|(tag, fire)| NamedReaction {
        name: format!("progress-{tag}"),
        unnamed: false,
        descriptor: ReactionDescriptor::Progress(ProgressDescriptor {
            tag: tag.into(),
            at: 1.0,
            fire: fire.into(),
        }),
    });
    std::iter::once(NamedReaction {
        name: "countEntry".into(),
        unnamed: false,
        descriptor: ReactionDescriptor::Sequence(count),
    })
    .chain(progress)
    .collect()
}

fn number(ctx: &ScriptCtx, slot: &str) -> f32 {
    match ctx.slot_table.borrow().get(slot).unwrap().value.as_ref() {
        Some(SlotValue::Number(value)) => *value,
        other => panic!("{slot} is {other:?}"),
    }
}

#[test]
fn e10_frame_end_kill_dispatches_the_entry_with_its_original_tags_next_frame() {
    use postretro_entities::components::health::{
        DamageContext, DamageProducer, apply_damage_with_context,
    };
    use postretro_foundation::DamagePayload;

    let _hook = set_install_hook(|_, scripting, ctx| {
        add_enemies(&mut ctx.data_registry.borrow_mut());
        install_slots(scripting, ctx);
        ctx.owner_slot_writes_enabled.set(true);
        let policy = ImpactEventDescriptor {
            id: "script-gib".into(),
            is_override: false,
            levels: Vec::new(),
            filter_tag: Some(STATEFUL.into()),
            policy: vec![json!({"do": [
                {"primitive":"setLifeState","target":"@impact.target","args":{"state":"dead"}},
                {"primitive":"despawn","target":"@impact.target","args":{}}
            ]})],
        };
        scripting
            .impact_policy_runtime
            .replace_global_events(vec![policy]);
    });
    let mut world = level_world("npc-frame-end", 1);
    world.environment_volumes.corpse_budget = Some(0);
    world.map_entities.push(MapEntityRecord {
        classname: STATEFUL.into(),
        tags: vec![STATEFUL.into()],
        ..Default::default()
    });
    let mut app = installed_with_reactions(&world, false, reactions());
    let ctx = script_ctx(&app);
    ctx.data_registry
        .borrow_mut()
        .level_npc_events
        .push(NpcEventDescriptor {
            tag: Some(STATEFUL.into()),
            source: NpcEventSource::EntersLifeState {
                state: "dead".into(),
            },
            fire: vec!["countEntry".into()],
        });
    let target = tagged(&ctx, STATEFUL);

    assert!(apply_damage_with_context(
        &mut ctx.registry.borrow_mut(),
        target,
        &DamagePayload {
            amount: 1.0,
            impulse: Vec3::ZERO,
            damage_type: None
        },
        DamageContext::new("script", DamageProducer::AppDrain),
    ));
    app.evaluate_pending_script_impacts();
    assert_eq!(number(&ctx, KILLS), 0.0);
    let session = app.session.as_mut().unwrap();
    let mut progress = Vec::new();
    {
        let mut registry = ctx.registry.borrow_mut();
        assert_eq!(registry.counted_corpse_count(), 0);
        registry.set_tags(target, vec!["later-tag".into()]).unwrap();
        postretro_sim::impact_effects::run_end_of_frame_removal_pass(&mut registry, |removal| {
            assert_eq!(removal.entity, target);
            progress.extend(removal.report_to_progress(&mut session.progress_tracker));
        });
        assert!(!registry.exists(target));
    }
    assert_eq!(progress, [STATEFUL_PROGRESS]);
    assert_eq!(number(&ctx, KILLS), 0.0);

    session.scripting.dispatch_npc_life_state_entries();
    assert_eq!(number(&ctx, KILLS), 1.0);
    session.scripting.dispatch_npc_life_state_entries();
    assert_eq!(number(&ctx, KILLS), 1.0);
    app.unload_level();
    assert!(ctx.data_registry.borrow().level_npc_events.is_empty());
}

/// Run the app's actual flush against the relay fixture's already-participating
/// peers and their received HITs. Return the transport and shot state to the
/// fixture for later snapshot publication.
fn flush_pending_hits(h: &mut Harness, authority: postretro_combat_model::AuthorizedShot) {
    let mut endpoint = netcode::NetEndpoint::from_role(&netcode::NetRole::Host { port: 0 }, None)
        .unwrap()
        .unwrap();
    let swap = |h: &mut Harness, endpoint: &mut netcode::NetEndpoint| {
        let netcode::NetEndpoint::Host {
            server,
            tick,
            allocator,
            owners,
            command_queues,
            pending_hit_declarations,
            open_shots,
            ..
        } = endpoint
        else {
            unreachable!("the fixture owns a host endpoint");
        };
        *tick = h.tick;
        std::mem::swap(server.as_mut(), &mut h.server);
        std::mem::swap(allocator.as_mut(), &mut h.allocator);
        std::mem::swap(owners, &mut h.owners);
        std::mem::swap(command_queues, &mut h.queues);
        std::mem::swap(pending_hit_declarations, &mut h.pending_hits);
        std::mem::swap(open_shots, &mut h.open_shots);
    };
    swap(h, &mut endpoint);
    h.host.session.as_mut().unwrap().net_endpoint = Some(endpoint);
    let mut impacts = Vec::new();
    assert!(!h.host.host_flush_pending_hit_declarations(&mut impacts));
    assert!(impacts.is_empty());
    let Some(netcode::NetEndpoint::Host { open_shots, .. }) =
        &mut h.host.session.as_mut().unwrap().net_endpoint
    else {
        unreachable!();
    };
    open_shots.record(authority, CLIENT_A);
    assert!(h.host.host_flush_pending_hit_declarations(&mut impacts));
    assert_eq!(impacts.len(), 1, "one shot fired both hits");
    let mut endpoint = h
        .host
        .session
        .as_mut()
        .unwrap()
        .net_endpoint
        .take()
        .unwrap();
    swap(h, &mut endpoint);
}

#[test]
fn e10_loopback_post_tick_hits_settle_both_npcs_and_publish_one_host_entry() {
    let _hook = set_install_hook(|index, scripting, ctx| {
        ctx.owner_slot_writes_enabled.set(index == 0);
        let mut data = ctx.data_registry.borrow_mut();
        add_enemies(&mut data);
        data.npc_events.push(NpcEventDescriptor {
            tag: Some(STATEFUL.into()),
            source: NpcEventSource::EntersLifeState {
                state: "dead".into(),
            },
            fire: vec!["countEntry".into()],
        });
        install_slots(scripting, ctx);
    });
    let mut world = level_world("npc-loopback", 1);
    world.environment_volumes.corpse_budget = Some(0);
    world.map_entities = [(STATELESS, -1.0), (STATEFUL, 1.0)]
        .into_iter()
        .map(|(class, x)| MapEntityRecord {
            classname: class.into(),
            origin: [x, 0.0, -5.0],
            tags: vec![class.into()],
            ..Default::default()
        })
        .collect();
    let mut h = Harness::with_shared_reactions(world, reactions());
    h.advance(15);
    let ctx = script_ctx(&h.host);
    let client_ctx = script_ctx(&h.peers[0].app);
    let stateless = tagged(&ctx, STATELESS);
    let stateful = tagged(&ctx, STATEFUL);
    assert_eq!(number(&ctx, KILLS), 0.0);
    assert_eq!(number(&client_ctx, KILLS), 0.0);

    let session = h.host.session.as_mut().unwrap();
    session.scripting.impact_policy_runtime.replace_global_events(vec![ImpactEventDescriptor {
        id: "make-corpse".into(),
        is_override: false,
        levels: Vec::new(),
        filter_tag: Some(STATEFUL.into()),
        policy: vec![json!({
            "when": {"op":"const","value":true},
            "do": [{"primitive":"setLifeState","target":"@impact.target","args":{"state":"dead"}}]
        })],
    }]);

    let pawn = h.players[1].pawn;
    let weapon = {
        let mut registry = ctx.registry.borrow_mut();
        let mut movement = *registry.get_component::<Transform>(pawn).unwrap();
        movement.position = Vec3::ZERO;
        registry.set_component(pawn, movement).unwrap();
        let weapon = registry.spawn(Transform::default());
        registry
            .set_component(
                weapon,
                WeaponComponent::from_descriptor(&wieldable_descriptor()),
            )
            .unwrap();
        weapon
    };
    h.owners.set_for_test(pawn, CLIENT_A);
    let pawn_net = h.allocator.stamp(pawn);
    let shot_id = ShotId::from_parts(pawn_net.0, h.tick, ActivationLane::Primary, 0);
    let records = [(stateless, -1.0), (stateful, 1.0)]
        .into_iter()
        .map(|(target, x)| {
            let id = h.allocator.stamp(target);
            assert!(
                h.peers[0]
                    .replication
                    .entity_network_ids()
                    .values()
                    .any(|net| *net == id)
            );
            wire::HitRecord {
                target: id.0,
                point: [x, 0.5, -5.0],
                zone: None,
                normal: [0.0, 0.0, 1.0],
            }
        })
        .collect();
    h.peers[0]
        .client
        .send_input(wire::encode(&wire::ClientMessage::HitDeclaration(
            wire::HitDeclaration {
                shot_id: wire::WireShotId {
                    pawn: pawn_net.0,
                    start_tick: h.tick,
                    lane: 0,
                    ordinal: 0,
                },
                records,
                client_tick: 0,
            },
        )));
    h.advance(12);

    // The normal end-of-tick sweep runs before this tick admits the FIRE.
    assert_eq!(
        h.host.host_run_remote_hit_death_sweep(),
        (Vec::new(), Vec::new())
    );
    let fire_tick = h.tick;
    flush_pending_hits(
        &mut h,
        postretro_combat_model::AuthorizedShot {
            sounds: None,
            action: None,
            source_weapon: Some("weapon.test.npc-loopback".into()),
            knockback: None,
            shot_id,
            pawn,
            pawn_life: 0,
            pawn_faction: None,
            weapon,
            fire_tick,
            damage: 48.0,
            range: 20.0,
            pellet_count: 2,
            credit_source: "weapon.test.npc-loopback".into(),
            splash: None,
            projectile_radius: None,
            projectile_direction: None,
            projectile_speed: None,
            projectile_lifetime_seconds: None,
            projectile_tick_seconds: None,
            splash_on_path_tolerance: None,
            is_projectile: false,
            fire_origin: Vec3::ZERO,
            facing_yaw: 0.0,
            timeout_budget_ticks: 180,
            melee: None,
            damage_type: None,
        },
    );
    {
        let r = ctx.registry.borrow();
        for (id, health) in [(stateless, 0.0), (stateful, 48.0)] {
            assert_eq!(
                r.get_component::<HealthComponent>(id).unwrap().current,
                health
            );
            assert_eq!(r.is_marked_for_end_of_frame_removal(id), Ok(false));
        }
    }
    let (deaths, progress) = h.host.host_run_remote_hit_death_sweep();
    assert!(deaths.is_empty());
    assert_eq!(progress, [STATELESS_PROGRESS, STATEFUL_PROGRESS]);
    {
        let r = ctx.registry.borrow();
        assert_eq!(r.counted_corpse_count(), 0);
        for id in [stateless, stateful] {
            assert_eq!(r.is_marked_for_end_of_frame_removal(id), Ok(true));
            assert!(r.exists(id));
        }
    }
    let session = h.host.session.as_mut().unwrap();
    session.scripting.dispatch_npc_life_state_entries();
    session.scripting.dispatch_npc_progress(progress);
    let mut removed = Vec::new();
    postretro_sim::impact_effects::run_end_of_frame_removal_pass(
        &mut ctx.registry.borrow_mut(),
        |outcome| {
            assert!(
                outcome
                    .report_to_progress(&mut session.progress_tracker)
                    .is_empty()
            );
            removed.push(outcome.entity);
        },
    );
    assert_eq!(removed.len(), 2);
    assert!(removed.contains(&stateless));
    assert!(removed.contains(&stateful));
    assert_eq!(number(&ctx, KILLS), 1.0);
    assert_eq!(number(&ctx, LOCAL_ENTRIES), 1.0);

    h.advance(20);
    let client = &h.peers[0].app.session.as_ref().unwrap().scripting;
    client.dispatch_npc_life_state_entries();
    assert_eq!(number(&client_ctx, KILLS), 1.0);
    assert_eq!(number(&client_ctx, LOCAL_ENTRIES), 0.0);
    h.host
        .session
        .as_ref()
        .unwrap()
        .scripting
        .dispatch_npc_life_state_entries();
    assert_eq!(
        number(&ctx, LOCAL_ENTRIES),
        1.0,
        "draining again has no duplicate entry"
    );
}

#[test]
fn e10_late_join_receives_only_budgeted_and_exempt_corpses() {
    let _hook = set_install_hook(|_, _, ctx| add_enemies(&mut ctx.data_registry.borrow_mut()));
    let mut world = level_world("npc-late-join", 1);
    world.environment_volumes.corpse_budget = Some(2);
    world.map_entities = (0..6)
        .map(|index| MapEntityRecord {
            classname: STATEFUL.into(),
            origin: [index as f32, 0.0, -5.0],
            tags: vec![format!("corpse-{index}")],
            key_values: if index < 2 {
                [("keep_corpse".into(), "1".into())].into()
            } else {
                Default::default()
            },
            ..Default::default()
        })
        .collect();
    let mut h = Harness::with_world(world);
    h.advance(15);
    let ctx = script_ctx(&h.host);
    let ids: Vec<_> = (0..6)
        .map(|index| tagged(&ctx, &format!("corpse-{index}")))
        .collect();
    let net_ids: Vec<_> = ids.iter().map(|&id| h.allocator.stamp(id)).collect();
    {
        let mut registry = ctx.registry.borrow_mut();
        for &id in &ids {
            assert!(registry.enter_npc_life_state(id, "dead"));
        }
    }
    h.host.host_run_remote_hit_death_sweep();
    assert_eq!(ctx.registry.borrow().counted_corpse_count(), 2);
    postretro_sim::impact_effects::run_end_of_frame_removal_pass(
        &mut ctx.registry.borrow_mut(),
        |_| {},
    );
    h.advance(10);
    assert!(h.peers[1].replication.entity_network_ids().is_empty());
    h.connect_late();
    h.advance(20);

    let late = h.peers[1].replication.entity_network_ids();
    let late_ctx = script_ctx(&h.peers[1].app);
    for (index, (id, net_id)) in ids.into_iter().zip(net_ids).enumerate() {
        let expected = !matches!(index, 2 | 3);
        assert_eq!(ctx.registry.borrow().exists(id), expected);
        let display = late
            .iter()
            .find_map(|(&entity, &net)| (net == net_id).then_some(entity));
        assert_eq!(display.is_some(), expected, "corpse-{index}");
        if let Some(display) = display {
            assert!(late_ctx.registry.borrow().rays_pass(display));
        }
    }
}
