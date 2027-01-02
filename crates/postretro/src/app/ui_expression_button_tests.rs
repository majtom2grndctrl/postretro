// A shop button whose `disabled` reads what the player carries, drawn and pressed
// through every device, on the host and on a connected client.
// See: context/lib/ui.md §3, §4

use std::sync::Arc;

use gilrs::Button as PadButton;
use postretro_entities::components::ammo_reserve::AmmoReserve;
use postretro_entities::{EntityId, SlotValue, Transform};
use postretro_foundation::{PlayerMovementComponent, Seat};
use postretro_scripting_core::runtime::PressFaultPolicy::Refuse;
use postretro_sim::sim::defense_parameters::DefenseParameters;
use postretro_sim::sim::resource_parameters::evaluate_resource_parameters;
use serde_json::json;
use winit::keyboard::KeyCode;

use super::press_test_fixtures::*;
use crate::App;
use crate::input::PhysicalInput;
use crate::startup::lifecycle::tests::{connect_test_app_as_client, script_ctx};

const PRICE: u32 = 50;
const SHOP: &str = "shop";

/// A shop over the mod's menu: a shell costs [`PRICE`], and the button that buys
/// one is off at the limit or short of cash.
fn shop_mod() -> tempfile::TempDir {
    let input = |name: &str| json!({ "op": "input", "name": name });
    let mut buy = button("buy", "buy");
    buy["disabled"] = json!({
        "op": "or",
        "a": {
            "op": "ge",
            "a": input("player.resource.shells"),
            "b": input("player.resource.shells.max"),
        },
        "b": {
            "op": "lt",
            "a": input("player.resource.cash"),
            "b": { "op": "const", "value": PRICE },
        },
    });
    mod_root(
        &[
            tree(MENU, vec![]),
            tree(SHOP, vec![button("leave", "leave"), buy]),
        ],
        &[
            sequence("buy", vec![set_state("game.nick", json!("bought"))]),
            sequence("leave", vec![set_state("game.nick", json!("left"))]),
        ],
    )
}

/// What the player carries, as their own machine learns it: the host reads the
/// pawn, a client the values the host sent for it.
struct Shopper {
    app: App,
    pawn: EntityId,
    client: bool,
    belt: f32,
}

impl Shopper {
    fn enter(client: bool) -> Self {
        let mut app = boot(&shop_mod(), Refuse).expect("the shop loads");
        let ctx = script_ctx(&app);
        ctx.owner_slot_writes_enabled.set(!client);
        DefenseParameters::install(&ctx);
        load_level(&mut app, json!({}), false);
        if client {
            connect_test_app_as_client(&mut app);
        }
        let movement = crate::spawn_pose::tests::movement_descriptor("player", 0.4, 0.8, 0.5)
            .movement
            .unwrap();
        let pawn = {
            let mut registry = ctx.registry.borrow_mut();
            let pawn = registry.spawn(Transform::default());
            registry
                .set_component(pawn, PlayerMovementComponent::from_descriptor(&movement))
                .unwrap();
            registry.bind_pawn_seat(pawn, Seat(0));
            registry.mark_local_player_pawn(pawn).unwrap();
            let vocabulary = Arc::clone(registry.resources());
            let reserve = AmmoReserve::from_vocabulary(&vocabulary);
            registry.set_component(pawn, reserve).unwrap();
            pawn
        };
        let session = app.session.as_mut().unwrap();
        session.modal_stack.push_named(SHOP, None);
        Self {
            app,
            pawn,
            client,
            belt: 0.0,
        }
    }

