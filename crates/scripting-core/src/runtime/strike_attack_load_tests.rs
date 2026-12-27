//! An attack that names its strike, or a melee weapon, through both commit
//! gates in both runtimes: what loads, what is refused and where, and the one
//! warning for strike fields nothing reads.
//! See: context/lib/entity_model.md §7c (Stances and attacks) · context/lib/scripting.md §2

use log::Level;
use postretro_entities::{EntityTypeDescriptor, ScriptCtx};
use postretro_foundation::{AttackParams, ResolutionMode};
use postretro_test_log_capture::LogCapture;
use serde_json::{Value, json};

use super::melee_load_tests::{
    action, blade, every_registration, manifest, strike, weapon_entity, with,
};
use super::mod_root_test_fixtures::{ModRoot, reload, runtime};

/// A strike an attack may swing: it sets its own reach and damage.
fn slam(fields: Value) -> Value {
    with(
        json!({ "kind": "strike", "name": "slam", "arc": 140, "reach": 3, "damage": 14 }),
        fields,
    )
}

/// An attack handle as `defineAttack` returns it.
fn attack(name: &str, fields: Value) -> Value {
    with(json!({ "kind": "attack", "name": name }), fields)
}

fn striking(fields: Value) -> Value {
    attack(
        "smash",
        with(
            json!({ "strike": slam(json!({})), "cooldownMs": 800 }),
            fields,
        ),
    )
}

/// An enemy that chases and performs each of `attacks` from its chase.
fn enemy(name: &str, attacks: &[Value]) -> Value {
    let mut activities = json!({ "chase": { "animation": "walk", "motion": "chaseTarget" } });
    let mut rows = Vec::new();
    for attack in attacks {
        let label = format!("swing_{}", rows.len());
        activities[&label] = json!({ "animation": "attack", "action": { "attack": attack } });
        rows.push(json!({ "to": label, "when": { "op": "const", "value": false } }));
    }
    let mut transitions = json!({ "chase": rows });
    for index in 0..attacks.len() {
        transitions[format!("swing_{index}")] = json!([{ "to": "chase" }]);
    }
    json!({ "canonicalName": name, "components": { "behavior": {
        "initial": "chase", "moveSpeed": 3, "activities": activities, "transitions": transitions,
    } } })
}

fn attack_of<'a>(
    entities: &'a [EntityTypeDescriptor],
    archetype: &str,
    name: &str,
) -> &'a AttackParams {
    entities
        .iter()
        .find(|entity| entity.canonical_name.as_deref() == Some(archetype))
        .and_then(|entity| entity.behavior.as_ref())
        .and_then(|graph| graph.attacks.get(name))
        .unwrap_or_else(|| panic!("`{archetype}` has the attack `{name}`"))
}

fn assert_refused(entities: &[Value], label: &str, parts: &[&str]) {
    every_registration(entities, label, |context, outcome| {
        let error = outcome.expect_err(context);
        for part in parts {
            assert!(error.contains(part), "{context}: lacks `{part}`: {error}");
        }
    });
}

