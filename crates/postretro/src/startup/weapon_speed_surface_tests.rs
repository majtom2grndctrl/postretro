// Weapon speeds across the production lifecycle: a level change arrives at
// each seat's own speed, a join seed applies at once, and a staged reload that
// edits only `weaponSpeed` reaches live wielders before any tick.
// See: context/lib/scripting.md §11 (Adopters) · context/lib/entity_model.md §Components

use std::collections::{BTreeSet, HashSet};

use log::Level;
use postretro_entities::components::weapon_speed::{
    WeaponSpeedComponent, reload_speed, switch_speed,
};
use postretro_entities::{
    ComponentKind, EntityId, ReplicationScope, ScriptCtx, SlotOwnership, SlotRecord, SlotSchema,
    SlotType, SlotValue,
};
use postretro_foundation::{IrNode, NumberOrIr, Seat, WeaponSpeedDescriptor};
use postretro_scripting_core::primitives_registry::PrimitiveRegistry;
use postretro_sim::scripting::builtins::data_archetype::{
    apply_data_archetype_dispatch, spawn_from_player_starts_with_carried_loadout,
};
use postretro_sim::scripting::builtins::net_descriptor::spawn_net_slot_pawn_with_carried_loadout;
use postretro_sim::sim::weapon_speeds::{WeaponSpeeds, evaluate_weapon_speeds};
use postretro_test_log_capture::LogCapture;
use serde_json::{Value, json};

use super::layer_lifecycle_surface_tests::{commit_staged, placement};
use crate::coop_fixture_tests::initialize_dev_mod;
use crate::scripting::primitives::register_all;
use crate::startup::lifecycle::tests::{script_ctx, test_app};

const HANDS_SLOT: &str = "stats.hands";

struct World {
    app: crate::App,
    ctx: ScriptCtx,
}

/// The dev mod with a per-owner `stats.hands` slot, 1 until written, and its
/// player descriptor switching at that value.
fn world() -> World {
    let mut app = test_app();
    let ctx = script_ctx(&app);
    let mut primitives = PrimitiveRegistry::new();
    register_all(&mut primitives, ctx.clone());
    initialize_dev_mod(&mut app, &primitives);
    ctx.data_registry.borrow_mut().recompose(&[]);
    ctx.registry.borrow_mut().clear_for_level_unload();
    ctx.slot_table
        .borrow_mut()
        .insert(
            HANDS_SLOT.into(),
            SlotRecord::new(SlotSchema {
                slot_type: SlotType::Number,
                default: Some(SlotValue::Number(1.0)),
                range: None,
                persist: true,
                readonly: false,
                ownership: SlotOwnership::Mod,
                network: ReplicationScope::None,
                per_owner: true,
                accumulate: None,
            }),
        )
        .unwrap();
    {
        let mut data = ctx.data_registry.borrow_mut();
        let mut player = data
            .entities
            .iter()
            .find(|descriptor| descriptor.canonical_name.as_deref() == Some("player"))
            .cloned()
            .expect("the dev mod declares a player descriptor");
        player.weapon_speed = Some(WeaponSpeedDescriptor {
            switch: Some(NumberOrIr::Ir(IrNode::Input {
                name: HANDS_SLOT.to_string(),
                owner: None,
            })),
            reload: Some(NumberOrIr::Literal(1.25)),
            attack: None,
        });
        data.upsert_entity_type(player);
    }
    WeaponSpeeds::install(&ctx);
    World { app, ctx }
}

