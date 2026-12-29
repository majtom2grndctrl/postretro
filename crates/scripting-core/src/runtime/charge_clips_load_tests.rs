//! The wind-up clips of an action's `charge` through both commit gates in both
//! runtimes, on every action a weapon can hold.
//! See: context/lib/entity_model.md §Components (Weapon clips)

use postretro_foundation::{
    ActivationCharge, BodyClipEntry, BodyClipEvent, ViewClipEntry, ViewClipEvent, WeaponDescriptor,
};
use serde_json::{Value, json};

use super::melee_load_tests::{
    action, assert_refused, blade, every_load, mode, strike, weapon_entity, with,
};

/// An action of one `step` that charges with `clips`.
fn charged(step: Value, clips: Value) -> Value {
    let charge = with(json!({ "minMs": 100, "fullMs": 800 }), clips);
    with(action(vec![step]), json!({ "charge": charge }))
}

/// Each action a weapon may charge, by path, with its weapon holding `made` there.
fn every_action(weapon: &Value, made: &Value) -> [(&'static str, Value); 4] {
    let of_mode = |lane: &str| json!({ "modes": [mode(json!({ lane: made }))] });
    [
        ("primary", with(weapon.clone(), json!({ "primary": made }))),
        (
            "secondary",
            with(weapon.clone(), json!({ "secondary": made })),
        ),
        ("modes[0].primary", with(weapon.clone(), of_mode("primary"))),
        (
            "modes[0].secondary",
            with(weapon.clone(), of_mode("secondary")),
        ),
    ]
}

fn charge_at<'a>(weapon: &'a WeaponDescriptor, path: &str) -> &'a ActivationCharge {
    let action = match path {
        "primary" => Some(&weapon.primary),
        "secondary" => weapon.secondary.as_ref(),
        "modes[0].primary" => weapon.modes[0].primary.as_ref(),
        _ => weapon.modes[0].secondary.as_ref(),
    };
    action.and_then(|action| action.charge.as_ref()).unwrap()
}

#[test]
fn a_wind_up_loads_on_every_action_of_a_gun_and_a_melee_weapon() {
    let clips = json!({
        "view": {
            "clip": "windup", "crossfadeMs": 40,
            "events": { "full": { "sound": "sfx/hum", "emits": "shiver" } },
        },
        "body": { "state": "windup", "events": { "full": { "sound": "sfx/hum" } } },
    });
    let hum = || "sfx/hum".to_string();
    let view = ViewClipEntry {
        clip: "windup".to_string(),
        crossfade_ms: Some(40.0),
        events: [(
            "full".to_string(),
            ViewClipEvent {
                sound: Some(hum()),
                emits: Some("shiver".to_string()),
            },
        )]
        .into(),
    };
    let body = BodyClipEntry {
        state: "windup".to_string(),
        events: [("full".to_string(), BodyClipEvent { sound: hum() })].into(),
    };
    let viewmodel = json!({ "viewmodel": "models/held/view.gltf" });
    let gun = with(
        blade(viewmodel.clone()),
        json!({ "resolution": "hitscan", "primary": action(vec![json!({ "kind": "shot" })]) }),
    );
    for (weapon, step) in [
        (blade(viewmodel), strike(json!({}))),
        (gun, json!({ "kind": "shot" })),
    ] {
        for (path, weapon) in every_action(&weapon, &charged(step.clone(), clips.clone())) {
            every_load(
                &[weapon_entity("held", weapon)],
                path,
                |context, outcome| {
                    let weapons = outcome.unwrap_or_else(|error| panic!("{context}: {error}"));
                    let charge = charge_at(&weapons[0], path);
                    assert_eq!(charge.view.as_ref(), Some(&view), "{context}");
                    assert_eq!(charge.body.as_ref(), Some(&body), "{context}");
                },
            );
        }
    }
}

#[test]
fn a_refused_charge_field_names_its_path() {
    let held = blade(json!({ "viewmodel": "models/held/view.gltf" }));
    let mut rows = Vec::new();
    for (clips, field, reason) in [
        (
            json!({ "veiw": {} }),
            "veiw",
            "is not a charge field; expected minMs, fullMs, interruptedBy, view or body",
        ),
        (json!({ "view": {} }), "view.clip", "is required"),
        (json!({ "view": "windup" }), "view", "must be an object"),
        (
            json!({ "view": { "clip": "windup", "loop": true } }),
            "view.loop",
            "is not a view clip field",
        ),
        (
            json!({ "view": { "clip": "windup", "crossfadeMs": -1 } }),
            "view.crossfadeMs",
            "must be finite in",
        ),
        (
            json!({ "view": { "clip": "windup", "events": { "full": {} } } }),
            "view.events.full",
            "needs a `sound` or an `emits`",
        ),
        (json!({ "body": {} }), "body.state", "is required"),
        (
            json!({ "body": { "clip": "windup" } }),
            "body.clip",
            "is not a body clip field",
        ),
        (
            json!({ "body": { "state": "windup", "events": { "full": { "emits": "shiver" } } } }),
            "body.events.full.emits",
            "is not a body event field",
        ),
    ] {
        // One parser reads every action's charge, so one bad field proves each path.
        let actions = every_action(&held, &charged(strike(json!({})), clips));
        let paths = if field == "view.clip" {
            actions.len()
        } else {
            1
        };
        for (path, weapon) in actions.into_iter().take(paths) {
            let at = format!("`components.weapon.{path}.charge.{field}`");
            rows.push((weapon, at, reason));
        }
    }
    // A view clip lives in the viewmodel; a body state plays on the wielder.
    let clips = json!({ "view": { "clip": "windup" } });
    let bare = every_action(&blade(json!({})), &charged(strike(json!({})), clips));
    let (own, shared): (Vec<_>, Vec<_>) =
        (bare.into_iter()).partition(|(path, _)| !path.starts_with("modes"));
    for (path, weapon) in own {
        let at = format!("`components.weapon.{path}.charge.view`");
        rows.push((weapon, at, "author `components.weapon.viewmodel` too"));
    }
    assert_refused(
        rows.iter()
            .map(|(weapon, at, reason)| (weapon.clone(), at.as_str(), *reason))
            .collect(),
    );

    // Weapons share a mode, so its clips suit one with a viewmodel and spare another.
    let clips = json!({ "body": { "state": "windup" } });
    let body = blade(json!({ "primary": charged(strike(json!({})), clips) }));
    for (path, weapon) in shared.into_iter().chain([("primary", body)]) {
        every_load(
            &[weapon_entity("blade", weapon)],
            path,
            |context, outcome| {
                outcome.unwrap_or_else(|error| panic!("{context}, no viewmodel: {error}"));
            },
        );
    }
}
