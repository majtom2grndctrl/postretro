// What a connected client's action key does by the teammates it is told of.

use postretro_entities::slot_table::SlotValue;
use winit::keyboard::KeyCode;

use super::super::markers::tests::{Client, downed, upright};
use crate::App;
use crate::input::{Action, InputSystem, default_bindings};
use crate::netcode::NetEndpoint;

/// Give `app` what `client` knows of its level, or take it back.
fn swap(app: &mut App, client: &mut Client) {
    let session = app.session.as_mut().unwrap();
    let ctx = &session.scripting.script_ctx;
    std::mem::swap(&mut *ctx.registry.borrow_mut(), &mut client.registry);
    let Some(NetEndpoint::Client { replication, .. }) = session.net_endpoint.as_mut() else {
        panic!("a connected client");
    };
    std::mem::swap(&mut **replication, &mut client.replication);
}

/// End a frame, and read whether E, held on the next, revives and uses.
fn next_frame(app: &mut App) -> (bool, bool, SlotValue) {
    app.settle_press_prompts();
    let session = app.session.as_mut().unwrap();
    let hud = &mut session.scripting.player_hud_state;
    let _ = hud.tick_for_role_and_report_sampled_weapon(true, None);
    let snapshot = session.input_system.snapshot();
    let slots = session.scripting.script_ctx.slot_table.borrow();
    let available = slots.get("player.assistAvailable").unwrap().value.clone();
    (
        snapshot.button(Action::Assist).is_active(),
        snapshot.button(Action::Use).is_active(),
        available.unwrap(),
    )
}

fn key_e(app: &mut App, down: bool) {
    let input = &mut app.session.as_mut().unwrap().input_system;
    input.handle_keyboard_event(KeyCode::KeyE, down);
}

#[test]
fn a_clients_press_revives_by_the_teammates_the_host_told_it_of() {
    let pairs = [(7, 1.5)];
    let mut client = Client::new(&[downed(7, 1.0)], &pairs);
    let level = crate::runtime_teleporters::app_tests::level(Vec::new());
    let mut app = crate::runtime_teleporters::app_tests::client_app(&level, Default::default());
    app.session.as_mut().unwrap().input_system = InputSystem::new(default_bindings());
    swap(&mut app, &mut client);
    let available = SlotValue::Boolean;

    assert_eq!(next_frame(&mut app), (false, false, available(true)));
    key_e(&mut app, true);
    assert_eq!(next_frame(&mut app), (true, false, available(true)));

    // They get up while the key is held, which keeps what it chose.
    swap(&mut app, &mut client);
    client.apply(&[upright(7, 1.0)], &pairs);
    swap(&mut app, &mut client);
    assert_eq!(next_frame(&mut app), (true, false, available(false)));
    key_e(&mut app, false);
    assert!(!next_frame(&mut app).1);

    // The next press is a plain `use`. A teammate going down leaves it one.
    key_e(&mut app, true);
    assert_eq!(next_frame(&mut app), (false, true, available(false)));
    swap(&mut app, &mut client);
    client.apply(&[downed(7, 1.0)], &pairs);
    swap(&mut app, &mut client);
    assert_eq!(next_frame(&mut app), (false, true, available(true)));
}
