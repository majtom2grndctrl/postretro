// Live allegiance writes at the app's frame-end system-command drain.
// See: context/lib/scripting.md §10.4 · context/lib/entity_model.md §Components (Allegiance)

use log::Level;
use postretro_entities::{
    FactionDescriptor, FactionRegistry, FriendlyFireDefaultsDescriptor, FriendlyFireDescriptor,
    FriendlyFireDispatch, FriendlyFireRowDescriptor, LiveFriendlyFire, PLAYER_FACTION_INDEX,
    PLAYER_FACTION_NAME, ScriptCtx, SystemReactionCommand,
};
use postretro_test_log_capture::LogCapture;
use serde_json::json;

use crate::App;
use crate::scripting_systems::system_reactions::{
    SystemReactionRegistry, register_system_reaction_primitives,
};
use crate::startup::lifecycle::tests::{script_ctx, test_app};

const DRONES: f32 = 2.0;

/// A booted app whose mod declares `drones`, authoring player → drones
/// `{ damage: 0 }`.
fn app() -> (App, ScriptCtx) {
    let app = test_app();
    let ctx = script_ctx(&app);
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
    ctx.data_registry.borrow_mut().replace_factions(
        factions,
        &mut ctx.faction_sentiment.borrow_mut(),
        &mut ctx.friendly_fire.borrow_mut(),
    );
    (app, ctx)
}

/// The damage scale a hit from the player onto a drone reads now: what the
/// tick's producers read until the next drain.
fn player_onto_drone(ctx: &ScriptCtx) -> f32 {
    let data = ctx.data_registry.borrow();
    let overlay = ctx.friendly_fire.borrow();
    LiveFriendlyFire::new(&data.factions, &overlay)
        .verdict(PLAYER_FACTION_INDEX, DRONES, None)
        .damage_scale
}

mod friendly_fire_overlay_lifecycle {
    use super::*;

    // F2 (P1, P2): a reaction's write waits for the frame-end drain, and the
    // later of two writes to one pair stands.
    #[test]
    fn reaction_writes_land_at_the_frame_end_drain() {
        let (mut app, ctx) = app();
        // `test_app` installs no system primitives; register the real ones.
        let mut registry = SystemReactionRegistry::new();
        register_system_reaction_primitives(&mut registry);
        for damage in [1.0, 0.5] {
            assert_eq!(
                registry.dispatch(
                    "setFriendlyFire",
                    &json!({ "from": PLAYER_FACTION_NAME, "to": "drones", "damage": damage }),
                    &ctx.system_commands,
                ),
                Ok(true)
            );
        }
        assert_eq!(
            player_onto_drone(&ctx),
            0.0,
            "hits through the end of the frame read the old row"
        );

        app.dispatch_system_commands();

        assert_eq!(player_onto_drone(&ctx), 0.5);
        assert_eq!(ctx.friendly_fire.borrow().iter().len(), 1);
    }
}

// F8: an undeclared faction or `dispatch` type warns once and changes no row.
#[test]
fn set_friendly_fire_refuses_unknown_names() {
    let (mut app, ctx) = app();
    let generation = ctx.friendly_fire.borrow().generation();
    let capture = LogCapture::start();
    for (from, to, dispatch) in [
        ("ghosts", "drones", None),
        (PLAYER_FACTION_NAME, "@postretro.ghosts", None),
        (
            PLAYER_FACTION_NAME,
            "drones",
            Some(FriendlyFireDispatch::Types(vec!["mend".to_string()])),
        ),
    ] {
        ctx.system_commands
            .push(SystemReactionCommand::SetFriendlyFire {
                from: from.to_string(),
                to: to.to_string(),
                row: FriendlyFireRowDescriptor {
                    dispatch,
                    ..FriendlyFireRowDescriptor::damage(1.0)
                },
            });
    }
    app.dispatch_system_commands();

    for warning in [
        "setFriendlyFire from `ghosts` to `drones` failed: unknown from faction `ghosts`; skipping",
        "setFriendlyFire from `@postretro.player` to `@postretro.ghosts` failed: unknown to faction `@postretro.ghosts`; skipping",
        "setFriendlyFire from `@postretro.player` to `drones` failed: `dispatch` names damage type `mend`, which the mod does not declare; skipping",
    ] {
        capture.assert_logged_once(Level::Warn, warning);
    }
    assert_eq!(ctx.friendly_fire.borrow().iter().len(), 0);
    assert_eq!(
        ctx.friendly_fire.borrow().generation(),
        generation,
        "the snapshot record's cache stays valid"
    );
}
