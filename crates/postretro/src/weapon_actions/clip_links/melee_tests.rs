// What a weapon's strikes and its modes' poses resolve to, and what an unresolved one
// says.
// See: context/lib/entity_model.md §Components (Weapon clips)

use log::Level;
use postretro_entities::EntityTypeDescriptor;
use postretro_foundation::ActivationAction;
use postretro_model::ModelHandle;
use postretro_test_log_capture::LogCapture;
use serde_json::{Value, json};

use super::super::machine_test_fixtures::{BODY, PLAYER, player_descriptor};
use super::super::melee_test_fixtures::{
    BLADE_VIEW, KNIFE_VIEW, blade, entity, knife, moves_model, teach_moves, with, without,
};
use super::super::plays::{ChargeRef, StrikeRef};
use super::*;

const LOW: Option<u8> = Some(1);

fn strike(mode: Option<u8>, index: u8) -> Plays {
    Plays::Strike(StrikeRef {
        action: ActivationAction::Primary,
        mode,
        index,
    })
}

fn models() -> HitZoneStore {
    let mut models = HitZoneStore::new();
    for path in [BODY, BLADE_VIEW, KNIFE_VIEW] {
        models.insert_for_test(ModelHandle::from(path), moves_model(&[]));
    }
    models
}

/// A player that starts with `blade`, and with `quick` for quick melee.
fn content(blade: Value, quick: Option<Value>) -> DataRegistry {
    let mut player = player_descriptor(&["blade"]);
    teach_moves(&mut player);
    let mut entities = vec![entity("blade", blade)];
    if let Some(quick) = quick {
        entities.push(entity("knife", quick));
        player.inventory.as_mut().unwrap().quick_melee =
            postretro_entities::data_descriptors::QuickMeleeChoice::Weapon("knife".to_owned());
    }
    entities.push(player);
    of(entities)
}

fn of(entities: Vec<EntityTypeDescriptor>) -> DataRegistry {
    let mut content = DataRegistry::default();
    content.replace_entity_types(entities);
    content
}

fn warnings(logs: &LogCapture) -> Vec<String> {
    let records = logs.records();
    let warned = records.iter().filter(|it| it.level <= Level::Warn);
    warned.map(|it| it.message.clone()).collect()
}

/// `blade` with a fault in a strike of its own, one in a mode's and one in a pose.
fn faulty(clip: &str) -> Value {
    with(blade(), |blade| {
        blade["primary"]["steps"][0]["view"]["clip"] = json!(clip);
        blade["modes"][1]["primary"]["steps"][0]["body"]["state"] = json!("no_state");
        blade["modes"][0]["clips"]["view"]["idle"]["clip"] = json!("no_pose");
    })
}

#[test]
fn each_fault_in_a_strike_or_a_pose_warns_once_and_counts_as_absent() {
    let models = models();
    let content = content(faulty("no_clip"), None);
    let mut links = ClipLinks::default();
    let logs = LogCapture::start();
    links.check_loadouts(&content, &models);
    links.check_loadouts(&content, &models);
    let expected = [
        "`blade` strike `slash` view on viewmodel `models/blade_view.glb`: the model has no \
         clip `no_clip`",
        "`blade` strike `rise` body on entity `player`: it declares no animation state \
         `no_state`",
        "`blade` mode `high` clips.view.idle on viewmodel `models/blade_view.glb`: the model \
         has no clip `no_pose`",
    ];
    for error in expected {
        logs.assert_logged_once(Level::Warn, error);
    }
    assert_eq!(warnings(&logs).len(), expected.len());

    let view = links.view(&content, &models, "blade");
    let (wielder, body) = links.body(&content, &models, PLAYER, "blade");
    assert!(links.views.entry(view, strike(None, 0)).is_none());
    assert!(links.views.entry(view, strike(None, 1)).is_some());
    assert!(links.body_entry(wielder, body, strike(None, 0)).is_some());
    assert!(links.body_entry(wielder, body, strike(LOW, 0)).is_none());
    assert!(links.views.entry(view, strike(LOW, 0)).is_some());
    // The pose that names no clip gives way to the weapon's own.
    let clip = |mode| {
        links
            .views
            .entry(view, Plays::Idle(mode))
            .unwrap()
            .clip_index
    };
    assert_eq!(clip(Some(0)), clip(None));
    assert_ne!(clip(LOW), clip(None));
}

