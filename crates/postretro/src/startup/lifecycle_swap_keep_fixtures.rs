//! A player with something under way, the ways past the door, and how to read what
//! came through.
//! See: context/lib/entity_model.md §7e (What a swap keeps)

use postretro_entities::components::ammo_reserve::AmmoReserve;
use postretro_entities::components::health::HealthComponent;
use postretro_entities::components::inventory::Inventory;
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::data_descriptors::InventoryDescriptor;
use postretro_entities::{EntityId, LifeStatesDescriptor, SlotValue};
use postretro_foundation::resources::{
    ResourceDeclaration, ResourceRefillDeclaration, ResourceVocabulary,
};
use postretro_foundation::{
    BobParams, LifeStateProfile, NumberOrIr, QuickMeleeChoice, SwayParams, TiltParams,
    ViewFeelParams,
};
use postretro_scripting_core::resource_vocabulary::commit_resource_vocabulary;
use postretro_ui::modal_stack::ScopeTier;
use serde_json::json;

use super::lifecycle_commit_run_fixtures::data_script;
use super::lifecycle_hold_test_fixtures::*;
use super::lifecycle_swap_test_fixtures::*;
use super::lifecycle_test_fixtures::{descriptor, script_ctx};
use super::seam_test_fixtures::*;
use super::*;
use crate::input::PhysicalInput;

pub(super) const RIFLE: &str = "keep_rifle";
pub(super) const BLASTER: &str = "keep_blaster";
pub(super) const CELLS: &str = "keep_cells";
pub(super) const CHARGE: &str = "charge";
/// How long the charge waits after a shot before it refills.
pub(super) const CHARGE_DELAY_MS: f32 = 600.0;
pub(super) const KNIFE: &str = "keep_knife";

/// How the players enter the level past the door.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum By {
    Swap,
    LoadingScreen,
}

pub(super) const EACH: [By; 2] = [By::Swap, By::LoadingScreen];

/// How the host's player comes to the door.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Player {
    Alive,
    Dead,
    /// In a life state of the mod's, with health.
    Down,
}

impl Player {
    /// The player is so from now on. [`up_or_down`] declares the state.
    pub(super) fn falls(self, app: &App) {
        match self {
            Player::Alive => {}
            Player::Dead => set_health(app, 0.0),
            Player::Down => {
                set_health(app, 40.0);
                let ctx = script_ctx(app);
                let pawn = local_pawn(app);
                let mut registry = ctx.registry.borrow_mut();
                postretro_sim::life_state_commands::set_life_state(
                    &ctx,
                    &mut registry,
                    &[pawn],
                    "down",
                );
            }
        }
    }
}

/// Every class of player starts up, and may be down.
pub(super) fn up_or_down(app: &App) {
    let ctx = script_ctx(app);
    let mut data = ctx.data_registry.borrow_mut();
    let mut classes = data.entities.clone();
    for class in classes.iter_mut().filter(|it| it.movement.is_some()) {
        let states = ["down", "up"].map(|name| (name.to_string(), LifeStateProfile::default()));
        class.life_states = Some(LifeStatesDescriptor {
            initial: "up".to_string(),
            states: states.into(),
            rejoin: Default::default(),
            npc_states: Default::default(),
            state_ids: Default::default(),
            table_revision: 0,
        });
    }
    data.replace_entity_types(classes);
}

pub(super) fn beyond() -> postretro_level_loader::LevelWorld {
    crowd_past_the_door(&data_script(json!([])), |_| {})
}

/// The host goes through the door, with no tick on the first frame past it.
pub(super) fn cross(hold: Hold, by: By) -> Hold {
    match by {
        By::Swap => {
            let mut hold = hold.with_beyond(beyond());
            hold.swap(0);
            hold
        }
        By::LoadingScreen => behind_a_loading_screen(hold),
    }
}

pub(super) fn behind_a_loading_screen(mut hold: Hold) -> Hold {
    let host = local_pawn(&hold.app);
    place(&hold.app, host, INSIDE, 0.3, Vec3::new(2.0, 0.0, -1.0));
    hold.app.unload_level_crossing(Some(DOOR));
    install(&mut hold.app, DESTINATION, beyond());
    hold.play(0);
    hold
}

/// A player with a rifle, a gun that heats, one that spends a charge, and a knife.
pub(super) fn arm(app: &App) {
    let gun = |feed: &str, block: serde_json::Value| {
        json!({
            "damage": 5.0, "range": 100.0, "resolution": "hitscan",
            "primary": { "trigger": "press", "recoveryMs": 400.0, "steps": [{ "kind": "shot" }] },
            feed: block,
        })
    };
    let handle = |name: &str| json!({ "kind": "resource", "name": name });
    let weapons = [
        (
            RIFLE,
            gun(
                "ammo",
                json!({ "resource": handle("rounds"), "magazine": 8, "reserve": 40,
                "reloadMs": 500 }),
            ),
        ),
        (
            BLASTER,
            gun(
                "heat",
                json!({ "perShot": 10.0, "overheatAt": 100.0,
                "coolPerSecond": 20.0 }),
            ),
        ),
        (
            CELLS,
            gun(
                "ammo",
                json!({ "resource": handle(CHARGE), "costPerShot": 4 }),
            ),
        ),
        (
            KNIFE,
            crate::frame_loop::tapped_triggers_tests::charged_blade(),
        ),
    ];
    let ctx = script_ctx(app);
    let resource = |name: &str, refill| ResourceDeclaration {
        name: name.to_string(),
        max: NumberOrIr::Literal(40.0),
        refill,
    };
    let refill = ResourceRefillDeclaration {
        per_second: NumberOrIr::Literal(8.0),
        delay_ms: NumberOrIr::Literal(CHARGE_DELAY_MS),
    };
    commit_resource_vocabulary(
        &ctx,
        ResourceVocabulary {
            resources: vec![resource("rounds", None), resource(CHARGE, Some(refill))],
        },
    );
    let mut data = ctx.data_registry.borrow_mut();
    for player in &mut data.entities {
        if player.movement.is_some() {
            player.inventory = Some(InventoryDescriptor {
                slots: None,
                quick_melee: QuickMeleeChoice::Weapon(KNIFE.to_string()),
                loadout: [RIFLE, BLASTER, CELLS].map(str::to_string).to_vec(),
                when_full: Default::default(),
            });
        }
    }
    for (name, weapon) in weapons {
        let mut entity = descriptor(name);
        entity.weapon = Some(serde_json::from_value(weapon).unwrap());
        data.entities.push(entity);
    }
}

