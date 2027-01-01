//! The `quickMelee` of a player and of a weapon, and the engine's own `fists`,
//! through both commit gates in both runtimes: first load and reload.
//! See: context/lib/scripting.md §2 (Data context lifecycle)

use postretro_entities::data_descriptors::{QuickMeleeChoice, fists_entity};
use postretro_foundation::FISTS_NAME;
use serde_json::{Value, json};

use super::melee_load_tests::{blade, every_registration, weapon_entity, with};

fn player(inventory: Value) -> Value {
    json!({ "canonicalName": "player", "components": { "inventory": inventory } })
}

/// A weapon of the sort `resolution` names, with every key of `fields`.
fn weapon(name: &str, resolution: &str, fields: Value) -> Value {
    let fired = json!({
        "resolution": resolution,
        "primary": { "trigger": "press", "recoveryMs": 100, "steps": [{ "kind": "shot" }] },
    });
    let own = if resolution == "melee" {
        json!({})
    } else {
        fired
    };
    weapon_entity(name, with(blade(own), fields))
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
            assert_eq!(inventory.quick_melee_weapon(), swings, "{context}");
        });
    }
}

#[test]
fn a_weapon_of_any_sort_names_its_own_quick_melee() {
    let butt = weapon("butt", "melee", json!({ "quickMelee": false }));
    for resolution in ["hitscan", "melee"] {
        for (fields, choice) in [
            (json!({}), QuickMeleeChoice::Omitted),
            (json!({ "quickMelee": false }), QuickMeleeChoice::Off),
            (
                json!({ "quickMelee": butt }),
                QuickMeleeChoice::Weapon("butt".to_string()),
            ),
        ] {
            let entities = [butt.clone(), weapon("held", resolution, fields)];
            every_registration(&entities, resolution, |context, outcome| {
                let registered = outcome.unwrap_or_else(|error| panic!("{context}: {error}"));
                let held = registered[1].weapon.as_ref().expect(context);
                assert_eq!(held.quick_melee, choice, "{context}");
            });
        }
    }
}

#[test]
fn a_quick_melee_allows_direct_ammo_and_refuses_magazine_or_non_melee_by_owner_and_key() {
    let knife = |fields| weapon_entity("knife", blade(fields));
    let shells = json!({ "kind": "resource", "name": "shells" });
    let direct_knife = knife(json!({
        "ammo": { "resource": shells, "costPerShot": 2 },
    }));
    every_registration(
        &[
            direct_knife.clone(),
            player(json!({ "quickMelee": direct_knife })),
        ],
        "direct ammo quickMelee accepted",
        |context, outcome| {
            let registered = outcome.unwrap_or_else(|error| panic!("{context}: {error}"));
            let inventory = registered[1].inventory.as_ref().expect(context);
            assert_eq!(inventory.quick_melee_weapon(), Some("knife"), "{context}");
        },
    );

    let magazine_ammo = json!({
        "ammo": { "resource": shells, "magazine": 2, "reserve": 4, "reloadMs": 100 },
    });
    let pistol = weapon("pistol", "hitscan", json!({}));
    let mesh_only = json!({ "canonicalName": "crate", "components": {} });
    let names = |weapon: &Value| json!({ "quickMelee": weapon });
    for (listed, fields, reason) in [
        (
            vec![pistol.clone()],
            names(&pistol),
            "must be a melee weapon",
        ),
        (
            vec![knife(magazine_ammo.clone())],
            names(&knife(magazine_ammo)),
            "`components.weapon.ammo.magazine`",
        ),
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
        let rifle = weapon("rifle", "hitscan", fields.clone());
        for (owner, name, block) in [
            (player(fields), "`player`", "components.inventory"),
            (rifle, "`rifle`", "components.weapon"),
        ] {
            let entities: Vec<_> = listed.iter().cloned().chain([owner]).collect();
            every_registration(&entities, reason, |context, outcome| {
                let error = outcome.expect_err(context);
                for part in [name, block, "quickMel", reason] {
                    assert!(error.contains(part), "{context}: lacks `{part}`: {error}");
                }
            });
        }
    }
}

// What the parsers cannot know, the whole list of entities tells, by index.
#[test]
fn a_choice_the_mod_does_not_list_is_refused_at_its_own_entity() {
    let club = weapon("club", "melee", json!({}));
    let rifle = weapon("rifle", "hitscan", json!({ "quickMelee": club }));
    let knife = weapon("knife", "melee", json!({}));
    every_registration(&[knife, rifle], "unlisted", |context, outcome| {
        let error = outcome.expect_err(context);
        let expected = "`entities[1].components.weapon.quickMelee`: `club` names no weapon this mod lists in `entities`";
        assert!(error.contains(expected), "{context}: {error}");
    });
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
