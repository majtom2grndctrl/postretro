// Weapon speeds on the host: clamps and last-good faults, what each tick
// evaluates, the sites that evaluate on demand, and hot reload through the
// real refresh planner.
// See: context/lib/scripting.md §11 (Adopters) · context/lib/entity_model.md §Components

use glam::Vec3;
use log::Level;
use postretro_entities::components::inventory::Inventory;
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::components::weapon_speed::{
    WeaponSpeedComponent, reload_speed, switch_speed,
};
use postretro_entities::components::wieldable_state::WieldableState;
use postretro_entities::registry::EntityId;
use postretro_entities::slot_table::{SlotRecord, SlotSchema, SlotValue};
use postretro_entities::{EntityTypeDescriptor, InventoryDescriptor, RespawnPlacement, ScriptCtx};
use postretro_foundation::{
    ARCHETYPE_TOLERANCE_STATE_FIELD, NumberOrIr, Seat, WeaponSpeedDescriptor,
};
use postretro_scripting_core::refresh_plan::{
    apply_descriptor_refresh_plan, plan_descriptor_refresh,
};
use postretro_test_log_capture::LogCapture;
use serde_json::json;

use super::defense_parameter_tests::{
    approx, constant, div, expr, input, lit, mul, set_global, slot,
};
use super::entity_expressions::EVALUATIONS;
use super::teleport_tick_tests::trigger_movement_descriptor;
use super::weapon_speeds::{WeaponSpeeds, evaluate_weapon_speeds, reevaluate_weapon_speeds};
use super::*;
use crate::scripting::builtins::data_archetype_test_fixtures::{
    behavior_enemy_descriptor, materialize_equipment_fixture, placement,
};
use crate::scripting::builtins::net_descriptor::spawn_net_slot_pawn;
use crate::scripting::builtins::npc_equipment::resolved_weapon_names;

mod action_timing_tests;
mod client_pass_tests;
mod npc_timing_tests;
mod step_stress_tests;

const DT: f32 = 1.0 / 60.0;

fn speeds(switch: Option<NumberOrIr>, reload: Option<NumberOrIr>) -> Option<WeaponSpeedDescriptor> {
    Some(WeaponSpeedDescriptor { switch, reload })
}

fn npc(name: &str, weapon_speed: Option<WeaponSpeedDescriptor>) -> EntityTypeDescriptor {
    let mut descriptor = behavior_enemy_descriptor(name);
    descriptor.mesh = None;
    descriptor.weapon_speed = weapon_speed;
    descriptor
}

/// A player holding one `rifle`.
fn player(weapon_speed: Option<WeaponSpeedDescriptor>) -> EntityTypeDescriptor {
    let mut descriptor = npc("player", weapon_speed);
    descriptor.behavior = None;
    descriptor.movement = Some(trigger_movement_descriptor());
    descriptor.inventory = Some(InventoryDescriptor {
        loadout: vec!["rifle".to_string()],
    });
    descriptor
}

fn rifle() -> EntityTypeDescriptor {
    let mut descriptor = npc("rifle", None);
    descriptor.behavior = None;
    descriptor.weapon = Some(
        serde_json::from_value(json!({
            "damage": 5, "range": 20, "resolution": "hitscan",
            "primary": {"trigger": "press", "recoveryMs": 100, "steps": [{"kind": "shot"}]},
        }))
        .unwrap(),
    );
    descriptor
}

/// A host session with global `tune.*` slots, the per-owner slot `seat.speed`
/// at 1 and the installed evaluator. `tune.unset` holds no value.
fn session(descriptors: Vec<EntityTypeDescriptor>) -> ScriptCtx {
    let ctx = ScriptCtx::new();
    {
        let mut table = ctx.slot_table.borrow_mut();
        for (name, value) in [("tune.speed", 1.0), ("tune.divisor", 1.0)] {
            table.insert(name.to_string(), slot(value, false)).unwrap();
        }
        table
            .insert("seat.speed".to_string(), slot(1.0, true))
            .unwrap();
        let unset = SlotRecord::new(SlotSchema {
            default: None,
            ..slot(0.0, false).schema
        });
        table.insert("tune.unset".to_string(), unset).unwrap();
    }
    {
        let mut data = ctx.data_registry.borrow_mut();
        for descriptor in descriptors {
            data.upsert_entity_type(descriptor);
        }
    }
    WeaponSpeeds::install(&ctx);
    ctx
}

