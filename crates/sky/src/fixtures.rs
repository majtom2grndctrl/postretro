// A small sky and its document, for this crate's tests.
// See: context/lib/testing_guide.md

use serde_json::{Value, json};

use crate::{CheckedSky, SkyDocument, SkyWarning};

pub fn control(name: &str, start: f64) -> Value {
    json!({ "kind": "skyControl", "name": name, "start": start })
}

pub fn overhead() -> Value {
    json!({ "kind": "overhead", "image": "skies/clouds", "height": 300, "texel": 4.5 })
}

pub fn horizon() -> Value {
    json!({ "kind": "horizon", "image": "skies/city" })
}

pub fn driven_by(control: Value) -> Value {
    json!({ "bind": "drivenBy", "control": control })
}

/// `value` with `field` set to `to`; `field` steps into objects at each dot.
pub fn with(mut value: Value, field: &str, to: Value) -> Value {
    let mut at = &mut value;
    for step in field.split('.') {
        at = &mut at[step];
    }
    *at = to;
    value
}

pub fn sky(name: &str, layers: Value) -> Value {
    json!({
        "name": name,
        "zenith": [0.01, 0.02, 0.03],
        "horizon": [0.1, 0.04, 0.02],
        "wind": 90,
        "moon": { "angles": [-40, 200, 0], "color": [0.1, 0.16, 0.17] },
        "cityGlow": { "color": [0.62, 0.2, 0.075], "strength": 1 },
        "layers": layers,
    })
}

pub fn document(skies: Value) -> SkyDocument {
    let text = json!({ "version": 1, "skies": skies }).to_string();
    SkyDocument::from_json(&text).expect("a sound envelope")
}

pub fn check(skies: Value) -> (Vec<CheckedSky>, Vec<SkyWarning>) {
    document(skies).check(|_| true)
}
