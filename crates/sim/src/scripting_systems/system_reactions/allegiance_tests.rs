// `setFriendlyFire`: the step's strict parse and the frame-end writer.

use postretro_entities::{
    DEFAULT_ENEMY_FACTION_INDEX, DEFAULT_ENEMY_FACTION_NAME, FactionDescriptor, FactionRegistry,
    FriendlyFireDefaultsDescriptor, FriendlyFireDescriptor, FriendlyFireDispatch,
    FriendlyFireRowDescriptor, FriendlyFireShots, LiveFriendlyFire, PLAYER_FACTION_INDEX,
    PLAYER_FACTION_NAME, ScriptCtx,
};
use postretro_foundation::defense::{DamageTypeDeclaration, DefenseVocabulary};
use postretro_scripting_core::reaction_registry::{
    SystemCommandQueue, SystemReactionCommand, SystemReactionRegistry,
};
use serde_json::json;

use super::{
    apply_adjust_sentiment, apply_set_friendly_fire, apply_set_sentiment,
    register_system_reaction_primitives,
};

const DRONES: f32 = 2.0;

fn context() -> ScriptCtx {
    let ctx = ScriptCtx::new();
    let factions = FactionRegistry::from_descriptors(vec![FactionDescriptor {
        name: "drones".to_string(),
    }])
    .unwrap()
    .with_friendly_fire(
        [FriendlyFireDescriptor {
            from_faction: PLAYER_FACTION_NAME.to_string(),
            to_faction: "drones".to_string(),
            row: FriendlyFireRowDescriptor::damage(0.0),
        }],
        &FriendlyFireDefaultsDescriptor::default(),
    )
    .unwrap();
    let mut data = ctx.data_registry.borrow_mut();
    data.defense = std::sync::Arc::new(DefenseVocabulary {
        damage_types: vec![DamageTypeDeclaration {
            name: "mend".to_string(),
            matrix: Default::default(),
        }],
        ..Default::default()
    });
    data.replace_factions(
        factions,
        &mut ctx.faction_sentiment.borrow_mut(),
        &mut ctx.friendly_fire.borrow_mut(),
    );
    drop(data);
    ctx
}

fn dispatch(args: serde_json::Value) -> Result<Vec<SystemReactionCommand>, String> {
    let mut registry = SystemReactionRegistry::new();
    register_system_reaction_primitives(&mut registry);
    let queue = SystemCommandQueue::new();
    registry
        .dispatch("setFriendlyFire", &args, &queue)
        .map_err(|error| format!("{error:?}"))?;
    Ok(queue.take())
}

fn damage(ctx: &ScriptCtx, from: f32, to: f32) -> f32 {
    let data = ctx.data_registry.borrow();
    let overlay = ctx.friendly_fire.borrow();
    LiveFriendlyFire::new(&data.factions, &overlay)
        .verdict(from, to, None)
        .damage_scale
}

#[test]
fn set_friendly_fire_step_reads_the_manifest_row_keys() {
    let commands = dispatch(json!({
        "from": PLAYER_FACTION_NAME,
        "to": "drones",
        "damage": 0,
        "dispatch": [{ "kind": "damageType", "name": "mend" }],
        "shots": "stop",
    }))
    .expect("the row is well formed");
    assert_eq!(
        commands,
        [SystemReactionCommand::SetFriendlyFire {
            from: PLAYER_FACTION_NAME.to_string(),
            to: "drones".to_string(),
            row: FriendlyFireRowDescriptor {
                dispatch: Some(FriendlyFireDispatch::Types(vec!["mend".to_string()])),
                shots: Some(FriendlyFireShots::Stop),
                ..FriendlyFireRowDescriptor::damage(0.0)
            },
        }]
    );
    for (args, needle) in [
        (
            json!({ "from": "drones", "to": "drones" }),
            "missing required `damage`",
        ),
        (
            json!({ "from": "drones", "to": "drones", "damage": -1 }),
            "`damage` must be finite",
        ),
        (
            json!({ "from": "drones", "to": "drones", "damage": 1, "push": 1 }),
            "unknown key `push`",
        ),
        (
            json!({ "to": "drones", "damage": 1 }),
            "`from` must be a faction name",
        ),
        (
            json!({ "from": "drones", "to": "drones", "damage": 1, "shots": "maybe" }),
            "`shots` must be",
        ),
        (
            json!({ "from": "drones", "to": "drones", "damage": 1, "dispatch": ["mend"] }),
            "bare string",
        ),
    ] {
        let error = dispatch(args).expect_err(needle);
        assert!(error.contains(needle), "{needle}: {error}");
    }
}