fn set_seat(ctx: &ScriptCtx, seat: Seat, value: f32) {
    ctx.slot_table
        .borrow_mut()
        .get_mut("seat.speed")
        .unwrap()
        .set_per_seat_value(seat, SlotValue::Number(value));
}

/// Place one NPC through the map-placement materializer.
fn spawn_npc(ctx: &ScriptCtx, name: &str) -> EntityId {
    let descriptors = ctx.data_registry.borrow().entities.clone();
    let descriptor = descriptors
        .iter()
        .find(|descriptor| descriptor.canonical_name.as_deref() == Some(name))
        .unwrap();
    materialize_equipment_fixture(
        &mut ctx.registry.borrow_mut(),
        descriptor,
        &placement(name, &[]),
        &resolved_weapon_names(&descriptors),
    )
}

/// Spawn the player pawn the host's network-slot path does. No seat owns it.
fn spawn_player(ctx: &ScriptCtx) -> EntityId {
    let descriptors = ctx.data_registry.borrow().entities.clone();
    spawn_net_slot_pawn(
        &placement("player_spawn", &[]),
        &descriptors,
        &mut ctx.registry.borrow_mut(),
        None,
    )
    .unwrap()
}

/// `(switch, reload)` as a switch or reload would read them.
fn read(ctx: &ScriptCtx, id: EntityId) -> (f32, f32) {
    let registry = ctx.registry.borrow();
    (switch_speed(&registry, id), reload_speed(&registry, id))
}

fn tick(ctx: &ScriptCtx) {
    let mut registry = ctx.registry.borrow_mut();
    registry.advance_host_tick();
    evaluate_weapon_speeds(&mut registry);
}

/// One authoritative tick. `mid_tick` runs in its AI stage, after the tick
/// start and before the tick's weapon commands.
fn simulate(ctx: &ScriptCtx, mut mid_tick: impl FnMut(&mut EntityRegistry)) {
    let mut progress = ProgressTracker::new();
    let mut movers = MoverTickStateTable::default();
    simulate_tick(
        ctx.registry.clone(),
        &CollisionWorld::from_triangles_for_test(
            vec![
                Vec3::new(-200.0, 0.0, -200.0),
                Vec3::new(200.0, 0.0, -200.0),
                Vec3::new(200.0, 0.0, 200.0),
                Vec3::new(-200.0, 0.0, 200.0),
            ],
            vec![[0, 2, 1], [0, 3, 2]],
        ),
        &HitZoneStore::new(),
        None,
        EnvironmentView::level_only(0.0),
        None,
        0.0,
        &mut progress,
        |registry, _, _, _| {
            mid_tick(registry);
            AiTickResult {
                events: Vec::new(),
                projectile_spawns: Vec::new(),
            }
        },
        &[],
        &mut movers,
        &[],
        &super::tests::sim_command(false, false),
        |_| PostMovementCommand {
            aim_origin: Vec3::ZERO,
            aim_direction: Vec3::NEG_Z,
        },
        DT,
        None,
        |_| {},
    );
}

/// Swap the descriptor of the same name the way a hot reload does: plan
/// against the live registry, apply, commit, rebind, evaluate.
fn hot_reload(ctx: &ScriptCtx, edited: EntityTypeDescriptor) {
    let old = ctx.data_registry.borrow().entities.clone();
    let mut new = old.clone();
    let index = new
        .iter()
        .position(|descriptor| descriptor.canonical_name == edited.canonical_name)
        .unwrap();
    new[index] = edited;
    let plan = plan_descriptor_refresh(&old, &new, &ctx.registry.borrow());
    apply_descriptor_refresh_plan(&plan, &mut ctx.registry.borrow_mut()).unwrap();
    ctx.data_registry.borrow_mut().replace_entity_types(new);
    WeaponSpeeds::install(ctx);
    reevaluate_weapon_speeds(&mut ctx.registry.borrow_mut());
}

fn evaluations(run: impl FnOnce()) -> usize {
    EVALUATIONS.with(|count| count.set(0));
    run();
    EVALUATIONS.with(|count| count.get())
}

