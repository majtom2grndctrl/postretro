// Dynamic `health.max` expressions: raising heals nobody, lowering clamps HP
// down to at least 1 with no damage or death events, P7 per-player restore, P17
// unbounded replicated `player.health` range, and NPC own-state `max` (AC 14).
// See: context/lib/items.md §1 · context/lib/networking.md

use std::collections::BTreeSet;

use postretro_entities::components::entity_state::EntityStateComponent;
use postretro_entities::components::grant::{GrantOutcome, grant_health};
use postretro_entities::components::health::{
    HealthComponent, HealthPendingSettle, evaluate_health_max_on_respawn, settle_health_now,
};
use postretro_entities::provenance::{DescriptorProvenance, DescriptorSpawnPath};
use postretro_entities::slot_table::{
    NumericRange, ReplicationScope, SlotOwnership, SlotRecord, SlotSchema, SlotType, SlotValue,
};
use postretro_entities::{EntityTypeDescriptor, ScriptCtx, SlotTable, Transform};
use postretro_foundation::{HealthDescriptor, IrNode, IrValue, Seat};

use crate::command_queue::{MovementOwners, WeaponOwners};
use crate::sim::defense_layers::recharge_defense_layers;
use crate::sim::defense_parameters::DefenseParameters;
use crate::state_slots::{ClientStateApply, HostStateReplication, ReplicatedSlotIdentity};

const CLIENT_A: u64 = 1;

fn vigor_expr() -> IrNode {
    IrNode::Add {
        a: Box::new(IrNode::Mul {
            a: Box::new(IrNode::Input {
                name: "skills.vigor".to_string(),
                owner: None,
            }),
            b: Box::new(IrNode::Const {
                value: IrValue::Number(5.0),
            }),
        }),
        b: Box::new(IrNode::Const {
            value: IrValue::Number(100.0),
        }),
    }
}

fn npc_max_expr() -> IrNode {
    IrNode::Add {
        a: Box::new(IrNode::Mul {
            a: Box::new(IrNode::Input {
                name: "@state.tier".to_string(),
                owner: None,
            }),
            b: Box::new(IrNode::Const {
                value: IrValue::Number(20.0),
            }),
        }),
        b: Box::new(IrNode::Const {
            value: IrValue::Number(50.0),
        }),
    }
}

fn make_ctx() -> ScriptCtx {
    let ctx = ScriptCtx::new();
    ctx.slot_table
        .borrow_mut()
        .insert(
            "skills.vigor".to_string(),
            SlotRecord::new(SlotSchema {
                slot_type: SlotType::Number,
                default: Some(SlotValue::Number(0.0)),
                range: Some(NumericRange {
                    min: -100.0,
                    max: 100.0,
                }),
                persist: true,
                readonly: false,
                ownership: SlotOwnership::Mod,
                network: ReplicationScope::OwnerPrivatePlayer,
                per_owner: true,
                accumulate: None,
            }),
        )
        .unwrap();
    let movement = postretro_foundation::PlayerMovementDescriptor {
        sounds: None,
        shared: postretro_foundation::SlopeParams::footing_only(45.0).into(),
        capsule: postretro_foundation::CapsuleParams {
            radius: 0.4,
            half_height: 0.8,
            eye_height: 0.5,
        },
        ground: postretro_foundation::GroundParams {
            speed: postretro_foundation::SpeedParams {
                walk: 7.0,
                run: 11.0,
                crouch: 3.0,
            },
            accel: 10.0,
            step_height: 0.3,
            friction: postretro_foundation::GroundParams::DEFAULT_FRICTION,
            stop_speed: postretro_foundation::GroundParams::DEFAULT_STOP_SPEED,
        },
        air: postretro_foundation::AirParams {
            forward_steer: 0.0,
            accel: 0.7,
            max_control_speed: 0.5,
            bunny_hop: false,
            jumps: 0,
            jump_velocity: 5.5,
            climb_jump_cap: 5.5,
            jump_ceiling: 0.0,
        },
        fall: postretro_foundation::FallParams {
            terminal_velocity: 40.0,
        },
        stuck_stop_enabled: false,
        stuck_stop_threshold: 0.0,
        dash: None,
        forgiveness: None,
        crouch: None,
        slide: None,
        swim: None,
        vault: None,
        view_feel: None,
    };
    {
        let mut data = ctx.data_registry.borrow_mut();
        data.upsert_entity_type(EntityTypeDescriptor {
            life_states: None,
            ghost: false,
            faction: None,
            tolerance: None,
            canonical_name: Some("player".to_string()),
            inventory: None,
            light: None,
            emitter: None,
            npc_movement: None,
            movement: Some(movement),
            weapon: None,
            weapon_speed: None,
            touchable: None,
            mesh: None,
            health: Some(HealthDescriptor {
                max: 100.0,
                max_expr: Some(vigor_expr()),
                ..Default::default()
            }),
            behavior: None,
            equipment: None,
            arms: None,
        });
        data.upsert_entity_type(EntityTypeDescriptor {
            life_states: None,
            ghost: false,
            faction: None,
            tolerance: None,
            canonical_name: Some("brute".to_string()),
            inventory: None,
            light: None,
            emitter: None,
            npc_movement: None,
            movement: None,
            weapon: None,
            weapon_speed: None,
            touchable: None,
            mesh: None,
            health: Some(HealthDescriptor {
                max: 50.0,
                max_expr: Some(npc_max_expr()),
                ..Default::default()
            }),
            behavior: None,
            equipment: None,
            arms: None,
        });
    }
    // P17: dynamic health.max installs an unbounded `player.health` range at level load.
    ctx.slot_table
        .borrow_mut()
        .set_engine_numeric_range(
            "player.health",
            NumericRange {
                min: 0.0,
                max: f32::INFINITY,
            },
        )
        .unwrap();
    DefenseParameters::install(&ctx);
    ctx
}

