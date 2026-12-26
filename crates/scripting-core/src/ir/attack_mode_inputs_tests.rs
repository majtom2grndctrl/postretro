// `attackMode.is(mode)` binding: listed modes bind in conditions and local
// reads, unlisted modes fail every bind, and reaction bodies refuse the read.
use crate::ctx::ScriptCtx;
use crate::data_descriptors::EntityTypeDescriptor;
use crate::ir::{BakedIr, CURRENT_IR_VERSION, IrNode, IrValue, bind, eval_value};
use crate::ir_player_scope::PlayerConditionScope;
use crate::ir_scopes::{DispatchScope, EntityScope, StoreScope};
use crate::slot_table::{
    ReplicationScope, SlotOwnership, SlotRecord, SlotSchema, SlotType, SlotValue,
};
use postretro_foundation::WeaponDescriptor;

fn is_mode(name: &str) -> BakedIr {
    BakedIr {
        version: CURRENT_IR_VERSION,
        output: None,
        root: IrNode::Input {
            name: format!("player.inAttackMode:{name}"),
            owner: None,
        },
    }
}

fn rifle(modes: &[&str]) -> EntityTypeDescriptor {
    let modes: Vec<_> = modes
        .iter()
        .map(|mode| serde_json::json!({ "name": mode }))
        .collect();
    let weapon: WeaponDescriptor = serde_json::from_value(serde_json::json!({
        "damage": 10.0,
        "range": 20.0,
        "resolution": "hitscan",
        "primary": { "trigger": "press", "recoveryMs": 100.0, "steps": [{ "kind": "shot" }] },
        "modes": modes,
    }))
    .unwrap();
    EntityTypeDescriptor {
        canonical_name: Some("rifle".to_owned()),
        ghost: false,
        faction: None,
        tolerance: None,
        inventory: None,
        light: None,
        emitter: None,
        npc_movement: None,
        movement: None,
        weapon: Some(weapon),
        weapon_speed: None,
        touchable: None,
        mesh: None,
        health: None,
        behavior: None,
        life_states: None,
        equipment: None,
        arms: None,
    }
}

fn set_local_mode(ctx: &ScriptCtx, mode: &str) {
    let mut table = ctx.slot_table.borrow_mut();
    if table.get("player.weapon.mode").is_none() {
        table
            .insert(
                "player.weapon.mode".into(),
                SlotRecord::new(SlotSchema {
                    slot_type: SlotType::String,
                    default: Some(SlotValue::String(String::new())),
                    range: None,
                    persist: false,
                    readonly: true,
                    ownership: SlotOwnership::Engine,
                    network: ReplicationScope::None,
                    per_owner: false,
                    accumulate: None,
                }),
            )
            .unwrap();
    }
    table
        .get_mut("player.weapon.mode")
        .unwrap()
        .write_value(Some(SlotValue::String(mode.into())));
}

fn ctx() -> ScriptCtx {
    let ctx = ScriptCtx::new();
    ctx.data_registry
        .borrow_mut()
        .replace_entity_types(vec![rifle(&["semi", "burst"])]);
    ctx
}

// A local read means this machine's player: it follows the published
// `player.weapon.mode` fact, the owner's prediction, at once.
#[test]
fn local_attack_mode_read_follows_this_machines_mode_fact() {
    let ctx = ctx();
    let scope = StoreScope::script(ctx.clone());
    let program = bind(&is_mode("burst"), &scope).unwrap();
    for (mode, expected) in [("burst", true), ("semi", false), ("", false)] {
        set_local_mode(&ctx, mode);
        assert_eq!(
            eval_value(&program, &scope),
            IrValue::Bool(expected),
            "{mode:?}"
        );
    }
}

// Unlisted modes fail every scope that reads attack modes; a reaction body
// refuses even a listed mode, since it holds no evaluated player.
#[test]
fn attack_mode_reads_bind_only_listed_modes_where_a_player_is_meant() {
    let ctx = ctx();
    let condition = PlayerConditionScope::new(ctx.clone());
    assert!(bind(&is_mode("burst"), &condition).is_ok());
    assert!(bind(&is_mode("burst"), &StoreScope::script(ctx.clone())).is_ok());
    for missing in ["auto", "", "Burst"] {
        assert!(bind(&is_mode(missing), &condition).is_err(), "{missing:?}");
        assert!(
            bind(&is_mode(missing), &StoreScope::script(ctx.clone())).is_err(),
            "{missing:?}"
        );
    }
    assert!(bind(&is_mode("burst"), &DispatchScope::script(ctx.clone(), &[])).is_err());
    assert!(
        bind(
            &is_mode("burst"),
            &DispatchScope::player_event(ctx.clone(), &[])
        )
        .is_err()
    );
    assert!(bind(&is_mode("burst"), &EntityScope::impact(ctx.clone())).is_err());

    // A reload that drops `semi` leaves its number unused: it no longer binds.
    ctx.data_registry
        .borrow_mut()
        .replace_entity_types(vec![rifle(&["auto", "burst"])]);
    assert!(bind(&is_mode("semi"), &condition).is_err());
    assert!(bind(&is_mode("auto"), &condition).is_ok());
}
