// The headless driver: what a run refuses before it loads a map, how a tick's
// commands resolve, and the order its reactions and removals run in.
// See: context/lib/testing_guide.md · context/lib/boot_sequence.md §3

use super::*;
use postretro_entities::DataRegistry;
use postretro_entities::components::health::HealthComponent;
use postretro_entities::components::inventory::Inventory;
use postretro_entities::components::player_movement::PlayerMovementComponent;
use postretro_entities::data_descriptors::{
    HealthDescriptor, NamedReaction, ProgressDescriptor, ReactionDescriptor,
};
use postretro_scripting_core::data_descriptors::{
    AirParams, CapsuleParams, FallParams, GroundParams, PlayerMovementDescriptor, SpeedParams,
};

fn test_movement_descriptor() -> PlayerMovementDescriptor {
    PlayerMovementDescriptor {
        sounds: None,
        knockback: Default::default(),
        capsule: CapsuleParams {
            radius: 0.35,
            half_height: 0.9,
            eye_height: 1.1,
            spacing_radius: None,
        },
        ground: GroundParams {
            speed: SpeedParams {
                walk: 7.0,
                run: 11.0,
                crouch: 3.0,
            },
            accel: 12.0,
            step_height: 0.35,
            max_slope: 45.0,
            friction: GroundParams::DEFAULT_FRICTION,
            stop_speed: GroundParams::DEFAULT_STOP_SPEED,
        },
        air: AirParams {
            forward_steer: 0.3,
            accel: 2.0,
            max_control_speed: 4.0,
            bunny_hop: true,
            jumps: 1,
            jump_velocity: 5.0,
            jump_ceiling: 2.0,
        },
        fall: FallParams {
            terminal_velocity: 50.0,
        },
        stuck_stop_enabled: true,
        stuck_stop_threshold: 0.001,
        dash: None,
        forgiveness: None,
        crouch: None,
        slide: None,
        swim: None,
        vault: None,
        view_feel: None,
    }
}

#[test]
fn headless_install_keeps_direct_prl_paths_untagged() {
    assert!(
        active_level_tags_for_headless_install().is_empty(),
        "headless runspecs use raw .prl paths and cannot match scoped pools",
    );
}

// The map is no level, so a check made after the load would report that
// instead.
#[cfg(feature = "capture")]
#[test]
fn unwired_capture_requests_are_refused_before_map_load() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let root = directory.path();
    std::fs::write(root.join("level.prl"), b"not a level").expect("map fixture");
    let spec = root.join("run.json");
    let camera = serde_json::json!({
        "position": [0.0, 0.0, 0.0], "yaw_deg": 0.0, "pitch_deg": 0.0
    });
    let refusal = |mode: &str, second: serde_json::Value| {
        let frame = |tick: u32, output: &str, keys: &serde_json::Value| {
            let mut frame = keys.clone();
            frame["tick"] = tick.into();
            frame["output"] = serde_json::json!(root.join(output));
            frame["resolution"] = serde_json::json!([64, 64]);
            frame
        };
        let first = serde_json::json!({ "camera": camera });
        let runspec = serde_json::json!({
            "map": root.join("level.prl"),
            "ticks": 1,
            "capture": {
                "mode": mode,
                "frames": [frame(0, "a.png", &first), frame(1, "b.png", &second)]
            }
        });
        std::fs::write(&spec, runspec.to_string()).expect("runspec fixture");
        let error = run_headless_inner(spec.to_str(), TriggerPoolSeedPolicy::ArmAll, None)
            .expect_err("the run fails");
        format!("{error:#}")
    };
    let posed = serde_json::json!({ "camera": camera });
    for (mode, second, field) in [
        ("continuous", posed.clone(), "capture.mode"),
        (
            "isolated",
            serde_json::json!({}),
            "capture.frames[1].camera",
        ),
        (
            "isolated",
            serde_json::json!({ "viewmodel": true }),
            "capture.frames[1].viewmodel",
        ),
    ] {
        let error = refusal(mode, second);
        assert!(error.contains(field), "{field}: {error}");
        assert!(error.contains("not wired yet"), "{error}");
    }
    assert!(!refusal("isolated", posed).contains("not wired yet"));
}

// The map is no level, so a check made after the load would report that
// instead.
#[cfg(feature = "capture")]
#[test]
fn capture_outputs_are_checked_before_the_first_tick() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let root = directory.path();
    std::fs::write(root.join("level.prl"), b"not a level").expect("map fixture");
    let spec = root.join("run.json");
    let refusal = |output: &str| {
        let runspec = serde_json::json!({
            "map": root.join("level.prl"),
            "ticks": 1,
            "capture": {
                "frames": [
                    { "tick": 0, "output": root.join("a.png"), "resolution": [64, 64] },
                    { "tick": 1, "output": root.join(output), "resolution": [64, 64] },
                ]
            }
        });
        std::fs::write(&spec, runspec.to_string()).expect("runspec fixture");
        let error = run_headless_inner(spec.to_str(), TriggerPoolSeedPolicy::ArmAll, None)
            .expect_err("the run fails");
        format!("{error:#}")
    };
    for output in ["level.prl", "run.json", "./a.png", "missing/b.png"] {
        let error = refusal(output);
        assert!(error.contains("capture.frames[1].output"), "{error}");
        assert!(
            error.contains(&root.join(output).display().to_string()),
            "{error}"
        );
    }
    assert!(!refusal("b.png").contains(".output"));
    assert!(!root.join("a.png").exists(), "no PNG is written");
}

