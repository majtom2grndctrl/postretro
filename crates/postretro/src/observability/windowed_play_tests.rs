// The same `commands` take the same player along the same path headless and in
// the windowed frame loop, tick for tick.
// See: context/lib/testing_guide.md · context/lib/development_guide.md §6.4

use glam::Vec3;
use postretro_entities::components::inventory::Inventory;
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::components::wieldable_state::WieldableState;
use postretro_entities::{EntityId, ScriptCtx, Transform};
use serde_json::json;

use super::player_test_fixtures::{commands, give, gun, player_facing, run_ticks, script_ctx};
use crate::App;
use crate::frame_loop::offscreen_frame::OffscreenFrame;
use crate::play_input::tests::launch_with;
use crate::startup::LoopExit;

struct NoExit;

impl LoopExit for NoExit {
    fn exit(&self) {
        panic!("no frame here ends the session");
    }
}

/// Where the player stands, the slot in hand, and what its weapon does.
type Seen = (Vec3, usize, WieldableState);

fn seen(ctx: &ScriptCtx, pawn: EntityId) -> Seen {
    let registry = ctx.registry.borrow();
    let at = registry.get_component::<Transform>(pawn).unwrap().position;
    let inventory = registry.get_component::<Inventory>(pawn).unwrap();
    let weapon = inventory.active_wieldable().expect("a weapon in hand");
    let weapon = registry.get_component::<WeaponComponent>(weapon).unwrap();
    (at, inventory.active_slot, weapon.state)
}

fn armed() -> (App, EntityId) {
    let (app, pawn) = player_facing(0.0);
    for slot in 0..2 {
        give(
            &mut script_ctx(&app).registry.borrow_mut(),
            pawn,
            slot,
            &gun(|_| ()),
        );
    }
    (app, pawn)
}

#[test]
fn a_windowed_timeline_plays_as_a_headless_run_does() {
    const TICKS: u32 = 90;
    let entries = json!([
        { "tick": 0, "movement": { "wish_dir": [0.0, 1.0] } },
        { "tick": 20, "aim": { "yaw_deg": 70.0, "pitch_deg": 5.0 }, "fire": true,
          "movement": { "wish_dir": [-0.5, 1.0], "running": true } },
        { "tick": 40, "select_slot": 2, "movement": { "wish_dir": [1.0, 0.0], "jump_pressed": true } },
        { "tick": 60, "movement": { "wish_dir": [0.0, -1.0], "crouch_intent": true } },
    ]);

    let (mut app, pawn) = armed();
    let mut headless = Vec::new();
    run_ticks(&mut app, &commands(entries.clone()), TICKS, |_, _, ctx| {
        headless.push(seen(ctx, pawn));
    });
    assert!(headless[TICKS as usize - 1].0.distance(headless[0].0) > 1.0);

    let (mut app, pawn) = armed();
    launch_with(&mut app, json!({ "ticks": TICKS, "commands": entries }));
    let ctx = script_ctx(&app);
    for (tick, headless) in headless.iter().enumerate() {
        OffscreenFrame::owing(&mut app, 1).play(&mut app, &NoExit);
        let (at, slot, weapon) = seen(&ctx, pawn);
        // The two loops round a tick's length differently in its last bits.
        assert!(
            at.distance(headless.0) < 1e-3,
            "tick {tick}: {at}, {headless:?}"
        );
        assert_eq!((slot, weapon), (headless.1, headless.2), "tick {tick}");
    }
}