fn fault_warnings(capture: &LogCapture, descriptor: &str, entry: &str) -> usize {
    let body = format!("descriptor `{descriptor}` `components.weaponSpeed.{entry}` faulted");
    capture
        .records()
        .iter()
        .filter(|record| record.level == Level::Warn && record.message.contains(&body))
        .count()
}

#[test]
fn speed_clamps_faults_and_warns_once() {
    let capture = LogCapture::start();
    let quotient = || expr(div(input("tune.speed"), input("tune.divisor")));
    let steady = || npc("steady", speeds(Some(quotient()), Some(quotient())));
    let ctx = session(vec![
        steady(),
        // Neither entry has ever evaluated well: a missing value, and 1 / 0.
        npc(
            "broken",
            speeds(
                Some(expr(input("tune.unset"))),
                Some(expr(div(constant(1.0), input("tune.divisor")))),
            ),
        ),
    ]);
    let ids = [spawn_npc(&ctx, "steady"), spawn_npc(&ctx, "steady")];

    for (authored, clamped) in [(50.0, 10.0), (0.01, 0.1), (-3.0, 0.1), (2.5, 2.5)] {
        set_global(&ctx, "tune.speed", authored);
        tick(&ctx);
        for id in ids {
            assert_eq!(read(&ctx, id), (clamped, clamped), "authored {authored}");
        }
    }
    capture.assert_not_logged(Level::Warn, "faulted");

    set_global(&ctx, "tune.divisor", 0.0);
    let broken = [spawn_npc(&ctx, "broken"), spawn_npc(&ctx, "broken")];
    for _ in 0..30 {
        tick(&ctx);
    }
    for id in ids {
        assert_eq!(read(&ctx, id), (2.5, 2.5), "a fault keeps the last good");
    }
    for id in broken {
        assert_eq!(read(&ctx, id), (1.0, 1.0), "no good value yet");
    }
    for descriptor in ["steady", "broken"] {
        for entry in ["switch", "reload"] {
            let count = fault_warnings(&capture, descriptor, entry);
            assert_eq!(count, 1, "{descriptor} {entry}");
        }
    }

    hot_reload(&ctx, steady());
    for _ in 0..30 {
        tick(&ctx);
    }
    assert_eq!(fault_warnings(&capture, "steady", "switch"), 2);
    assert_eq!(fault_warnings(&capture, "broken", "reload"), 2);
    assert_eq!(read(&ctx, ids[0]), (2.5, 2.5), "a reload keeps it too");
}

#[test]
fn tick_start_evaluates_before_begins() {
    let ctx = session(vec![npc(
        "guard",
        speeds(
            Some(expr(input("tune.speed"))),
            Some(expr(input("@state.haste"))),
        ),
    )]);
    let id = spawn_npc(&ctx, "guard");
    let write = |registry: &mut EntityRegistry, value: f32| {
        set_global(&ctx, "tune.speed", value);
        registry
            .entity_state_mut(id)
            .unwrap()
            .set("haste", value + 1.0);
    };
    write(&mut ctx.registry.borrow_mut(), 2.0);
    let mut seen = Vec::new();
    for later in [4.0, 6.0] {
        simulate(&ctx, |registry| {
            write(registry, later);
            seen.push((switch_speed(registry, id), reload_speed(registry, id)));
        });
    }
    assert_eq!(
        seen,
        [(2.0, 3.0), (4.0, 5.0)],
        "a write before the step counts this tick, one after it the next"
    );
}

