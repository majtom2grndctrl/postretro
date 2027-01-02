//! What the HUD says the next press would do, against what it then does.

use glam::Vec3;
use postretro_entities::components::item_spawn::{ItemSpawnComponent, PointPrice};
use postretro_entities::data_descriptors::WhenFull;
use postretro_entities::{EntityId, Transform};
use postretro_foundation::resources::{ResourceDeclaration, ResourceVocabulary};

use super::action_key_scene::{KEY_E, KEY_V, Scene, TAP_S, WEST};
use crate::input::Command;

const AHEAD: Vec3 = Vec3::new(0.0, 0.0, -1.0);

/// `kind`, `item`, `label` and `trades`.
fn action(scene: &Scene) -> (String, String, String, bool) {
    (
        scene.text("player.action.kind"),
        scene.text("player.action.item"),
        scene.text("player.action.label"),
        scene.flag("player.action.trades"),
    )
}

fn says(kind: &str, item: &str, label: &str, trades: bool) -> (String, String, String, bool) {
    (kind.into(), item.into(), label.into(), trades)
}

#[test]
fn action_kind_on_the_host_revive_suppression_and_noop_press_on_none() {
    let mut scene = Scene::new(WhenFull::Trade, 1);
    assert_eq!(action(&scene), says("none", "", "", false));
    assert!(!scene.flag("player.assistAvailable"));

    // The item leads, then the trigger it stood in, then nothing.
    let medkit = scene.place("medkit", AHEAD);
    let switch = scene.place_switch();
    scene.frames(1);
    assert_eq!(action(&scene), says("item", "medkit", "medkit", false));
    scene.tap(KEY_E, TAP_S);
    assert!(!scene.lies(medkit));
    assert_eq!(action(&scene), says("use", "", "", false));
    scene.tap(KEY_E, TAP_S);
    assert!(scene.worked(switch));
    assert_eq!(action(&scene), says("none", "", "", false));

    // A press then changes nothing.
    let held = scene.carried();
    scene.tap(KEY_E, TAP_S);
    assert_eq!(scene.carried(), held);
    assert_eq!(action(&scene), says("none", "", "", false));

    // A weapon that would cost the one in hand says so, by its label.
    let axe = scene.place("axe", AHEAD);
    scene.frames(1);
    assert_eq!(action(&scene), says("item", "axe", "Fire Axe", true));
    assert!(scene.flag("player.trade.available"));
    assert_eq!(scene.text("player.trade.label"), "Fire Axe");

    // While the key would revive, `use` does nothing there.
    scene.teammate_is("down");
    assert!(scene.flag("player.assistAvailable"));
    assert_eq!(action(&scene), says("none", "", "", false));
    scene.tap(KEY_E, TAP_S);
    assert!(scene.lies(axe));
    scene.teammate_is("alive");
    assert!(!scene.flag("player.assistAvailable"));
    assert_eq!(scene.text("player.action.kind"), "item");
}

/// Have `item` stand on a point that asks `amount` cash for it.
fn for_sale(scene: &Scene, item: EntityId, name: &str, amount: u32) {
    let mut registry = scene.ctx.registry.borrow_mut();
    let point = registry.spawn(Transform::default());
    let component = ItemSpawnComponent {
        item_name: name.into(),
        active_item: Some(item),
        resolved: true,
        price: PointPrice::Asks {
            amount,
            resource: "cash".into(),
        },
        ..ItemSpawnComponent::default()
    };
    registry.set_component(point, component).unwrap();
}

#[test]
fn a_shelf_shows_its_price_whether_or_not_the_player_can_pay() {
    let mut scene = Scene::new(WhenFull::Trade, 1);
    let cash = ResourceDeclaration {
        name: "cash".into(),
        max: postretro_foundation::NumberOrIr::Literal(999.0),
        refill: None,
    };
    let resources = ResourceVocabulary {
        resources: vec![cash],
    };
    scene
        .ctx
        .registry
        .borrow_mut()
        .set_resource_vocabulary(resources.into());
    let prices = |scene: &Scene| {
        ["player.action", "player.trade"].map(|prompt| {
            let price = scene.number(&format!("{prompt}.price"));
            (price, scene.text(&format!("{prompt}.priceResource")))
        })
    };
    let none = || (0.0, String::new());
    let shelf = scene.at_eye_height(AHEAD);
    let medkit = scene.place("medkit", shelf);
    scene.frames(1);
    assert_eq!(prices(&scene), [none(), none()], "a free item");

    for_sale(&scene, medkit, "medkit", 50);
    scene.frames(1);
    assert_eq!(scene.text("player.action.item"), "medkit");
    assert_eq!(prices(&scene), [(50.0, "cash".into()), none()]);
    scene.tap(KEY_E, TAP_S);
    assert!(scene.lies(medkit), "the player has no cash");

    scene.ctx.registry.borrow_mut().despawn(medkit).unwrap();
    let axe = scene.place("axe", shelf);
    for_sale(&scene, axe, "axe", 400);
    scene.frames(1);
    assert_eq!(action(&scene), says("item", "axe", "Fire Axe", true));
    let paid = || (400.0, "cash".to_string());
    assert_eq!(prices(&scene), [paid(), paid()]);
}

#[test]
fn the_device_in_hand_says_whether_use_and_revive_share_a_key() {
    let mut scene = Scene::new(WhenFull::Leave, 1);
    // On the keyboard alone, revive has a key of its own.
    scene.player_binds(Command::Assist, KEY_V);
    scene.place("medkit", AHEAD);
    scene.teammate_is("down");
    assert_eq!(scene.text("player.action.kind"), "item");
    scene.tap(WEST, TAP_S);
    assert_eq!(scene.text("player.action.kind"), "none");
}

#[test]
fn a_level_that_ends_takes_its_prompts_with_it() {
    let mut scene = Scene::new(WhenFull::Leave, 1);
    scene.place("medkit", AHEAD);
    scene.teammate_is("down");
    scene.app.unload_level();
    let session = scene.app.session.as_mut().unwrap();
    let hud = &mut session.scripting.player_hud_state;
    let _ = hud.tick_for_role_and_report_sampled_weapon(false, None);
    assert_eq!(action(&scene), says("none", "", "", false));
    assert!(!scene.flag("player.assistAvailable"));
}