impl World {
    /// The host pawn by player start and the joiner by net slot, each bound the
    /// way the seat table binds.
    fn materialize(&mut self) -> [EntityId; 2] {
        let descriptors = self.ctx.data_registry.borrow().entities.clone();
        let session = self.app.session.as_mut().unwrap();
        let seats = session
            .seat_table
            .get_or_insert_with(crate::netcode::SeatTable::local_only);
        if seats.seat_for_client(41).is_none() {
            assert_eq!(
                seats.admit_or_reclaim(41, None, false).unwrap().seat,
                Seat(1)
            );
        }
        let mut registry = self.ctx.registry.borrow_mut();
        let host = spawn_from_player_starts_with_carried_loadout(
            &[placement(0.0)],
            &descriptors,
            &mut registry,
            None,
            seats.carried_state(Seat(0)),
        )
        .unwrap()
        .pawn;
        let other = spawn_net_slot_pawn_with_carried_loadout(
            &placement(50.0),
            &descriptors,
            &mut registry,
            None,
            seats.carried_state(Seat(1)),
        )
        .unwrap();
        seats.bind_pawn(&mut registry, Seat(0), host);
        seats.bind_pawn(&mut registry, Seat(1), other);
        [host, other]
    }

    fn set_hands(&self, seat: Seat, value: f32) {
        self.ctx
            .slot_table
            .borrow_mut()
            .get_mut(HANDS_SLOT)
            .unwrap()
            .set_per_seat_value(seat, SlotValue::Number(value));
    }

    fn tick(&self) {
        let _pending = postretro_sim::sim::begin_tick(&self.ctx.registry, Some(&self.ctx));
        evaluate_weapon_speeds(&mut self.ctx.registry.borrow_mut());
    }
}

/// `(switch, reload)` as a switch or reload would read them.
fn speeds(ctx: &ScriptCtx, id: EntityId) -> (f32, f32) {
    let registry = ctx.registry.borrow();
    (switch_speed(&registry, id), reload_speed(&registry, id))
}

#[test]
fn a_level_change_arrives_at_each_seats_own_speed() {
    let mut w = world();
    w.set_hands(Seat(0), 2.0);
    let before = w.materialize();
    assert_eq!(before.map(|id| speeds(&w.ctx, id).0), [2.0, 1.0]);

    w.app.unload_level();
    assert_eq!(
        before.map(|id| speeds(&w.ctx, id)),
        [(1.0, 1.0); 2],
        "nothing outlives the pawns"
    );
    w.set_hands(Seat(1), 0.5);
    let after = w.materialize();
    let arrived = [(2.0, 1.25), (0.5, 1.25)];
    assert_eq!(after.map(|id| speeds(&w.ctx, id)), arrived);
    w.tick();
    assert_eq!(after.map(|id| speeds(&w.ctx, id)), arrived);
}

#[test]
fn a_join_seed_applies_to_the_joiners_speed_at_once() {
    let mut w = world();
    let [host, joiner] = w.materialize();
    w.tick();
    assert_eq!(speeds(&w.ctx, joiner), (1.0, 1.25));
    let mut ledger = postretro_scripting_core::store_identity::StoreIdentityLedger::empty();
    ledger
        .slots
        .insert(HANDS_SLOT.to_string(), "hands-id".to_string());
    crate::apply_host_join_seed(
        &w.ctx,
        &mut w.ctx.registry.borrow_mut(),
        Some(&ledger),
        &BTreeSet::from([HANDS_SLOT.to_string()]),
        Seat(1),
        [(
            "hands-id".to_string(),
            postretro_net::wire::JoinSeedValue::Number(3.0),
        )]
        .into(),
    );
    assert_eq!(speeds(&w.ctx, joiner), (3.0, 1.25), "no tick needed");
    assert_eq!(speeds(&w.ctx, host), (1.0, 1.25), "one seat's seed");
}

/// `a op b` over two constants: an expression no literal shortcut resolves.
fn constants(op: &str, a: f32, b: f32) -> Value {
    json!({
        "op": op,
        "a": {"op": "const", "value": a},
        "b": {"op": "const", "value": b},
    })
}