#[test]
fn a_tick_evaluates_only_expressions_and_shares_a_global_one() {
    let ctx = session(vec![
        npc("literal", speeds(Some(lit(2.0)), Some(lit(0.5)))),
        npc("omitted", speeds(None, None)),
        npc("global", speeds(Some(expr(input("tune.speed"))), None)),
        npc(
            "own",
            speeds(Some(expr(input("@state.haste"))), Some(lit(3.0))),
        ),
    ]);
    let mut literal = Vec::new();
    let spawned = evaluations(|| {
        literal = (0..4).map(|_| spawn_npc(&ctx, "literal")).collect();
        spawn_npc(&ctx, "omitted");
    });
    assert_eq!(spawned, 0, "a literal resolves at spawn");
    let ticked = evaluations(|| (0..60).for_each(|_| tick(&ctx)));
    assert_eq!(ticked, 0, "and on no tick");
    assert_eq!(read(&ctx, literal[0]), (2.0, 0.5));

    let global: Vec<_> = (0..20).map(|_| spawn_npc(&ctx, "global")).collect();
    set_global(&ctx, "tune.speed", 1.5);
    assert_eq!(evaluations(|| tick(&ctx)), 1, "one result serves all 20");
    for id in global {
        assert_eq!(read(&ctx, id), (1.5, 1.0));
    }

    let own: Vec<_> = (0..3).map(|_| spawn_npc(&ctx, "own")).collect();
    for (index, &id) in own.iter().enumerate() {
        ctx.registry
            .borrow_mut()
            .entity_state_mut(id)
            .unwrap()
            .set("haste", 2.0 + index as f32);
    }
    assert_eq!(evaluations(|| tick(&ctx)), 1 + 3, "own state is per entity");
    for (index, id) in own.into_iter().enumerate() {
        assert_eq!(read(&ctx, id), (2.0 + index as f32, 3.0));
    }
}

#[test]
fn a_spawned_npc_reads_its_tolerance_and_the_live_store() {
    let tolerance = format!("@state.{ARCHETYPE_TOLERANCE_STATE_FIELD}");
    let mut guard = npc(
        "guard",
        speeds(
            Some(expr(mul(input(&tolerance), constant(4.0)))),
            Some(expr(input("tune.speed"))),
        ),
    );
    guard.tolerance = Some(0.5);
    let ctx = session(vec![guard]);
    // Mid-tick: the shared tick-start result must not serve a later spawn.
    let early = spawn_npc(&ctx, "guard");
    tick(&ctx);
    set_global(&ctx, "tune.speed", 3.0);
    let late = spawn_npc(&ctx, "guard");
    assert_eq!(read(&ctx, early), (2.0, 1.0));
    assert_eq!(read(&ctx, late), (2.0, 3.0));
}

#[test]
fn a_seat_bind_evaluates_the_seats_own_value() {
    let capture = LogCapture::start();
    let ctx = session(vec![
        player(speeds(
            Some(expr(input("seat.speed"))),
            Some(expr(input("tune.speed"))),
        )),
        rifle(),
    ]);
    set_global(&ctx, "tune.speed", 1.25);
    set_seat(&ctx, Seat(4), 2.0);
    let pawn = spawn_player(&ctx);
    tick(&ctx);
    assert_eq!(read(&ctx, pawn), (1.0, 1.25), "the seat read waits");
    capture.assert_not_logged(Level::Warn, "faulted");
    ctx.registry.borrow_mut().bind_pawn_seat(pawn, Seat(4));
    assert_eq!(read(&ctx, pawn), (2.0, 1.25), "no tick needed");
}

#[test]
fn a_respawn_evaluates_as_it_drains() {
    let ctx = session(vec![
        player(speeds(Some(expr(input("seat.speed"))), None)),
        rifle(),
    ]);
    {
        let mut placements = ctx.respawn_placements.borrow_mut();
        placements.map_order = vec![RespawnPlacement {
            map_index: 0,
            foot_anchor: Vec3::X * 8.0,
            yaw: 0.0,
        }];
        placements.first_player = Some(0);
        placements.seats.insert(Seat(0), 0);
    }
    let pawn = spawn_player(&ctx);
    ctx.registry.borrow_mut().bind_pawn_seat(pawn, Seat(0));
    assert_eq!(read(&ctx, pawn), (1.0, 1.0));
    set_seat(&ctx, Seat(0), 3.0);
    crate::respawn_commands::enqueue_respawns(&ctx, &ctx.registry.borrow(), &[pawn], None, None);
    let _pending = begin_tick(&ctx.registry, Some(&ctx));
    assert_eq!(read(&ctx, pawn), (3.0, 1.0));
}