#[test]
fn friendly_fire_drain_writes_the_live_row_and_restoring_the_table_leaves_none() {
    let ctx = context();
    assert_eq!(damage(&ctx, PLAYER_FACTION_INDEX, DRONES), 0.0);
    apply_set_friendly_fire(
        &ctx,
        PLAYER_FACTION_NAME,
        "drones",
        &FriendlyFireRowDescriptor::damage(1.0),
    )
    .unwrap();
    assert_eq!(damage(&ctx, PLAYER_FACTION_INDEX, DRONES), 1.0);
    assert_eq!(damage(&ctx, DRONES, PLAYER_FACTION_INDEX), 1.0, "directed");
    apply_set_friendly_fire(
        &ctx,
        PLAYER_FACTION_NAME,
        "drones",
        &FriendlyFireRowDescriptor::damage(0.0),
    )
    .unwrap();
    assert_eq!(ctx.friendly_fire.borrow().iter().len(), 0);
}

// F4, sim half: every allegiance verb resolves the reserved names.
#[test]
fn reserved_faction_names_resolve_in_verbs() {
    let ctx = context();
    apply_set_sentiment(&ctx, PLAYER_FACTION_NAME, DEFAULT_ENEMY_FACTION_NAME, 0.5).unwrap();
    apply_adjust_sentiment(&ctx, DEFAULT_ENEMY_FACTION_NAME, PLAYER_FACTION_NAME, 0.25).unwrap();
    apply_set_friendly_fire(
        &ctx,
        DEFAULT_ENEMY_FACTION_NAME,
        DEFAULT_ENEMY_FACTION_NAME,
        &FriendlyFireRowDescriptor::damage(1.0),
    )
    .unwrap();
    let sentiment = ctx.faction_sentiment.borrow();
    assert_eq!(
        sentiment.get(PLAYER_FACTION_INDEX, DEFAULT_ENEMY_FACTION_INDEX),
        Some(0.5)
    );
    assert_eq!(
        sentiment.get(DEFAULT_ENEMY_FACTION_INDEX, PLAYER_FACTION_INDEX),
        Some(-0.75)
    );
    assert_eq!(
        damage(
            &ctx,
            DEFAULT_ENEMY_FACTION_INDEX,
            DEFAULT_ENEMY_FACTION_INDEX
        ),
        1.0
    );
}

#[test]
fn friendly_fire_drain_refuses_unknown_names_without_mutating() {
    let ctx = context();
    let generation = ctx.friendly_fire.borrow().generation();
    let mend = FriendlyFireRowDescriptor {
        dispatch: Some(FriendlyFireDispatch::Types(vec!["bolt".to_string()])),
        ..FriendlyFireRowDescriptor::damage(0.0)
    };
    for (from, to, row, needle) in [
        (
            "ghosts",
            "drones",
            FriendlyFireRowDescriptor::damage(1.0),
            "unknown from faction `ghosts`",
        ),
        (
            "drones",
            "@postretro.other",
            FriendlyFireRowDescriptor::damage(1.0),
            "unknown to faction",
        ),
        (
            "drones",
            "drones",
            mend,
            "damage type `bolt`, which the mod does not declare",
        ),
    ] {
        let error = apply_set_friendly_fire(&ctx, from, to, &row).unwrap_err();
        assert!(error.contains(needle), "{error}");
    }
    assert_eq!(ctx.friendly_fire.borrow().generation(), generation);
}

#[test]
fn connected_client_friendly_fire_write_validates_but_does_not_write() {
    let ctx = context();
    ctx.owner_slot_writes_enabled.set(false);
    apply_set_friendly_fire(
        &ctx,
        "drones",
        "drones",
        &FriendlyFireRowDescriptor::damage(1.0),
    )
    .expect("the write is valid");
    assert_eq!(ctx.friendly_fire.borrow().iter().len(), 0);
    assert!(
        apply_set_friendly_fire(
            &ctx,
            "ghosts",
            "drones",
            &FriendlyFireRowDescriptor::damage(1.0)
        )
        .is_err()
    );
}
