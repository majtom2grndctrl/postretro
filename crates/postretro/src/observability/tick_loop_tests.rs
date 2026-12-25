// The order a headless tick's reactions and frame-end removals run in, and what
// each leaves for the next tick.
// See: context/lib/testing_guide.md · context/lib/entity_model.md §5

use postretro_entities::components::health::HealthComponent;
use postretro_entities::data_descriptors::{
    HealthDescriptor, NamedReaction, ProgressDescriptor, ReactionDescriptor,
};
use postretro_entities::{DataRegistry, Transform};

use super::super::npc_fixture::spawn_npc;
use super::*;

// Regression: headless NPC entry reactions lost one tick from a timer's
// initial value because they dispatched before the accumulator pass.
#[test]
fn headless_npc_entry_timer_starts_and_resets_after_the_tick_accumulator() {
    use postretro_entities::{
        NpcEventDescriptor, NpcEventSource, NumericRange, ReplicationScope, SequenceStep,
        SequenceTarget, SlotOwnership, SlotRecord, SlotSchema, SlotType, SlotValue,
    };
    use postretro_foundation::{IrNode, IrValue};

    const TIMER: &str = "wave.remaining";
    for initial in [0.0, 0.5] {
        let mut app = crate::startup::lifecycle::tests::test_app();
        let scripting = &mut app.session.as_mut().unwrap().scripting;
        let ctx = scripting.script_ctx.clone();
        ctx.owner_slot_writes_enabled.set(true);
        ctx.slot_table
            .borrow_mut()
            .insert(
                TIMER.into(),
                SlotRecord::new(SlotSchema {
                    slot_type: SlotType::Number,
                    default: Some(SlotValue::Number(initial)),
                    range: Some(NumericRange { min: 0.0, max: 1.0 }),
                    persist: false,
                    readonly: false,
                    ownership: SlotOwnership::Mod,
                    network: ReplicationScope::None,
                    per_owner: false,
                    accumulate: Some(IrNode::Mul {
                        a: Box::new(IrNode::Input {
                            name: "@dt".into(),
                            owner: None,
                        }),
                        b: Box::new(IrNode::Const {
                            value: IrValue::Number(-1.0),
                        }),
                    }),
                }),
            )
            .unwrap();
        {
            let mut data = ctx.data_registry.borrow_mut();
            data.populate_level(
                vec![NamedReaction {
                    name: "startWaveTimer".into(),
                    unnamed: false,
                    descriptor: ReactionDescriptor::Sequence(vec![SequenceStep {
                        id: SequenceTarget::System,
                        primitive: "setState".into(),
                        args: serde_json::json!({"slot": TIMER, "value": 1.0}),
                    }]),
                }],
                Vec::new(),
                &[],
            );
            data.level_npc_events.push(NpcEventDescriptor {
                tag: None,
                source: NpcEventSource::EntersLifeState {
                    state: "dead".into(),
                },
                fire: vec!["startWaveTimer".into()],
            });
            scripting
                .system_reaction_ir_bindings
                .borrow_mut()
                .rebuild(&data, &ctx);
        }
        crate::scripting_systems::system_reactions::register_system_reaction_primitives(
            &mut scripting.system_registry,
        );
        scripting.slot_accumulator_bindings.rebuild(&ctx);

        let npc = spawn_npc(&mut ctx.registry.borrow_mut(), "npc");
        let timer = || match ctx.slot_table.borrow().get(TIMER).unwrap().value.as_ref() {
            Some(SlotValue::Number(value)) => *value,
            other => panic!("timer is {other:?}"),
        };

        scripting.scheduler.begin_frame();
        assert!(ctx.registry.borrow_mut().enter_npc_life_state(npc, "dead"));
        run_headless_post_tick_reactions(scripting, []);
        assert!((timer() - 1.0).abs() < 1e-6, "initial timer: {initial}");

        scripting.scheduler.begin_frame();
        run_headless_post_tick_reactions(scripting, []);
        assert!((timer() - (1.0 - TICK_DT)).abs() < 1e-6);
    }
}

#[test]
fn headless_frame_end_reaps_impact_marked_entities() {
    let registry = Rc::new(RefCell::new(EntityRegistry::new()));
    let target = registry
        .borrow_mut()
        .spawn(postretro_entities::Transform::default());
    registry
        .borrow_mut()
        .mark_for_end_of_frame_removal(target)
        .unwrap();

    let mut progress_tracker = ProgressTracker::new();
    let mut next_tick_death_events = Vec::new();
    run_headless_frame_end_removals(
        &registry,
        &mut progress_tracker,
        &mut next_tick_death_events,
    );

    assert!(!registry.borrow().exists(target));
}