#[test]
fn a_connected_client_evaluates_no_speed() {
    let capture = LogCapture::start();
    let ctx = session(vec![npc(
        "guard",
        speeds(
            Some(expr(input("tune.unset"))),
            Some(expr(input("tune.speed"))),
        ),
    )]);
    ctx.owner_slot_writes_enabled.set(false);
    set_global(&ctx, "tune.speed", 2.0);
    let count = evaluations(|| {
        let id = spawn_npc(&ctx, "guard");
        tick(&ctx);
        reevaluate_weapon_speeds(&mut ctx.registry.borrow_mut());
        assert_eq!(read(&ctx, id), (1.0, 1.0));
    });
    assert_eq!(count, 0);
    capture.assert_not_logged(Level::Warn, "faulted");
}

/// Everything a switch or reload in flight times itself by.
fn weapon_timers(ctx: &ScriptCtx, weapon: EntityId) -> (WieldableState, [u32; 3], u64) {
    let registry = ctx.registry.borrow();
    let weapon = registry.get_component::<WeaponComponent>(weapon).unwrap();
    (
        weapon.state,
        [
            weapon.state_remaining_ms,
            weapon.state_total_ms,
            weapon.cooldown_remaining_ms.to_bits(),
        ],
        weapon.state_elapsed_sub_ms.to_bits(),
    )
}

#[test]
fn hot_reload_reevaluates_speeds() {
    let own = |weapon_speed| npc("guard", weapon_speed);
    let ctx = session(vec![
        player(speeds(Some(lit(2.0)), Some(expr(input("tune.speed"))))),
        own(None),
        npc("bystander", None),
        rifle(),
    ]);
    set_global(&ctx, "tune.speed", 1.5);
    let pawn = spawn_player(&ctx);
    ctx.registry.borrow_mut().bind_pawn_seat(pawn, Seat(0));
    let guard = spawn_npc(&ctx, "guard");
    let bystander = spawn_npc(&ctx, "bystander");
    assert_eq!(read(&ctx, pawn), (2.0, 1.5));
    assert_eq!(read(&ctx, guard), (1.0, 1.0));

    // A raise in flight.
    let weapon = {
        let mut registry = ctx.registry.borrow_mut();
        let inventory = registry.get_component::<Inventory>(pawn).unwrap();
        let weapon = inventory.wieldables[inventory.active_slot].unwrap();
        let mut component = registry
            .get_component::<WeaponComponent>(weapon)
            .unwrap()
            .clone();
        component.state = WieldableState::Raising;
        component.state_remaining_ms = 180;
        component.state_total_ms = 300;
        component.state_elapsed_sub_ms = 0.25;
        component.cooldown_remaining_ms = 180.5;
        registry.set_component(weapon, component).unwrap();
        weapon
    };
    let in_flight = weapon_timers(&ctx, weapon);

    // Only `weaponSpeed` differs in every edit below, and no tick runs.
    // Changed, on a player: a literal, and one expression for another.
    hot_reload(
        &ctx,
        player(speeds(
            Some(lit(4.0)),
            Some(expr(mul(input("tune.speed"), constant(2.0)))),
        )),
    );
    assert_eq!(read(&ctx, pawn), (4.0, 3.0));
    // A literal becomes an expression, and an entry goes away.
    hot_reload(&ctx, player(speeds(Some(expr(input("seat.speed"))), None)));
    assert_eq!(read(&ctx, pawn), (1.0, 1.0));
    set_seat(&ctx, Seat(0), 2.25);
    tick(&ctx);
    assert!(approx(read(&ctx, pawn).0, 2.25), "the new expression ticks");

    // Added to, then removed from, a live NPC.
    hot_reload(
        &ctx,
        own(speeds(Some(expr(input("tune.speed"))), Some(lit(0.5)))),
    );
    assert_eq!(read(&ctx, guard), (1.5, 0.5));
    hot_reload(&ctx, own(None));
    assert_eq!(read(&ctx, guard), (1.0, 1.0));

    // Removed from the player.
    hot_reload(&ctx, player(None));
    assert_eq!(read(&ctx, pawn), (1.0, 1.0));
    let registry = ctx.registry.borrow();
    for id in [pawn, guard, bystander] {
        assert!(
            registry.get_component::<WeaponSpeedComponent>(id).is_err(),
            "no block, no component"
        );
    }
    drop(registry);
    assert_eq!(weapon_timers(&ctx, weapon), in_flight);
}
