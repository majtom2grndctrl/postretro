//! Melee weapons and their strikes through both commit gates in both runtimes:
//! first load (`run_mod_init`) and reload (`commit_staged_manifest_result`).
//! See: context/lib/scripting.md §2 (Data context lifecycle) · context/lib/entity_model.md §Components

use postretro_entities::{EntityTypeDescriptor, ScriptCtx};
use postretro_foundation::{ActivationStepDescriptor, FISTS_NAME, WeaponDescriptor};
use serde_json::{Value, json};

use super::mod_root_test_fixtures::{ModRoot, reload, runtime};

/// `base` with every key of `fields` set over it.
pub(super) fn with(mut base: Value, fields: Value) -> Value {
    for (key, value) in fields.as_object().expect("fields are an object") {
        base[key] = value.clone();
    }
    base
}

/// A strike handle as `defineStrike` lowers it, with only `arc` authored.
pub(super) fn strike(fields: Value) -> Value {
    with(
        json!({ "kind": "strike", "name": "slash", "arc": 100 }),
        fields,
    )
}

pub(super) fn action(steps: Vec<Value>) -> Value {
    json!({ "trigger": "press", "recoveryMs": 700, "steps": steps })
}

/// A melee weapon of one plain strike.
pub(super) fn blade(fields: Value) -> Value {
    with(
        json!({
            "resolution": "melee", "damage": 30, "range": 2.5,
            "primary": action(vec![strike(json!({}))]),
        }),
        fields,
    )
}

pub(super) fn swinging(step: Value) -> Value {
    blade(json!({ "primary": action(vec![step]) }))
}

pub(super) fn mode(fields: Value) -> Value {
    with(json!({ "kind": "attackMode", "name": "lowStance" }), fields)
}

pub(super) fn weapon_entity(name: &str, weapon: Value) -> Value {
    json!({ "canonicalName": name, "components": { "weapon": weapon } })
}

pub(super) fn manifest(entities: Vec<Value>) -> Value {
    json!({
        "name": "Melee", "id": "melee", "version": "1",
        "damageTypes": [{ "kind": "damageType", "name": "steel", "matrix": { "health": 1 } }],
        "resources": [{ "kind": "resource", "name": "shells", "max": 250 }],
        "entities": entities,
    })
}

