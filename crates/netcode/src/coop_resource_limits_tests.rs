// Co-op resource limits: mid-level belt upgrade raises one player's shell max
// on the next tick, replicates owner-privately to that player alone, unblocks a
// pickup, and survives save/restore round-trip (AC 13).
// See: context/lib/items.md §1 · context/lib/networking.md

use std::sync::Arc;

use postretro_combat_model::CarriedState;
use postretro_entities::components::ammo_reserve::{AmmoReserve, settle_resources_now};
use postretro_entities::components::grant::{GrantOutcome, grant_resource};
use postretro_entities::slot_table::{
    NumericRange, ReplicationScope, SlotOwnership, SlotRecord, SlotSchema, SlotType, SlotValue,
};
use postretro_entities::{EntityRegistry, ScriptCtx, SlotTable, Transform};
use postretro_foundation::resources::{ResourceDeclaration, ResourceVocabulary};
use postretro_foundation::{IrNode, IrValue, NumberOrIr, Seat};

use crate::command_queue::{MovementOwners, WeaponOwners};
use crate::sim::resource_parameters::{ResourceParameters, evaluate_resource_parameters};
use crate::state_slots::{
    ClientStateApply, HostStateReplication, ReplicatedSlotIdentity, ReplicatedSlotSchema,
};

const CLIENT_A: u64 = 1;
const CLIENT_B: u64 = 2;

fn belt_schema() -> SlotRecord {
    SlotRecord::new(SlotSchema {
        slot_type: SlotType::Number,
        default: Some(SlotValue::Number(0.0)),
        range: Some(NumericRange {
            min: 0.0,
            max: 10.0,
        }),
        persist: true,
        readonly: false,
        ownership: SlotOwnership::Mod,
        network: ReplicationScope::OwnerPrivatePlayer,
        per_owner: true,
        accumulate: None,
    })
}

fn setup_ctx() -> ScriptCtx {
    let ctx = ScriptCtx::new();
    {
        let mut slots = ctx.slot_table.borrow_mut();
        slots
            .insert("skills.belt".to_string(), belt_schema())
            .unwrap();
        slots.replace_player_resource_slots(&["shells".to_string()]);
    }
    let vocab = Arc::new(ResourceVocabulary {
        resources: vec![ResourceDeclaration {
            name: "shells".to_string(),
            max: NumberOrIr::Ir(IrNode::Add {
                a: Box::new(IrNode::Mul {
                    a: Box::new(IrNode::Input {
                        name: "skills.belt".to_string(),
                        owner: None,
                    }),
                    b: Box::new(IrNode::Const {
                        value: IrValue::Number(10.0),
                    }),
                }),
                b: Box::new(IrNode::Const {
                    value: IrValue::Number(50.0),
                }),
            }),
            refill: None,
        }],
    });
    ctx.registry.borrow_mut().set_resource_vocabulary(vocab);
    ResourceParameters::install(&ctx);
    ctx
}

fn spawn_seated(
    reg: &mut EntityRegistry,
    owners: &mut MovementOwners,
    client: u64,
    seat: Seat,
) -> postretro_entities::EntityId {
    let pawn = reg.spawn(Transform::default());
    let vocab = reg.resources().clone();
    let mut reserve = AmmoReserve::from_vocabulary(&vocab);
    reserve.set_exact("shells", 50);
    reg.set_component(pawn, reserve).unwrap();
    reg.bind_pawn_seat(pawn, seat);
    owners.set(pawn, client);
    pawn
}