#[test]
fn vigor_expression_scales_max_clamps_down_to_at_least_one_without_damage_events_and_p7_p17_npc_state()
 {
    let ctx = make_ctx();
    let mut owners = MovementOwners::new();
    let (pawn, npc) = {
        let mut reg = ctx.registry.borrow_mut();
        let pawn = reg.spawn(Transform::default());
        reg.set_component(
            pawn,
            HealthComponent::from_descriptor(&HealthDescriptor {
                max: 100.0,
                max_expr: Some(vigor_expr()),
                ..Default::default()
            }),
        )
        .unwrap();
        reg.set_component(
            pawn,
            DescriptorProvenance {
                canonical_name: "player".to_string(),
                owned_components: BTreeSet::new(),
                map_overrides: BTreeSet::new(),
                spawn_path: DescriptorSpawnPath::MapPlacement,
            },
        )
        .unwrap();
        reg.bind_pawn_seat(pawn, Seat(1));
        owners.set(pawn, CLIENT_A);

        let npc = reg.spawn(Transform::default());
        reg.set_component(
            npc,
            HealthComponent::from_descriptor(&HealthDescriptor {
                max: 50.0,
                max_expr: Some(npc_max_expr()),
                ..Default::default()
            }),
        )
        .unwrap();
        let mut state = EntityStateComponent::default();
        state.set("tier", 3.0);
        reg.set_component(npc, state).unwrap();
        reg.set_component(
            npc,
            DescriptorProvenance {
                canonical_name: "brute".to_string(),
                owned_components: BTreeSet::new(),
                map_overrides: BTreeSet::new(),
                spawn_path: DescriptorSpawnPath::MapPlacement,
            },
        )
        .unwrap();
        (pawn, npc)
    };

    // Raise vigor 0 -> 10 => player max 100 -> 150, current stays 100 (no auto-heal).
    ctx.slot_table
        .borrow_mut()
        .get_mut("skills.vigor")
        .unwrap()
        .set_per_seat_value(Seat(1), SlotValue::Number(10.0));
    {
        let mut reg = ctx.registry.borrow_mut();
        reg.advance_host_tick();
        recharge_defense_layers(&mut reg);
        let hp = reg.get_component::<HealthComponent>(pawn).unwrap();
        assert_eq!((hp.current, hp.max), (100.0, 150.0));
        // NPC reads its own `@state.tier = 3` => max 50 + 60 = 110.
        assert_eq!(
            reg.get_component::<HealthComponent>(npc).unwrap().max,
            110.0
        );
        // Medkit heals up to the new max 150.
        assert_eq!(grant_health(&mut reg, pawn, 80.0), GrantOutcome::Applied);
        assert_eq!(
            reg.get_component::<HealthComponent>(pawn).unwrap().current,
            150.0
        );
    }

    // P17: 150 HP replicates cleanly above the 100 HP level-start max.
    let identity = ReplicatedSlotIdentity::default();
    let mut host = HostStateReplication::new();
    host.register_client(CLIENT_A);
    let fingerprint = host.fingerprint(&ctx.slot_table.borrow(), &identity);
    host.ingest_frame(
        &ctx.slot_table.borrow(),
        &identity,
        &ctx.registry.borrow(),
        &owners,
        &WeaponOwners::new(),
    );
    let mut client_slots = SlotTable::new();
    client_slots
        .set_engine_numeric_range(
            "player.health",
            NumericRange {
                min: 0.0,
                max: f32::INFINITY,
            },
        )
        .unwrap();
    let rec = host.produce_for_client(CLIENT_A, 1).unwrap();
    ClientStateApply::new().apply_snapshot_state(
        &mut client_slots,
        &identity,
        1,
        &fingerprint,
        &rec,
    );
    assert_eq!(
        client_slots.get("player.health").unwrap().value,
        Some(SlotValue::Number(150.0))
    );

    // Lower vigor to -50 (raw max = -150 -> held at 1.0): HP clamps to 1.0 with NO damage or death events.
    ctx.slot_table
        .borrow_mut()
        .get_mut("skills.vigor")
        .unwrap()
        .set_per_seat_value(Seat(1), SlotValue::Number(-50.0));
    {
        let mut reg = ctx.registry.borrow_mut();
        reg.advance_host_tick();
        recharge_defense_layers(&mut reg);
        let hp = reg.get_component::<HealthComponent>(pawn).unwrap();
        assert_eq!((hp.current, hp.max), (1.0, 1.0));
        assert!(!hp.death_handled);
        assert!(reg.take_impact_dispatches().is_empty());
    }

    // P7: restore & respawn read the player's own vigor maximum.
    ctx.slot_table
        .borrow_mut()
        .get_mut("skills.vigor")
        .unwrap()
        .set_per_seat_value(Seat(1), SlotValue::Number(4.0));
    {
        let mut reg = ctx.registry.borrow_mut();
        settle_health_now(&mut reg, pawn, |p| {
            *p = HealthPendingSettle::Restore {
                carried: 115.0,
                warn_on_clamp: true,
            };
        });
        assert_eq!(
            reg.get_component::<HealthComponent>(pawn).unwrap().current,
            115.0
        );
        evaluate_health_max_on_respawn(&mut reg, pawn);
        assert_eq!(
            reg.get_component::<HealthComponent>(pawn).unwrap().max,
            120.0
        );
    }
}