/// A manifest whose player and guard differ from the last one written only in
/// `weaponSpeed`; `None` leaves the block out.
fn write_manifest(root: &std::path::Path, player: Option<Value>, guard: Option<Value>) {
    let mut player_components = json!({
        "movement": {
            "capsule": {"radius": 0.4, "halfHeight": 0.8, "eyeHeight": 0.5},
            "ground": {"speed": {"walk": 7, "run": 11, "crouch": 3}, "accel": 10,
                "stepHeight": 0.3},
            "air": {"forwardSteer": 0, "accel": 0.7, "maxControlSpeed": 0.5,
                "bunnyHop": false, "jumps": 0, "jumpVelocity": 5.5, "jumpCeiling": 0},
            "fall": {"terminalVelocity": 40}
        }
    });
    let mut guard_components = json!({
        "behavior": {
            "initial": "engage", "moveSpeed": 3,
            "activities": {"engage": {"animation": "walk", "motion": "chaseTarget"}},
            "transitions": {}
        },
        // Placement dispatch skips a descriptor with neither mesh nor health.
        "health": {"max": 50}
    });
    for (components, speed) in [
        (&mut player_components, player),
        (&mut guard_components, guard),
    ] {
        if let Some(speed) = speed {
            components["weaponSpeed"] = speed;
        }
    }
    let manifest = json!({
        "name": "Speed reload", "id": "speed-reload", "version": "1",
        "entities": [
            {"canonicalName": "player", "components": player_components},
            {"canonicalName": "guard", "components": guard_components},
        ],
    });
    std::fs::write(
        root.join("start-script.js"),
        format!("globalThis.__postretroModManifest = {manifest};"),
    )
    .unwrap();
}

#[test]
fn a_staged_reload_of_only_the_speeds_reaches_live_wielders_before_any_tick() {
    let mut app = test_app();
    let root = tempfile::tempdir().unwrap();
    write_manifest(root.path(), Some(json!({"switch": 2})), None);
    commit_staged(&mut app, root.path());
    let ctx = script_ctx(&app);
    let descriptors = ctx.data_registry.borrow().entities.clone();
    let (pawn, guard) = {
        let mut registry = ctx.registry.borrow_mut();
        let pawn = spawn_from_player_starts_with_carried_loadout(
            &[placement(0.0)],
            &descriptors,
            &mut registry,
            None,
            None,
        )
        .unwrap()
        .pawn;
        let mut post = placement(50.0);
        post.classname = "guard".to_string();
        apply_data_archetype_dispatch(&[post], &descriptors, &HashSet::new(), &mut registry, None);
        let guard = registry
            .iter_with_kind(ComponentKind::Brain)
            .map(|(id, _)| id)
            .next()
            .expect("the guard spawned");
        (pawn, guard)
    };
    assert_eq!(speeds(&ctx, pawn), (2.0, 1.0));
    assert_eq!(speeds(&ctx, guard), (1.0, 1.0));

    // Change the player's to expressions and give the guard a block.
    write_manifest(
        root.path(),
        Some(json!({
            "switch": constants("add", 1.0, 2.0),
            "reload": constants("add", 1.0, 0.5),
        })),
        Some(json!({"switch": constants("add", 1.0, 3.0)})),
    );
    commit_staged(&mut app, root.path());
    assert_eq!(speeds(&ctx, pawn), (3.0, 1.5));
    assert_eq!(speeds(&ctx, guard), (4.0, 1.0));

    // A fault keeps the last good speed and warns once for the whole reload.
    write_manifest(
        root.path(),
        Some(json!({"switch": constants("div", 1.0, 0.0)})),
        None,
    );
    let logged = commit_staged(&mut app, root.path());
    let faults = logged
        .iter()
        .filter(|record| {
            record.level == Level::Warn
                && record
                    .message
                    .contains("descriptor `player` `components.weaponSpeed.switch` faulted")
        })
        .count();
    assert_eq!(faults, 1);
    assert_eq!(speeds(&ctx, pawn), (3.0, 1.0));
    assert_eq!(speeds(&ctx, guard), (1.0, 1.0));
    let capture = LogCapture::start();
    evaluate_weapon_speeds(&mut ctx.registry.borrow_mut());
    capture.assert_not_logged(Level::Warn, "faulted");
    drop(capture);

    write_manifest(root.path(), None, None);
    commit_staged(&mut app, root.path());
    let registry = ctx.registry.borrow();
    for id in [pawn, guard] {
        assert!(registry.exists(id));
        assert!(
            registry.get_component::<WeaponSpeedComponent>(id).is_err(),
            "no block, no component"
        );
    }
}