#[test]
fn mid_level_belt_upgrade_raises_one_players_shell_max_replicates_unblocks_pickup_and_saves() {
    let ctx = setup_ctx();
    let mut owners = MovementOwners::new();
    let (pawn_a, pawn_b) = {
        let mut reg = ctx.registry.borrow_mut();
        let a = spawn_seated(&mut reg, &mut owners, CLIENT_A, Seat(1));
        let b = spawn_seated(&mut reg, &mut owners, CLIENT_B, Seat(2));
        evaluate_resource_parameters(&mut reg);
        // Pickup refused at 50/50 before belt upgrade.
        assert_eq!(
            grant_resource(&mut reg, a, "shells", 5.0),
            GrantOutcome::Unchanged
        );
        (a, b)
    };

    // Upgrade player A's belt mid-level (0 -> 2 => shell max 50 -> 70).
    ctx.slot_table
        .borrow_mut()
        .get_mut("skills.belt")
        .unwrap()
        .set_per_seat_value(Seat(1), SlotValue::Number(2.0));
    {
        let mut reg = ctx.registry.borrow_mut();
        reg.advance_host_tick();
        evaluate_resource_parameters(&mut reg);
        assert_eq!(
            reg.get_component::<AmmoReserve>(pawn_a)
                .unwrap()
                .max_for("shells"),
            Some(70)
        );
        assert_eq!(
            reg.get_component::<AmmoReserve>(pawn_a)
                .unwrap()
                .available("shells"),
            50,
            "raising max adds nothing"
        );
        assert_eq!(
            reg.get_component::<AmmoReserve>(pawn_b)
                .unwrap()
                .max_for("shells"),
            Some(50),
            "other player's limit stays unchanged"
        );
    }

    // Replicate owner-private slots to both clients.
    let identity = ReplicatedSlotIdentity::default();
    let mut host = HostStateReplication::new();
    host.register_client(CLIENT_A);
    host.register_client(CLIENT_B);
    let schema = ReplicatedSlotSchema::build(&ctx.slot_table.borrow(), &identity);
    let fingerprint = host.fingerprint(&ctx.slot_table.borrow(), &identity);
    host.ingest_frame(
        &ctx.slot_table.borrow(),
        &identity,
        &ctx.registry.borrow(),
        &owners,
        &WeaponOwners::new(),
    );
    let mut client_a_slots = SlotTable::new();
    client_a_slots.replace_player_resource_slots(&["shells".to_string()]);
    let mut client_b_slots = SlotTable::new();
    client_b_slots.replace_player_resource_slots(&["shells".to_string()]);
    let rec_a = host.produce_for_client(CLIENT_A, 1).unwrap();
    let rec_b = host.produce_for_client(CLIENT_B, 1).unwrap();
    ClientStateApply::new().apply_snapshot_state(
        &mut client_a_slots,
        &identity,
        1,
        &fingerprint,
        &rec_a,
    );
    ClientStateApply::new().apply_snapshot_state(
        &mut client_b_slots,
        &identity,
        1,
        &fingerprint,
        &rec_b,
    );
    let _ = schema;
    assert_eq!(
        client_a_slots
            .get("player.resource.shells.max")
            .unwrap()
            .value,
        Some(SlotValue::Number(70.0))
    );
    assert_eq!(
        client_b_slots
            .get("player.resource.shells.max")
            .unwrap()
            .value,
        Some(SlotValue::Number(50.0))
    );

    // Pickup refused earlier now succeeds for player A.
    {
        let mut reg = ctx.registry.borrow_mut();
        assert_eq!(
            grant_resource(&mut reg, pawn_a, "shells", 5.0),
            GrantOutcome::Applied
        );
        assert_eq!(
            reg.get_component::<AmmoReserve>(pawn_a)
                .unwrap()
                .available("shells"),
            55
        );
    }

    // Save/restore round-trip keeps the upgraded count without clamping to 50.
    let saved_reserve = ctx
        .registry
        .borrow()
        .get_component::<AmmoReserve>(pawn_a)
        .unwrap()
        .clone();
    let record = crate::scripting::save_files::LoadoutRecord::from_carried(Some(&CarriedState {
        reserve: saved_reserve,
        warn_on_clamp: true,
        ..Default::default()
    }));
    let mut warnings = Vec::new();
    let restored = record.to_carried(&mut warnings).unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    let mut reg = ctx.registry.borrow_mut();
    let pawn_a2 = spawn_seated(&mut reg, &mut owners, CLIENT_A, Seat(1));
    let vocab = reg.resources().clone();
    let mut r = reg.get_component::<AmmoReserve>(pawn_a2).unwrap().clone();
    r.restore_carried(&restored.reserve, &vocab, true);
    reg.set_component(pawn_a2, r).unwrap();
    settle_resources_now(&mut reg, pawn_a2, |_| {});
    assert_eq!(
        reg.get_component::<AmmoReserve>(pawn_a2)
            .unwrap()
            .max_for("shells"),
        Some(70)
    );
    assert_eq!(
        reg.get_component::<AmmoReserve>(pawn_a2)
            .unwrap()
            .available("shells"),
        55
    );
}