#[test]
fn a_weapon_with_no_viewmodel_leaves_its_view_entries_unread_and_unsaid() {
    let models = models();
    let bare = with(faulty("no_clip"), |blade| {
        without(blade, "viewmodel");
        without(&mut blade["modes"][1]["primary"]["steps"][0], "body");
    });
    let content = content(bare, None);
    let mut links = ClipLinks::default();
    let logs = LogCapture::start();
    links.check_loadouts(&content, &models);
    let view = links.view(&content, &models, "blade");
    assert_eq!(warnings(&logs), [""; 0]);
    for plays in [Plays::Idle(None), Plays::Idle(LOW), strike(None, 1)] {
        assert!(links.views.entry(view, plays).is_none(), "{plays:?}");
    }
    let (wielder, body) = links.body(&content, &models, PLAYER, "blade");
    assert!(links.body_entry(wielder, body, strike(None, 0)).is_some());
}

#[test]
fn strikes_and_poses_resolve_on_a_weapon_with_no_clips_block() {
    let models = models();
    let content = content(with(blade(), |blade| without(blade, "clips")), None);
    let mut links = ClipLinks::default();
    let view = links.view(&content, &models, "blade");
    let (wielder, body) = links.body(&content, &models, PLAYER, "blade");
    for plays in [strike(None, 0), Plays::Idle(LOW)] {
        assert!(links.views.entry(view, plays).is_some(), "{plays:?}");
        assert!(
            links.body_entry(wielder, body, plays).is_some(),
            "{plays:?}"
        );
    }
    assert!(links.views.entry(view, Plays::Idle(None)).is_none());
}

#[test]
fn the_quick_melee_weapon_is_checked_as_the_level_loads() {
    let models = models();
    let quick = with(knife(), |knife| {
        knife["primary"]["steps"][0]["view"]["clip"] = json!("no_stab");
    });
    let content = content(blade(), Some(quick));
    let logs = LogCapture::start();
    ClipLinks::default().check_loadouts(&content, &models);
    logs.assert_logged_once(Level::Warn, "`knife` strike `stab` view on viewmodel");
}

/// A weapon that names a quick melee of its own brings it into the player's hands.
#[test]
fn the_quick_melee_a_carried_weapon_names_is_checked_as_the_level_loads() {
    let models = models();
    let quick = with(knife(), |knife| {
        knife["primary"]["steps"][0]["body"]["state"] = json!("no_stab");
    });
    let named = with(blade(), |blade| blade["quickMelee"] = json!("knife"));
    let content = content(named, Some(quick));
    let mut player = content.entities.last().unwrap().clone();
    player.inventory.as_mut().unwrap().quick_melee =
        postretro_entities::data_descriptors::QuickMeleeChoice::Off;
    let mut entities = content.entities.to_vec();
    *entities.last_mut().unwrap() = player;
    let logs = LogCapture::start();
    ClipLinks::default().check_loadouts(&of(entities), &models);
    logs.assert_logged_once(Level::Warn, "`knife` strike `stab` body on entity `player`");
}

#[test]
fn each_fault_in_a_charge_warns_once_and_counts_as_absent() {
    let models = models();
    let charged = with(blade(), |blade| {
        blade["primary"]["charge"] = json!({
            "minMs": 100, "fullMs": 300,
            "view": { "clip": "no_windup" }, "body": { "state": "no_state" },
        });
    });
    let content = content(charged, None);
    let mut links = ClipLinks::default();
    let logs = LogCapture::start();
    links.check_loadouts(&content, &models);
    links.check_loadouts(&content, &models);
    let warned = warnings(&logs);
    assert_eq!(warned.len(), 2, "{warned:?}");
    for clip in ["no_windup", "no_state"] {
        let faults = warned.iter().filter(|it| it.contains(clip));
        assert_eq!(faults.count(), 1, "{warned:?}");
    }
    let view = links.view(&content, &models, "blade");
    let (wielder, body) = links.body(&content, &models, PLAYER, "blade");
    let charge = Plays::Charge(ChargeRef {
        action: ActivationAction::Primary,
        mode: None,
    });
    assert!(links.views.entry(view, charge).is_none());
    assert!(links.body_entry(wielder, body, charge).is_none());
}