    /// The player now carries this, and a frame draws the shop over it.
    fn carry(&mut self, shells: u32, cash: u32) {
        let ctx = script_ctx(&self.app);
        if self.client {
            let max = 8.0 + 4.0 * self.belt;
            let mut slots = ctx.slot_table.borrow_mut();
            for (name, value) in [
                ("player.resource.shells", shells as f32),
                ("player.resource.shells.max", max),
                ("player.resource.cash", cash as f32),
            ] {
                let record = slots.get_mut(name).unwrap();
                record.write_value(Some(SlotValue::Number(value)));
            }
        } else {
            let mut slots = ctx.slot_table.borrow_mut();
            let belt = slots.get_mut("game.belt").unwrap();
            belt.set_per_seat_value(Seat(0), SlotValue::Number(self.belt));
            drop(slots);
            let mut registry = ctx.registry.borrow_mut();
            let held = registry.get_component::<AmmoReserve>(self.pawn).unwrap();
            let mut reserve = held.clone();
            reserve.set_exact("shells", shells);
            reserve.set_exact("cash", cash);
            registry.set_component(self.pawn, reserve).unwrap();
            evaluate_resource_parameters(&mut registry);
        }
        let hud = &mut self
            .app
            .session
            .as_mut()
            .unwrap()
            .scripting
            .player_hud_state;
        hud.tick_for_role_and_report_sampled_weapon(self.client, None);
        frame(&mut self.app);
    }

    /// What the button tells the focus engine and accessibility alike.
    fn disabled(&self) -> bool {
        exported(&self.app, "buy").disabled
    }

    /// Whether the button bought a shell, by each device in turn.
    fn buys_by_device(&mut self) -> [bool; 3] {
        let keys = [KeyCode::ArrowUp, KeyCode::ArrowDown, KeyCode::Enter].map(PhysicalInput::Key);
        let pad = [PadButton::DPadUp, PadButton::DPadDown, PadButton::South]
            .map(PhysicalInput::GamepadButton);
        let by_mouse = self.bought_by(|app| click(app, "buy"));
        let by_key = self.bought_by(|app| keys.into_iter().for_each(|input| tap(app, input)));
        let by_pad = self.bought_by(|app| pad.into_iter().for_each(|input| tap(app, input)));
        [by_mouse, by_key, by_pad]
    }

    fn bought_by(&mut self, press: impl FnOnce(&mut App)) -> bool {
        let ctx = script_ctx(&self.app);
        ctx.slot_table
            .borrow_mut()
            .get_mut("game.nick")
            .unwrap()
            .write_value(Some(SlotValue::String(String::new())));
        press(&mut self.app);
        slot(&self.app, "game.nick") == Some(SlotValue::String("bought".to_string()))
    }
}

#[test]
fn disabled_expression_tracks_limits_blocks_mouse_key_pad_exposes_a11y_on_host_and_client() {
    for client in [false, true] {
        let mut shopper = Shopper::enter(client);
        let opened = |shopper: &Shopper| {
            let stack = &shopper.app.session.as_ref().unwrap().modal_stack;
            stack.active_instance()
        };
        let shop = opened(&shopper);

        for (what, shells, cash, buys) in [
            ("one under the limit with the price", 7, PRICE, true),
            ("at the limit", 8, 999, false),
            ("short of cash", 7, PRICE - 1, false),
            ("neither", 8, 0, false),
            ("under the limit again", 7, PRICE, true),
            ("back at the limit", 8, PRICE, false),
        ] {
            // Focus stands on the button from the last round that could buy.
            shopper.carry(shells, cash);
            assert_eq!(shopper.disabled(), !buys, "client: {client}, {what}");
            let confirmed = shopper.bought_by(|app| tap(app, PhysicalInput::Key(KeyCode::Enter)));
            assert!(buys || !confirmed, "client: {client}, {what}: focus held");
            assert_eq!(
                shopper.buys_by_device(),
                [buys; 3],
                "client: {client}, {what}: mouse, key, pad"
            );
        }

        // The upgrade raises the limit under the open shop.
        shopper.belt = 1.0;
        shopper.carry(8, PRICE);
        assert!(!shopper.disabled(), "client: {client}: 8 of 12");
        assert_eq!(shopper.buys_by_device(), [true; 3], "client: {client}");
        assert_eq!(opened(&shopper), shop, "the shop never closed");
    }
}
