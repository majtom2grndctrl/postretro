//! `inventory.quickMelee` and the engine's own `fists`, through both commit
//! gates in both runtimes: first load and reload.
//! See: context/lib/scripting.md §2 (Data context lifecycle)

use postretro_entities::data_descriptors::{QuickMeleeChoice, fists_entity};
use postretro_foundation::FISTS_NAME;
use serde_json::{Value, json};

use super::melee_load_tests::{blade, every_registration, weapon_entity};

fn player(inventory: Value) -> Value {
    json!({ "canonicalName": "player", "components": { "inventory": inventory } })
}

#[test]
fn every_mod_registers_fists_once_after_its_own_entities() {
    let knife = weapon_entity("knife", blade(json!({})));
    for (entities, label) in [(vec![], "an empty mod"), (vec![knife], "a mod")] {
        every_registration(&entities, label, |context, outcome| {
            let registered = outcome.unwrap_or_else(|error| panic!("{context}: {error}"));
            assert_eq!(registered.len(), entities.len() + 1, "{context}");
            assert_eq!(registered.last(), Some(&fists_entity()), "{context}");
        });
    }
}

#[test]
fn quick_melee_is_fists_when_omitted_none_when_false_and_else_the_weapon_named() {
    let knife = weapon_entity("knife", blade(json!({})));
    let fists =
        json!({ "canonicalName": FISTS_NAME, "components": { "weapon": blade(json!({})) } });
    for (inventory, choice, swings) in [
        (json!({}), QuickMeleeChoice::Omitted, Some(FISTS_NAME)),
        (json!({ "quickMelee": false }), QuickMeleeChoice::Off, None),
        (
            json!({ "quickMelee": knife }),
            QuickMeleeChoice::Weapon("knife".to_string()),
            Some("knife"),
        ),
        (
            json!({ "quickMelee": fists }),
            QuickMeleeChoice::Weapon(FISTS_NAME.to_string()),
            Some(FISTS_NAME),
        ),
    ] {
        let entities = [knife.clone(), player(inventory)];
        every_registration(&entities, "accepted", |context, outcome| {
            let registered = outcome.unwrap_or_else(|error| panic!("{context}: {error}"));
            let inventory = registered[1].inventory.as_ref().expect(context);
            assert_eq!(inventory.quick_melee, choice, "{context}");
            assert_eq!(inventory.quick_melee.weapon(), swings, "{context}");
        });
    }
}

#[test]
fn a_quick_melee_that_is_no_melee_weapon_without_ammo_is_refused_by_player_and_key() {
    let knife = |fields| weapon_entity("knife", blade(fields));
    let ammo = json!({
        "resource": { "kind": "ammo", "type": "shells", "magazine": 2, "reserve": 4, "reloadMs": 100 },
    });
    let pistol = weapon_entity(
        "pistol",
        json!({
            "resolution": "hitscan", "damage": 10, "range": 50,
            "primary": { "trigger": "press", "recoveryMs": 100, "steps": [{ "kind": "shot" }] },
        }),
    );
    let mesh_only = json!({ "canonicalName": "crate", "components": {} });
    let names = |weapon: &Value| json!({ "quickMelee": weapon });
    for (listed, inventory, reason) in [
        (
            vec![pistol.clone()],
            names(&pistol),
            "must be a melee weapon",
        ),
        (vec![knife(ammo.clone())], names(&knife(ammo)), "`ammo`"),
        (
            vec![],
            names(&knife(json!({}))),
            "names no weapon this mod lists",
        ),
        (vec![mesh_only.clone()], names(&mesh_only), "a weapon block"),
        (
            vec![knife(json!({}))],
            json!({ "quickMelee": "knife" }),
            "`defineEntity`",
        ),
        (vec![], json!({ "quickMelee": true }), "`false` for none"),
        (
            vec![],
            json!({ "quickMelle": false }),
            "unknown field `quickMelle`",
        ),
    ] {
        let entities: Vec<_> = listed.into_iter().chain([player(inventory)]).collect();
        every_registration(&entities, reason, |context, outcome| {
            let error = outcome.expect_err(context);
            for part in ["`player`", "components.inventory", "quickMel", reason] {
                assert!(error.contains(part), "{context}: lacks `{part}`: {error}");
            }
        });
    }
}

#[test]
fn a_mod_entity_named_fists_is_refused() {
    let own = weapon_entity(FISTS_NAME, blade(json!({})));
    every_registration(&[own], "fists", |context, outcome| {
        let error = outcome.expect_err(context);
        for part in ["entities[0].canonicalName", "`fists`"] {
            assert!(error.contains(part), "{context}: lacks `{part}`: {error}");
        }
    });
}