pub(super) fn inventory(app: &App) -> Inventory {
    let ctx = script_ctx(app);
    let registry = ctx.registry.borrow();
    let inventory = registry.get_component::<Inventory>(local_pawn(app));
    inventory.unwrap().clone()
}

pub(super) fn resources(app: &App) -> AmmoReserve {
    let ctx = script_ctx(app);
    let registry = ctx.registry.borrow();
    let resources = registry.get_component::<AmmoReserve>(local_pawn(app));
    resources.unwrap().clone()
}

pub(super) fn component(app: &App, weapon: EntityId) -> WeaponComponent {
    let ctx = script_ctx(app);
    let registry = ctx.registry.borrow();
    let weapon = registry.get_component::<WeaponComponent>(weapon);
    weapon.unwrap().clone()
}

/// The weapon in the hand, or the slot, `slot`.
pub(super) fn held(app: &App, slot: usize) -> WeaponComponent {
    component(app, inventory(app).wieldables[slot].expect("a weapon"))
}

pub(super) fn edit_held(app: &App, slot: usize, edit: impl FnOnce(&mut WeaponComponent)) {
    let mut weapon = held(app, slot);
    edit(&mut weapon);
    let ctx = script_ctx(app);
    let entity = inventory(app).wieldables[slot].unwrap();
    ctx.registry
        .borrow_mut()
        .set_component(entity, weapon)
        .unwrap();
}

pub(super) fn press(hold: &mut Hold, input: PhysicalInput, down: bool) {
    let system = &mut hold.app.session.as_mut().unwrap().input_system;
    match input {
        PhysicalInput::Key(key) => system.handle_keyboard_event(key, down),
        PhysicalInput::MouseButton(button) => system.handle_mouse_button(button, down),
        _ => panic!("a key or a mouse button"),
    }
}

pub(super) fn health(app: &App) -> f32 {
    let ctx = script_ctx(app);
    let registry = ctx.registry.borrow();
    let health = registry.get_component::<HealthComponent>(local_pawn(app));
    health.unwrap().current
}

pub(super) fn set_health(app: &App, current: f32) {
    let ctx = script_ctx(app);
    let mut registry = ctx.registry.borrow_mut();
    let pawn = registry.local_player_pawn().unwrap();
    let mut health = registry
        .get_component::<HealthComponent>(pawn)
        .unwrap()
        .clone();
    health.current = current;
    registry.set_component(pawn, health).unwrap();
}

pub(super) fn swaying(app: &App) {
    let ctx = script_ctx(app);
    let mut data = ctx.data_registry.borrow_mut();
    for player in &mut data.entities {
        if let Some(movement) = player.movement.as_mut() {
            movement.view_feel = Some(ViewFeelParams {
                bob: Some(BobParams {
                    vertical_frequency: 1.0,
                    lateral_frequency: 0.5,
                    vertical_amplitude: 0.05,
                    lateral_amplitude: 0.05,
                    speed_threshold: 0.1,
                    grounded_only: false,
                }),
                tilt: Some(TiltParams {
                    max_angle: 8.0,
                    speed_reference: 2.0,
                    tension: 4.0,
                    grounded_only: false,
                }),
                sway: Some(SwayParams {
                    amplitude: 1.0,
                    frequency: 0.7,
                    speed_scale: 0.5,
                    grounded_only: false,
                }),
                impulse: None,
                pose: None,
            });
        }
    }
}

pub(super) fn slot(app: &App, name: &str) -> Option<SlotValue> {
    let ctx = script_ctx(app);
    let slots = ctx.slot_table.borrow();
    slots.get(name).expect("a slot").value.clone()
}

pub(super) const EFFECTS: [&str; 3] = ["screen.flash", "screen.vignette", "screen.shake"];

/// Register a line of text as `name` at `tier`, as a manifest does.
pub(super) fn show(app: &mut App, name: &str, tier: ScopeTier) {
    register(app, name, tier, "passthrough");
}

/// Register a menu as `name` at `tier`, and open it.
pub(super) fn open_menu(app: &mut App, name: &str, tier: ScopeTier) {
    register(app, name, tier, "capture");
    let stack = &mut app.session.as_mut().unwrap().modal_stack;
    stack.push_named(name, None);
    assert_eq!(stack.active_name(), Some(name));
}

fn register(app: &mut App, name: &str, tier: ScopeTier, captures: &str) {
    let tree = serde_json::from_value(json!({
        "anchor": "topLeft", "offset": [0.0, 0.0],
        "root": { "kind": "text", "content": name, "fontSize": 12.0, "color": [1.0, 1.0, 1.0, 1.0] },
        "captureMode": captures,
    }))
    .unwrap();
    let stack = &mut app.session.as_mut().unwrap().modal_stack;
    let tree = postretro_scripting_core::data_descriptors::RegisteredUiTree {
        name: name.into(),
        tree,
        always_on: false,
        hide_below: false,
    };
    stack.register_script_trees([tree], tier);
}