#[test]
fn an_attack_names_a_strike_and_builds_its_own_melee_weapon() {
    let every_field = striking(json!({
        "cooldownMs": 0, "queueRange": 50, "engagementRadius": 2, "standoffDistance": 1.5,
        "sound": "slam_impact",
        "strike": slam(json!({
            "damageType": { "kind": "damageType", "name": "steel" },
            "window": { "startMs": 0, "endMs": 200 },
            "knockback": { "speed": 9 }, "scale": { "range": 1.5 },
        })),
    }));
    let entities = [
        enemy("brute", &[every_field]),
        // Another archetype's attack of the same name swings its own strike.
        enemy(
            "hound",
            &[striking(json!({ "strike": slam(json!({ "reach": 1 })) }))],
        ),
    ];
    every_registration(&entities, "strike attacks", |context, outcome| {
        let entities = outcome.unwrap_or_else(|error| panic!("{context}: {error}"));
        let smash = attack_of(&entities, "brute", "smash");
        assert_eq!(smash.reach(), Some(4.5), "{context}: scaled reach");
        assert_eq!(smash.queue_distance(), Some(50.0), "{context}");
        assert_eq!(smash.cooldown_ms, Some(0.0), "{context}");
        let weapon = smash.built_in_weapon().expect("a built-in weapon");
        assert_eq!(weapon.resolution, ResolutionMode::Melee, "{context}");
        assert_eq!((weapon.damage, weapon.range), (14.0, 3.0), "{context}");
        assert_eq!(weapon.sounds, None, "{context}");

        let other = attack_of(&entities, "hound", "smash");
        assert_eq!(other.reach(), Some(1.0), "{context}");
        // With no queue range of its own, an attack queues from its reach.
        assert_eq!(other.queue_distance(), Some(1.0), "{context}");
    });
}

// Regression: a cooldown past 60 s was refused.
#[test]
fn a_cooldown_past_a_minute_loads_whole() {
    let slow = enemy("brute", &[striking(json!({ "cooldownMs": 90000 }))]);
    every_registration(&[slow], "long cooldown", |context, outcome| {
        let entities = outcome.unwrap_or_else(|error| panic!("{context}: {error}"));
        let smash = attack_of(&entities, "brute", "smash");
        assert_eq!(smash.cooldown_ms, Some(90000.0), "{context}");
    });
}

#[test]
fn one_strike_handle_serves_a_weapon_and_two_attacks() {
    let shared = slam(json!({ "chain": { "startMs": 0, "endMs": 100 } }));
    let named = |name: &str| attack(name, json!({ "strike": shared, "cooldownMs": 800 }));
    let sword = blade(json!({ "primary": action(vec![shared.clone(), strike(json!({}))]) }));
    let entities = [
        weapon_entity("blade", sword),
        enemy("brute", &[named("smash"), named("sweep")]),
    ];
    every_registration(&entities, "shared strike", |context, outcome| {
        let entities = outcome.unwrap_or_else(|error| panic!("{context}: {error}"));
        let smash = attack_of(&entities, "brute", "smash");
        let sweep = attack_of(&entities, "brute", "sweep");
        assert_eq!(smash.strike, sweep.strike, "{context}");
        assert!(smash.strike.is_some(), "{context}");
    });
}

#[test]
fn a_strike_attack_refuses_what_its_form_does_not_take() {
    let at = |field: &str| format!("components.behavior.attacks.smash.{field}`");
    let blade_entity = weapon_entity("blade", blade(json!({})));
    let without = |field: &str| {
        let mut attack = striking(json!({}));
        attack.as_object_mut().unwrap().remove(field);
        attack
    };
    let bare = |field: &str| {
        let mut strike = slam(json!({}));
        strike.as_object_mut().unwrap().remove(field);
        striking(json!({ "strike": strike }))
    };
    let rows = [
        (
            striking(json!({ "weapon": blade_entity })),
            at("weapon"),
            "`slam`",
        ),
        (without("cooldownMs"), at("cooldownMs"), "is required"),
        (
            striking(json!({ "cooldownMs": 1.5 })),
            at("cooldownMs"),
            "whole",
        ),
        (
            striking(json!({ "cooldownMs": -1 })),
            at("cooldownMs"),
            "0 or more",
        ),
        (
            striking(json!({ "queueRange": 2.9 })),
            at("queueRange"),
            "strike.reach",
        ),
        (bare("reach"), at("strike.reach"), "is required"),
        (bare("damage"), at("strike.damage"), "is required"),
        (
            striking(json!({ "strike": slam(json!({
                "damageType": { "kind": "damageType", "name": "plasma" }
            })) })),
            at("strike.damageType"),
            "plasma",
        ),
    ];
    for (attack, path, reason) in rows {
        assert_refused(
            &[enemy("brute", &[attack])],
            &format!("{path} {reason}"),
            &["smash", &path, reason],
        );
    }
}