#[test]
fn headless_removal_queues_kill_progress_for_the_next_tick() {
    let registry = Rc::new(RefCell::new(EntityRegistry::new()));
    let target = registry.borrow_mut().spawn(Transform::default());
    registry
        .borrow_mut()
        .set_tags(target, vec!["wave".to_string()])
        .unwrap();
    let mut health = HealthComponent::from_descriptor(&HealthDescriptor {
        max: 10.0,
        hitbox: None,
        zone_multipliers: Default::default(),
        ..Default::default()
    });
    health.current = 0.0;
    registry.borrow_mut().set_component(target, health).unwrap();

    let mut data = DataRegistry::new();
    data.populate_level(
        vec![NamedReaction {
            name: "wave_done".to_string(),
            unnamed: false,
            descriptor: ReactionDescriptor::Progress(ProgressDescriptor {
                tag: "wave".to_string(),
                at: 1.0,
                fire: "wave_complete".to_string(),
            }),
        }],
        Vec::new(),
        &[],
    );
    let mut progress_tracker = ProgressTracker::new();
    progress_tracker.initialize(&data, &registry.borrow());

    // Latch the zero-HP target the way a tick's sweep would. Kill progress
    // is asserted below, after removal.
    postretro_sim::scripting_systems::health::sweep_deaths_for_test(&mut registry.borrow_mut());
    crate::impact_effects::despawn(&mut registry.borrow_mut(), target, None);

    let mut next_tick_death_events = Vec::new();
    run_headless_frame_end_removals(
        &registry,
        &mut progress_tracker,
        &mut next_tick_death_events,
    );
    assert_eq!(next_tick_death_events, vec!["wave_complete".to_string()]);

    let death_events_for_next_tick = std::mem::take(&mut next_tick_death_events);
    assert_eq!(
        death_events_for_next_tick,
        vec!["wave_complete".to_string()]
    );
}

// Regression: a drain after the fixed tick zeroed a member's health and
// despawned it before any death sweep latched credit, so the removal pass
// shrank the `progress` total instead of counting a kill.
#[test]
fn headless_removal_counts_drain_zeroed_despawn_as_a_kill() {
    let registry = Rc::new(RefCell::new(EntityRegistry::new()));
    let members: Vec<_> = (0..2)
        .map(|_| {
            let mut registry = registry.borrow_mut();
            let id = registry.spawn(Transform::default());
            registry.set_tags(id, vec!["wave".to_string()]).unwrap();
            let health = HealthComponent::from_descriptor(&HealthDescriptor {
                max: 10.0,
                hitbox: None,
                zone_multipliers: Default::default(),
                ..Default::default()
            });
            registry.set_component(id, health).unwrap();
            id
        })
        .collect();

    let mut data = DataRegistry::new();
    data.populate_level(
        vec![NamedReaction {
            name: "half_wave".to_string(),
            unnamed: false,
            descriptor: ReactionDescriptor::Progress(ProgressDescriptor {
                tag: "wave".to_string(),
                at: 0.5,
                fire: "wave_half".to_string(),
            }),
        }],
        Vec::new(),
        &[],
    );
    let mut progress_tracker = ProgressTracker::new();
    assert!(
        progress_tracker
            .initialize(&data, &registry.borrow())
            .is_empty()
    );

    // `[setHealth(0), despawn()]` applied by one post-tick drain: no sweep
    // runs between them and the frame-end removal pass.
    crate::impact_effects::set_health(&mut registry.borrow_mut(), members[0], 0.0, None);
    crate::impact_effects::despawn(&mut registry.borrow_mut(), members[0], None);

    let mut next_tick_death_events = Vec::new();
    run_headless_frame_end_removals(
        &registry,
        &mut progress_tracker,
        &mut next_tick_death_events,
    );
    assert!(!registry.borrow().exists(members[0]));
    assert_eq!(
        next_tick_death_events,
        vec!["wave_half".to_string()],
        "one kill of two members meets `at: 0.5`; an uncredited removal would leave 0 of 1"
    );
}

// A member despawned above zero HP reports no kill but leaves the set, so
// the remaining member's kill completes `at: 1.0`.
#[test]
fn headless_uncredited_removal_drops_the_member_from_kill_progress() {
    let registry = Rc::new(RefCell::new(EntityRegistry::new()));
    let health = |current: f32| {
        let mut health = HealthComponent::from_descriptor(&HealthDescriptor {
            max: 10.0,
            hitbox: None,
            zone_multipliers: Default::default(),
            ..Default::default()
        });
        health.current = current;
        health
    };
    let despawned = registry.borrow_mut().spawn(Transform::default());
    let killed = registry.borrow_mut().spawn(Transform::default());
    for (id, current) in [(despawned, 10.0), (killed, 0.0)] {
        let mut registry = registry.borrow_mut();
        registry.set_tags(id, vec!["wave".to_string()]).unwrap();
        registry.set_component(id, health(current)).unwrap();
    }

    let mut data = DataRegistry::new();
    data.populate_level(
        vec![NamedReaction {
            name: "wave_done".to_string(),
            unnamed: false,
            descriptor: ReactionDescriptor::Progress(ProgressDescriptor {
                tag: "wave".to_string(),
                at: 1.0,
                fire: "wave_complete".to_string(),
            }),
        }],
        Vec::new(),
        &[],
    );
    let mut progress_tracker = ProgressTracker::new();
    assert!(
        progress_tracker
            .initialize(&data, &registry.borrow())
            .is_empty()
    );

    postretro_sim::scripting_systems::health::sweep_deaths_for_test(&mut registry.borrow_mut());
    crate::impact_effects::despawn(&mut registry.borrow_mut(), despawned, None);
    crate::impact_effects::despawn(&mut registry.borrow_mut(), killed, None);

    let mut next_tick_death_events = Vec::new();
    run_headless_frame_end_removals(
        &registry,
        &mut progress_tracker,
        &mut next_tick_death_events,
    );
    assert!(!registry.borrow().exists(despawned));
    assert_eq!(
        next_tick_death_events,
        vec!["wave_complete".to_string()],
        "one kill over the one member left fires once"
    );
}