// Regression: headless NPC entry reactions lost one tick from a timer's
// initial value because they dispatched before the accumulator pass.
#[test]
fn headless_npc_entry_timer_starts_and_resets_after_the_tick_accumulator() {
    use postretro_entities::components::brain::BrainComponent;
    use postretro_entities::{
        BehaviorGraphDescriptor, LifeStatesDescriptor, NpcBody, NpcEventDescriptor, NpcEventSource,
        NpcLifeStateProfile, NumericRange, ReplicationScope, SequenceStep, SequenceTarget,
        SlotOwnership, SlotRecord, SlotSchema, SlotType, SlotValue,
    };
    use postretro_foundation::{IrNode, IrValue};
    use std::collections::BTreeMap;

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

        let graph: BehaviorGraphDescriptor = serde_json::from_value(serde_json::json!({
            "initial": "idle",
            "activities": { "idle": { "motion": "hold" } },
            "transitions": {},
            "moveSpeed": 0.0,
        }))
        .unwrap();
        let life = LifeStatesDescriptor {
            initial: "alive".into(),
            states: Default::default(),
            npc_states: BTreeMap::from([
                ("alive".into(), NpcLifeStateProfile::default()),
                (
                    "dead".into(),
                    NpcLifeStateProfile {
                        body: NpcBody::Corpse,
                        ..Default::default()
                    },
                ),
            ])
            .into(),
            rejoin: Default::default(),
            state_ids: BTreeMap::from([("alive".into(), 0), ("dead".into(), 1)]).into(),
            table_revision: 0,
        };
        let npc = {
            let mut registry = ctx.registry.borrow_mut();
            let npc = registry.spawn(Transform::default());
            registry
                .set_component(npc, BrainComponent::from_graph(&graph))
                .unwrap();
            registry.bind_npc_life_states(npc, Some(&life), None);
            npc
        };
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
fn headless_summary_reads_the_installed_inventory_pawn_via_local_movement_identity() {
    let mut registry = EntityRegistry::new();
    let pawn = registry.spawn(Transform {
        position: glam::Vec3::new(3.0, 2.0, 1.0),
        ..Transform::default()
    });
    registry
        .set_component(
            pawn,
            PlayerMovementComponent::from_descriptor(&test_movement_descriptor()),
        )
        .unwrap();
    registry.set_component(pawn, Inventory::default()).unwrap();
    registry.mark_local_player_pawn(pawn).unwrap();

    let summary = build_player_summary(&registry, 0.25).expect("installed pawn is summarized");
    assert_eq!(summary.entity, pawn.to_raw());
    assert_eq!(summary.position, [3.0, 2.0, 1.0]);
    assert!((summary.facing_yaw - 0.25).abs() < f32::EPSILON);
}

#[test]
fn yaw_from_negative_z_direction_is_zero() {
    let yaw = yaw_from_direction([0.0, 0.0, -1.0]).unwrap();
    assert!(yaw.abs() < 1e-6, "got {yaw}");
}

#[test]
fn yaw_from_negative_x_direction_is_quarter_turn() {
    // Camera forward at yaw = +pi/2 is (-1, 0, 0), so a -X aim yields +pi/2.
    let yaw = yaw_from_direction([-1.0, 0.0, 0.0]).unwrap();
    assert!(
        (yaw - std::f32::consts::FRAC_PI_2).abs() < 1e-6,
        "got {yaw}"
    );
}

#[test]
fn yaw_ignores_pitch_component() {
    // A steeply-pitched aim toward -Z keeps yaw 0 (horizontal projection only).
    let level = yaw_from_direction([0.0, 0.0, -1.0]).unwrap();
    let pitched = yaw_from_direction([0.0, -5.0, -1.0]).unwrap();
    assert!((level - pitched).abs() < 1e-6);
}

#[test]
fn yaw_from_direction_without_a_heading_is_none() {
    for direction in [
        [0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, -1.0, 0.0],
        [-0.0, 1.0, -0.0],
        [f32::NAN, 0.0, -1.0],
        [f32::INFINITY, 0.0, -1.0],
    ] {
        assert_eq!(yaw_from_direction(direction), None, "{direction:?}");
    }
}

#[test]
fn pitch_from_direction_is_positive_up_and_ignores_heading_and_length() {
    let up = pitch_from_direction([-3.0, 3.0, 0.0]);
    assert!((up - std::f32::consts::FRAC_PI_4).abs() < 1e-6, "got {up}");
    let down = pitch_from_direction([0.0, -2.0, 2.0]);
    assert!(
        (down + std::f32::consts::FRAC_PI_4).abs() < 1e-6,
        "got {down}"
    );
    assert_eq!(pitch_from_direction([0.0, 0.0, 0.0]), 0.0);
    assert_eq!(pitch_from_direction([f32::NAN, 1.0, 0.0]), 0.0);
}

#[test]
fn neutral_movement_is_zeroed_but_carries_the_facing() {
    let movement = neutral_movement((0.5, 0.75));
    assert_eq!(movement.wish_dir, Vec2::ZERO);
    assert!(!movement.jump_pressed);
    assert!(!movement.running);
    assert_eq!(movement.facing_yaw, 0.75);
    assert_eq!(movement.facing_pitch, 0.5);
}

fn entry(tick: u32, fire: bool, aim: Option<AimCommand>) -> CommandEntry {
    CommandEntry {
        tick,
        movement: super::super::runspec::MovementCommand::default(),
        aim,
        fire,
        reload: false,
    }
}

#[test]
fn active_command_is_none_before_first_entry_then_sticks() {
    let commands = vec![entry(2, false, None), entry(5, true, None)];
    assert!(active_command_at(&commands, 0).is_none());
    assert!(active_command_at(&commands, 1).is_none());
    // Entry applies from its tick through to the next entry.
    assert_eq!(active_command_at(&commands, 2).unwrap().tick, 2);
    assert_eq!(active_command_at(&commands, 4).unwrap().tick, 2);
    assert_eq!(active_command_at(&commands, 5).unwrap().tick, 5);
    assert_eq!(active_command_at(&commands, 99).unwrap().tick, 5);
}

#[test]
fn effective_aim_persists_across_entries_that_omit_it() {
    let aim = AimCommand {
        origin: [0.0, 1.0, 0.0],
        direction: [0.0, 0.0, -1.0],
    };
    // Aim set at tick 0, a later entry at tick 10 omits aim: it must persist.
    let commands = vec![entry(0, false, Some(aim.clone())), entry(10, true, None)];
    assert!(effective_aim_at(&commands, 0).is_some());
    assert_eq!(
        effective_aim_at(&commands, 15).unwrap().direction,
        aim.direction
    );
}

#[test]
fn effective_aim_is_none_until_first_aim_arrives() {
    let commands = vec![entry(0, false, None)];
    assert!(effective_aim_at(&commands, 0).is_none());
}

// Regression: an aim straight up or down turned the player to yaw -π.
#[test]
fn camera_aim_keeps_the_heading_through_a_vertical_aim() {
    let aim = |direction| {
        Some(AimCommand {
            origin: [0.0; 3],
            direction,
        })
    };
    let commands = vec![
        entry(2, false, aim([0.0, 1.0, 0.0])),
        entry(4, false, aim([-1.0, 0.0, 0.0])),
        entry(6, false, aim([0.0, 1.0, 0.0])),
        entry(8, true, None),
        entry(10, false, aim([0.0, -1.0, 0.0])),
    ];
    let quarter = std::f32::consts::FRAC_PI_2;
    for (tick, pitch, yaw) in [
        (0, 0.0, 0.0),
        (2, quarter, 0.0),
        (4, 0.0, quarter),
        (6, quarter, quarter),
        (8, quarter, quarter),
        (10, -quarter, quarter),
    ] {
        let got = camera_aim_at(&commands, tick);
        assert!(
            (got.0 - pitch).abs() < 1e-6 && (got.1 - yaw).abs() < 1e-6,
            "tick {tick}: got {got:?}, want ({pitch}, {yaw})"
        );
    }
}

#[test]
fn fire_button_rising_edge_only_on_first_active_tick() {
    // Held across three ticks: pressed only on the rising edge.
    let t0 = fire_button_state(true, false);
    assert!(t0.active && t0.pressed, "rising edge sets pressed");
    let t1 = fire_button_state(true, true);
    assert!(t1.active && !t1.pressed, "held is active but not pressed");
    let released = fire_button_state(false, true);
    assert!(!released.active && !released.pressed);
    // A fresh press after release is a rising edge again.
    let repressed = fire_button_state(true, false);
    assert!(repressed.active && repressed.pressed);
}

#[test]
fn warn_unreachable_commands_is_silent_when_all_ticks_in_range() {
    let commands = vec![entry(0, false, None), entry(9, true, None)];
    let captured = crate::scripting::reactions::log_capture::capture(|| {
        warn_unreachable_commands(&commands, 10);
    });
    assert!(
        captured.is_empty(),
        "expected no log output, got: {captured:?}"
    );
}

#[test]
fn warn_unreachable_commands_flags_ticks_at_or_past_the_run_length() {
    let commands = vec![
        entry(0, false, None),
        entry(10, true, None),
        entry(15, false, None),
    ];
    let captured = crate::scripting::reactions::log_capture::capture(|| {
        warn_unreachable_commands(&commands, 10);
    });
    assert!(
        captured.iter().any(|(lvl, msg)| *lvl == log::Level::Warn
            && msg.contains("[Headless]")
            && msg.contains("10")
            && msg.contains("15")),
        "expected a warn-level log naming the unreachable ticks, got: {captured:?}"
    );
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