/// Refuse `field` on an attack that swings with the body, beside a strike or in
/// place of one, and on one that uses a weapon: each names the attack, where it
/// stands, and the strike field to write instead.
fn assert_belongs_on_a_strike(field: &str, value: Value, on_strike: &str) {
    let site = format!("components.behavior.activities.swing_0.action.attack.{field}`");
    let put = format!("put `{on_strike}` on a strike from `defineStrike`");
    let blade_entity = || weapon_entity("blade", blade(json!({})));
    let mut bare = json!({ "cooldownMs": 800 });
    bare[field] = value.clone();
    for (form, attack) in [
        ("no strike", attack("smash", bare)),
        ("strike", striking(json!({ field: value }))),
        (
            "weapon",
            attack("smash", json!({ "weapon": blade_entity(), field: value })),
        ),
    ] {
        assert_refused(
            &[blade_entity(), enemy("brute", &[attack])],
            &format!("{field} with {form}"),
            &["attack `smash`", &site, &put],
        );
    }
}

#[test]
fn damage_on_an_attack_fails_load_and_points_to_its_strike() {
    assert_belongs_on_a_strike("damage", json!(4), "damage");
}

#[test]
fn max_range_on_an_attack_fails_load_and_points_to_its_strikes_reach() {
    assert_belongs_on_a_strike("maxRange", json!(4), "reach");
}

#[test]
fn damage_type_on_an_attack_fails_load_and_points_to_its_strike() {
    let steel = json!({ "kind": "damageType", "name": "steel" });
    assert_belongs_on_a_strike("damageType", steel, "damageType");
}

/// A strike's own fields are judged where the attack handle stands, before its
/// name could replace that path.
#[test]
fn a_strike_no_handle_holds_is_refused_where_the_attack_stands() {
    let site = "components.behavior.activities.swing_0.action.attack.strike";
    for (strike, path, reason) in [
        (json!("slam"), format!("`{site}`"), "bare string"),
        (
            json!({ "name": "slam", "arc": 90 }),
            format!("`{site}`"),
            "not a handle",
        ),
        (
            json!({ "kind": "stance", "name": "low" }),
            format!("`{site}`"),
            "`stance` handle",
        ),
        (
            slam(json!({ "arc": 0 })),
            format!("`{site}.arc`"),
            "must be finite",
        ),
        (
            slam(json!({ "pellets": 2 })),
            format!("`{site}.pellets`"),
            "is not a strike field",
        ),
        (
            slam(json!({ "window": { "startMs": 0 } })),
            format!("`{site}.window.endMs`"),
            "is required",
        ),
        (
            slam(json!({
                "window": { "startMs": 0, "endMs": 200 }, "chain": { "startMs": 199, "endMs": 300 },
            })),
            format!("`{site}.chain.startMs`"),
            "must not precede `window.endMs`",
        ),
    ] {
        assert_refused(
            &[enemy("brute", &[striking(json!({ "strike": strike }))])],
            &format!("{path} {reason}"),
            &[&path, reason],
        );
    }
    // A field's refusal names both handles.
    assert_refused(
        &[enemy(
            "brute",
            &[striking(json!({ "strike": slam(json!({ "arc": 0 })) }))],
        )],
        "both names",
        &["attack `smash`, strike `slam`"],
    );
}

/// One rule for every place an attack handle stands: two of one name in one
/// archetype declare the same attack, its strike included.
#[test]
fn two_attacks_of_one_name_must_swing_the_same_strike() {
    let other = striking(json!({ "strike": slam(json!({ "arc": 90 })) }));
    assert_refused(
        &[enemy("brute", &[striking(json!({})), other])],
        "unequal",
        &["\"smash\" differently"],
    );
    let same = [striking(json!({})), striking(json!({}))];
    every_registration(&[enemy("brute", &same)], "equal", |context, outcome| {
        outcome.unwrap_or_else(|error| panic!("{context}: {error}"));
    });
}