/// The entities `root` registers, or why it does not, at each gate on its own
/// live state.
fn both_gates(root: &ModRoot) -> [(&'static str, Result<Vec<EntityTypeDescriptor>, String>); 2] {
    let ctx = ScriptCtx::new();
    let mut first = runtime(&ctx);
    let first = first
        .run_mod_init(&root.0)
        .map_err(|error| error.to_string())
        .map(|_| {
            let manifest = first.mod_manifest().expect("a loaded manifest");
            manifest.entities.clone()
        });
    let ctx = ScriptCtx::new();
    let reloaded = reload(&mut runtime(&ctx), &ctx, root)
        .map(|()| ctx.data_registry.borrow().entities.clone());
    [("first load", first), ("reload", reloaded)]
}

/// Load `entities` through both gates in both runtimes, handing `judge` the
/// mod's own weapons or why it was refused.
pub(super) fn every_load(
    entities: &[Value],
    label: &str,
    judge: impl Fn(&str, Result<Vec<WeaponDescriptor>, String>),
) {
    let own = |entity: EntityTypeDescriptor| {
        entity
            .weapon
            .filter(|_| entity.canonical_name.as_deref() != Some(FISTS_NAME))
    };
    every_registration(entities, label, |context, outcome| {
        let weapons = |all: Vec<_>| all.into_iter().filter_map(own).collect();
        judge(context, outcome.map(weapons));
    });
}

/// Load `entities` through both gates in both runtimes, handing `judge` all
/// that is registered or why it was refused.
pub(super) fn every_registration(
    entities: &[Value],
    label: &str,
    judge: impl Fn(&str, Result<Vec<EntityTypeDescriptor>, String>),
) {
    for lua in [false, true] {
        let root = ModRoot::new(&manifest(entities.to_vec()), lua);
        for (gate, outcome) in both_gates(&root) {
            judge(&format!("lua={lua} {gate} {label}"), outcome);
        }
    }
}

pub(super) fn assert_refused(rows: Vec<(Value, &str, &str)>) {
    for (weapon, path, reason) in rows {
        every_load(
            &[weapon_entity("blade", weapon)],
            &format!("`{path}` `{reason}`"),
            |context, outcome| {
                let error = outcome.expect_err(context);
                for part in ["descriptor `blade`", path, reason] {
                    assert!(error.contains(part), "{context}: lacks `{part}`: {error}");
                }
            },
        );
    }
}

pub(super) fn steps(weapon: &WeaponDescriptor) -> &[ActivationStepDescriptor] {
    &weapon.primary.steps
}

#[test]
fn a_step_that_is_no_strike_handle_is_refused() {
    let first = "`components.weapon.primary.steps[0]`";
    assert_refused(vec![
        (swinging(json!("slash")), first, "`defineStrike`"),
        (swinging(json!(7)), first, "must be an object"),
        (
            swinging(json!({ "name": "slash", "arc": 90 })),
            first,
            "has no `kind`",
        ),
        (
            swinging(json!({ "kind": "attackMode", "name": "lowStance" })),
            first,
            "`attackMode`",
        ),
        (
            swinging(json!({ "kind": "shot" })),
            "`components.weapon.primary.steps`",
            "must hold strikes from `defineStrike`",
        ),
        (
            blade(
                json!({ "primary": action(vec![strike(json!({ "chain": { "startMs": 0, "endMs": 1 } })), json!({ "kind": "shot" })]) }),
            ),
            "`components.weapon.primary.steps`",
            "holds strikes or shots, not both",
        ),
    ]);
}

#[test]
fn a_combo_is_one_to_sixteen_strikes_chained_to_the_next() {
    let linked = || strike(json!({ "chain": { "startMs": 0, "endMs": 100 } }));
    let combo = |count: usize| blade(json!({ "primary": action(vec![linked(); count]) }));
    // One handle fills every step, the last one's chain unread.
    every_load(
        &[weapon_entity("blade", combo(16))],
        "sixteen strikes",
        |context, outcome| {
            let weapons = outcome.unwrap_or_else(|error| panic!("{context}: {error}"));
            assert_eq!(steps(&weapons[0]).len(), 16, "{context}");
        },
    );
    let steps = "`components.weapon.primary.steps`";
    assert_refused(vec![
        (combo(0), steps, "must contain 1–16 strikes"),
        (combo(17), steps, "must contain 1–16 strikes"),
        (combo(65), steps, "must contain 1–16 strikes"),
        (
            blade(json!({ "modes": [mode(json!({ "primary": action(vec![]) }))] })),
            "`components.weapon.modes[0].primary.steps`",
            "must contain 1–16 strikes",
        ),
        (
            blade(json!({ "primary": action(vec![strike(json!({})), linked()]) })),
            "`components.weapon.primary.steps[0].chain`",
            "is required before a later strike",
        ),
    ]);
}

#[test]
fn one_strike_fills_many_places_and_two_strikes_share_a_name() {
    let shared = strike(json!({ "chain": { "startMs": 0, "endMs": 100 } }));
    let namesake = strike(json!({ "arc": 45 }));
    let sword = blade(json!({
        "primary": action(vec![shared.clone(), shared.clone(), namesake.clone()]),
        "secondary": action(vec![namesake.clone()]),
        "modes": [mode(json!({
            "primary": action(vec![shared.clone()]), "rangeScale": 1.5,
            "damageType": { "kind": "damageType", "name": "steel" },
        }))],
    }));
    let club = blade(json!({ "primary": action(vec![shared]) }));
    every_load(
        &[weapon_entity("blade", sword), weapon_entity("club", club)],
        "shared",
        |context, outcome| {
            let weapons = outcome.unwrap_or_else(|error| panic!("{context}: {error}"));
            let [sword, club] = weapons.as_slice() else {
                panic!("{context}: two weapons: {weapons:?}")
            };
            let [first, second, last] = steps(sword) else {
                panic!("{context}: three strikes: {sword:?}")
            };
            assert_eq!(first, second, "{context}");
            assert_ne!(first, last, "{context}: the namesake is its own strike");
            assert_eq!(steps(club), std::slice::from_ref(first), "{context}");
        },
    );
}

#[test]
fn a_melee_weapon_refuses_what_only_a_shot_reads() {
    let shot = action(vec![json!({ "kind": "shot" })]);
    let projectile = json!({
        "speed": 40, "radius": 0.5, "lifetimeMs": 2000,
        "visual": { "body": { "kind": "sprite", "sprite": "orb.png" } },
    });
    let melee = "`melee`";
    let mut rows = vec![
        (
            blade(json!({ "pelletCount": 2 })),
            "`components.weapon.pelletCount`",
            melee,
        ),
        (
            blade(json!({ "projectile": projectile })),
            "`components.weapon.projectile`",
            melee,
        ),
        (
            blade(json!({ "splash": { "radius": 3 } })),
            "`components.weapon.splash`",
            melee,
        ),
        (
            blade(json!({ "muzzleOffset": [0, 0, 1] })),
            "`components.weapon.muzzleOffset`",
            melee,
        ),
        (
            blade(json!({ "secondary": shot })),
            "`components.weapon.secondary.steps`",
            "must hold strikes",
        ),
        (
            blade(json!({ "modes": [mode(json!({ "primary": shot }))] })),
            "`components.weapon.modes[0].primary.steps`",
            "must hold strikes",
        ),
        (
            blade(json!({ "modes": [mode(json!({ "secondary": shot }))] })),
            "`components.weapon.modes[0].secondary.steps`",
            "must hold strikes",
        ),
        (
            blade(json!({ "modes": [mode(json!({ "projectile": projectile }))] })),
            "`components.weapon.modes[0].projectile`",
            melee,
        ),
        (
            blade(json!({ "modes": [mode(json!({ "splash": { "radius": 3 } }))] })),
            "`components.weapon.modes[0].splash`",
            melee,
        ),
        (
            blade(
                json!({ "modes": [mode(json!({ "clips": { "view": { "fire": { "clip": "slash" } } } }))] }),
            ),
            "`components.weapon.modes[0].clips.view.fire`",
            "not a clip of an attack mode",
        ),
        (
            with(blade(json!({})), json!({ "resolution": "hitscan" })),
            "`components.weapon.primary.steps`",
            "needs `components.weapon.resolution` to be `melee`",
        ),
        (
            blade(json!({
                "resolution": "hitscan", "primary": shot,
                "modes": [mode(json!({ "primary": action(vec![strike(json!({}))]) }))],
            })),
            "`components.weapon.modes[0].primary.steps`",
            "needs `components.weapon.resolution` to be `melee`",
        ),
    ];
    let spread = [
        "spreadDegrees",
        "bloomPerShotDegrees",
        "bloomMaxDegrees",
        "bloomDecayDegreesPerSecond",
        "bloomDecayDelayMs",
        "movementSpreadDegrees",
        "spreadVerticalBias",
    ]
    .map(|field| (field, format!("`components.weapon.{field}`")));
    // An authored 0 says the author expects spread to mean something here.
    for (field, path) in &spread {
        rows.push((blade(json!({ *field: 0 })), path.as_str(), melee));
    }
    assert_refused(rows);

    every_load(
        &[weapon_entity("blade", blade(json!({ "pelletCount": 1 })))],
        "one pellet",
        |context, outcome| {
            outcome.unwrap_or_else(|error| panic!("{context}: {error}"));
        },
    );
}