#[test]
fn a_weapon_attack_queues_only_with_a_melee_weapon_and_from_its_reach() {
    let sword = || weapon_entity("blade", blade(json!({})));
    let bow = || {
        weapon_entity(
            "bow",
            json!({
                "resolution": "projectile", "damage": 5, "range": 20,
                "primary": action(vec![json!({ "kind": "shot" })]),
                "projectile": {
                    "speed": 40, "radius": 0.1, "lifetimeMs": 2000,
                    "visual": { "body": { "kind": "sprite", "sprite": "orb.png" } },
                },
            }),
        )
    };
    let swing = |weapon: Value, queue: f64| {
        let cut = json!({ "weapon": weapon, "queueRange": queue });
        enemy("guard", &[attack("cut", cut)])
    };
    every_registration(
        &[sword(), swing(sword(), 2.5)],
        "melee",
        |context, outcome| {
            let entities = outcome.unwrap_or_else(|error| panic!("{context}: {error}"));
            let cut = attack_of(&entities, "guard", "cut");
            assert_eq!(cut.queue_distance(), Some(2.5), "{context}");
        },
    );
    let path = "components.behavior.attacks.cut.queueRange`";
    assert_refused(
        &[sword(), swing(sword(), 2.4)],
        "short",
        &["`guard`", path, "2.5", "`blade`"],
    );
    assert_refused(
        &[bow(), swing(bow(), 30.0)],
        "projectile",
        &["`guard`", path, "`bow` is not melee"],
    );
}

#[test]
fn a_strike_field_no_swing_reads_warns_once_on_each_load() {
    let authored = json!({
        "swingMs": 400, "window": { "startMs": 0, "endMs": 100 },
        "chain": { "startMs": 100, "endMs": 200 },
        "view": { "clip": "Slam" }, "body": { "state": "slam" },
    });
    let mut listed = authored.clone();
    listed["name"] = json!("listed");
    let entities = vec![
        // `sweep` shares `smash`'s strike, and a weapon lists `chop`'s.
        enemy(
            "brute",
            &[
                striking(json!({ "strike": slam(authored.clone()) })),
                attack(
                    "sweep",
                    json!({ "strike": slam(authored), "cooldownMs": 0 }),
                ),
                attack(
                    "chop",
                    json!({ "strike": slam(listed.clone()), "cooldownMs": 0 }),
                ),
            ],
        ),
        enemy("hound", &[striking(json!({}))]),
        weapon_entity(
            "blade",
            blade(json!({ "secondary": action(vec![slam(listed)]) })),
        ),
    ];
    for lua in [false, true] {
        let root = ModRoot::new(&manifest(entities.clone()), lua);
        let ctx = ScriptCtx::new();
        let mut runtime = runtime(&ctx);
        let capture = LogCapture::start();
        let warned_once = |load: &str| {
            for field in ["view", "body", "swingMs", "chain"] {
                let warning = format!("strike `slam` authors `{field}`");
                capture.assert_logged_once(Level::Warn, &warning);
            }
            capture.assert_logged_once(Level::Warn, "attack `smash`: strike `slam` authors `view`");
            let warnings = capture.records();
            let count = warnings
                .iter()
                .filter(|record| record.message.contains("authors `"));
            assert_eq!(count.count(), 4, "lua={lua} {load}");
        };
        runtime
            .run_mod_init(&root.0)
            .unwrap_or_else(|error| panic!("lua={lua}: {error}"));
        runtime.seed_active_mod_init_dependencies(&root.0);
        warned_once("first load");
        capture.clear();
        reload(&mut runtime, &ctx, &root).unwrap_or_else(|error| panic!("lua={lua}: {error}"));
        warned_once("reload");
    }
}
