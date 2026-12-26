use super::*;
use crate::fixtures::{check, control, document, driven_by, horizon, overhead, sky, with};
use crate::{HelperDescriptor, LayerKindDescriptor};
use serde_json::json;

/// The one warning a sky of `layer` alone gives, with its layer gone.
fn dropped(layer: Value) -> SkyWarning {
    let (skies, mut warnings) = check(json!([sky("rooftop", json!([layer.clone(), horizon()]))]));
    assert_eq!(warnings.len(), 1, "{layer}: {warnings:?}");
    assert_eq!(
        skies[0].layers.len(),
        1,
        "{layer}: the layer beside it stays"
    );
    assert_eq!(skies[0].dropped_layers, 1);
    let warning = warnings.remove(0);
    assert_eq!(warning.sky.as_deref(), Some("rooftop"));
    assert!(warning.message.ends_with(LAYER_DROPPED), "{warning}");
    assert!(warning.layer.as_ref().unwrap().starts_with("layer 1"));
    warning
}

fn kept(layer: Value) -> LayerDescriptor {
    let (mut skies, warnings) = check(json!([sky("rooftop", json!([layer.clone()]))]));
    assert_eq!(warnings, [], "{layer}");
    skies.remove(0).layers.remove(0).descriptor
}

fn streak() -> Value {
    json!({ "bind": "streak", "control": control("strike", 0.0), "order": ["o"], "width": 0.1 })
}

fn blink() -> Value {
    json!({ "bind": "blink", "order": "o", "seconds": 280 })
}

fn driven_number() -> Value {
    json!({ "bind": "drivenNumber", "control": control("power", 1.0), "from": 0, "to": 1 })
}

#[test]
fn a_layer_value_out_of_its_bounds_costs_that_layer_and_names_the_field() {
    let glow = |helper: Value| with(overhead(), "glow", helper);
    let null = Value::Null;
    let cases = [
        (with(overhead(), "height", json!(0)), "height"),
        (with(overhead(), "height", null.clone()), "height"),
        (with(overhead(), "texel", json!(-1)), "texel"),
        (with(overhead(), "tilt", json!(80.5)), "tilt"),
        (with(overhead(), "tilt", json!(-1)), "tilt"),
        (with(overhead(), "facing", null.clone()), "facing"),
        (with(overhead(), "speed", null.clone()), "speed"),
        (with(horizon(), "distance", json!(0)), "distance"),
        (with(horizon(), "arc", json!(0)), "arc"),
        (with(horizon(), "arc", json!(360.5)), "arc"),
        (with(horizon(), "image", null.clone()), "image"),
        (with(horizon(), "image", json!("../secrets")), "image"),
        (with(horizon(), "image", json!("/etc/x")), "image"),
        (with(horizon(), "image", json!("C:\\x")), "image"),
        (with(horizon(), "image", json!("skies/city.png")), "image"),
        (with(horizon(), "speed", json!(1e300)), "speed"),
        (with(horizon(), "dither", json!("tile.png")), "dither"),
        (glow(with(streak(), "width", json!(0))), "glow.width"),
        (glow(with(streak(), "width", json!(1.5))), "glow.width"),
        (glow(with(streak(), "order", json!([]))), "glow.order"),
        (
            glow(with(streak(), "color", json!([1, -1, 1]))),
            "glow.color",
        ),
        (glow(with(blink(), "share", json!(0))), "glow.share"),
        (glow(with(blink(), "share", json!(1))), "glow.share"),
        (glow(with(blink(), "seconds", json!(-1))), "glow.seconds"),
        (glow(with(blink(), "span", json!(0))), "glow.span"),
        (glow(with(blink(), "facing", null)), "glow.facing"),
        (
            glow(json!([blink(), blink(), blink(), blink(), blink()])),
            "glow",
        ),
        (
            glow(json!([blink(), with(blink(), "share", json!(2))])),
            "glow[1].share",
        ),
    ];
    for (layer, field) in cases {
        assert_eq!(dropped(layer).field.as_deref(), Some(field));
    }
}

#[test]
fn every_value_at_the_edge_of_its_range_is_kept_without_a_warning() {
    let tiny = json!(1e-6);
    for layer in [
        with(
            with(overhead(), "height", tiny.clone()),
            "texel",
            tiny.clone(),
        ),
        with(overhead(), "tilt", json!(0)),
        with(overhead(), "tilt", json!(80)),
        with(
            with(horizon(), "distance", tiny.clone()),
            "arc",
            tiny.clone(),
        ),
        with(horizon(), "arc", json!(360)),
        with(with(horizon(), "arc", json!(180)), "speed", json!(5)),
        with(horizon(), "emissive", json!(0)),
        with(horizon(), "emissive", json!(64)),
        with(overhead(), "glow", with(streak(), "width", tiny.clone())),
        with(overhead(), "glow", with(streak(), "width", json!(1))),
        with(
            overhead(),
            "glow",
            with(streak(), "color", json!([0, 0, 0])),
        ),
        with(overhead(), "glow", with(blink(), "share", tiny.clone())),
        with(overhead(), "glow", with(blink(), "share", json!(0.999))),
        with(overhead(), "glow", with(blink(), "seconds", json!(0.5))),
        with(overhead(), "glow", with(blink(), "span", tiny)),
        with(
            overhead(),
            "visible",
            json!([blink(), blink(), blink(), blink()]),
        ),
        with(overhead(), "visible", driven_by(control("a", 0.0))),
        with(
            overhead(),
            "visible",
            driven_by(control(&"n".repeat(64), 1.0)),
        ),
    ] {
        kept(layer);
    }
    let black = with(sky("s", json!([])), "zenith", json!([0, 0, 0]));
    let dark = with(black, "cityGlow.strength", json!(0));
    assert_eq!(check(json!([dark])).1, []);
}

#[test]
fn absent_values_read_their_defaults() {
    let layer = kept(horizon());
    let ring = LayerKindDescriptor::Horizon {
        distance: None,
        arc: 360.0,
        facing: 0.0,
    };
    assert_eq!(layer.kind, ring);
    assert_eq!((layer.emissive, layer.from), (None, None));
    let mut unstarted = control("power", 0.0);
    unstarted.as_object_mut().unwrap().remove("start");
    let glow = json!([streak(), blink(), driven_by(unstarted)]);
    let layer = kept(with(overhead(), "glow", glow));
    let [
        HelperDescriptor::Streak(streak),
        HelperDescriptor::Blink(blink),
        HelperDescriptor::DrivenBy(driven),
    ] = layer.glow.as_slice()
    else {
        panic!("{:?}", layer.glow);
    };
    assert_eq!(streak.color, [1.0; 3]);
    assert_eq!(blink.share, 0.8);
    assert_eq!(driven.transition, crate::TransitionDescriptor::Cut);
    assert_eq!(driven.control.start, 1.0);
    assert_eq!((driven.place.span, driven.place.facing), (None, 0.0));
}

#[test]
fn a_form_on_the_wrong_property_and_a_wrong_shape_cost_the_layer() {
    let mut nameless = control("x", 1.0);
    nameless["name"] = json!("no spaces here");
    let cases = [
        (
            with(overhead(), "speed", driven_by(control("p", 1.0))),
            "speed",
            "from, to",
        ),
        (
            with(overhead(), "glow", driven_number()),
            "glow",
            "moves a number",
        ),
        (
            with(overhead(), "visible", streak()),
            "visible",
            "on `glow` alone",
        ),
        (
            with(overhead(), "visible", driven_by(json!("power"))),
            "visible.control",
            "\"power\"",
        ),
        (
            with(overhead(), "visible", driven_by(nameless)),
            "visible.control.name",
            "64",
        ),
        (
            with(overhead(), "glow", json!("power")),
            "glow",
            "not an object",
        ),
        (
            with(
                overhead(),
                "glow",
                with(driven_by(control("p", 1.0)), "transition", json!("pop")),
            ),
            "glow.transition",
            "\"pop\"",
        ),
        (with(overhead(), "kind", json!("cube")), "kind", "\"cube\""),
    ];
    for (layer, field, said) in cases {
        let warning = dropped(layer);
        assert_eq!(warning.field.as_deref(), Some(field), "{warning}");
        assert!(warning.message.contains(said), "{warning}");
    }
    assert!(dropped(json!("loose")).message.contains("\"loose\""));
}

#[test]
fn a_layer_that_failed_in_its_script_is_dropped_by_the_name_that_made_it() {
    let failed = json!({ "kind": "failed", "from": "downtown", "reason": "power is undefined" });
    let said = dropped(failed).to_string();
    for part in ["sky 'rooftop'", "'downtown'", "power is undefined"] {
        assert!(said.contains(part), "{said}");
    }
    let unnamed = json!({ "kind": "failed", "from": null, "reason": "boom" });
    let said = dropped(unnamed).to_string();
    assert!(said.contains("defineSkyLayer with no name"), "{said}");
}

#[test]
fn nested_lists_of_layers_give_the_same_sky_as_a_flat_one() {
    let layers = [
        overhead(),
        with(horizon(), "arc", json!(90)),
        horizon(),
        overhead(),
    ];
    let [a, b, c, d] = layers.clone();
    let flat = check(json!([sky("s", json!(layers))]));
    let nested = check(json!([sky("s", json!([[a, [[b]]], [], [[c, d]]]))]));
    assert_eq!(flat, nested);
    assert_eq!(flat.0[0].layers.len(), 4);
}

#[test]
fn emissive_reads_as_in_materials_toml_and_never_costs_the_layer() {
    for (value, read, said) in [
        (json!(-2), 0.0, "-2 is negative; reading 0"),
        (
            json!(1000),
            64.0,
            "1000 is above the ceiling 64; reading 64",
        ),
        (Value::Null, 1.0, "it is not a finite number; reading 1"),
        (
            json!("bright"),
            1.0,
            "\"bright\" is not a number; reading 1",
        ),
    ] {
        let layer = with(horizon(), "emissive", value);
        let (skies, warnings) = check(json!([sky("rooftop", json!([layer]))]));
        assert_eq!(skies[0].layers[0].descriptor.emissive, Some(read));
        let [warning] = warnings.as_slice() else {
            panic!("{warnings:?}");
        };
        assert_eq!(
            warning.to_string(),
            format!("sky 'rooftop', layer 1 (skies/city), `emissive`: {said}")
        );
    }
    assert_eq!(
        kept(with(horizon(), "emissive", json!(2.4))).emissive,
        Some(2.4)
    );
}

#[test]
fn a_short_blink_is_raised_and_a_control_out_of_range_clamped_each_with_a_warning() {
    let layer = with(overhead(), "glow", with(blink(), "seconds", json!(0.2)));
    let (skies, warnings) = check(json!([sky("s", json!([layer]))]));
    let HelperDescriptor::Blink(raised) = &skies[0].layers[0].descriptor.glow[0] else {
        panic!("a blink");
    };
    assert_eq!(raised.seconds, 0.5);
    assert_eq!(warnings.len(), 1);
    assert_eq!(warnings[0].layer.as_deref(), Some("layer 1 (skies/clouds)"));

    for (start, read) in [(json!(1.5), 1.0), (json!(-3), 0.0), (Value::Null, 1.0)] {
        let loose = with(control("dust", 0.0), "start", start);
        // Two layers share the control; it is warned about once.
        let layer = with(overhead(), "visible", driven_by(loose));
        let (skies, warnings) = check(json!([sky("s", json!([layer.clone(), layer]))]));
        let held = &skies[0].layers[0].descriptor.visible[0];
        assert_eq!(held.control().unwrap().start, read);
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(warnings[0].to_string().contains("sky control 'dust'"));
    }
}

#[test]
fn a_ring_that_would_drift_warns_and_one_that_would_not_is_quiet() {
    let ring = with(horizon(), "speed", json!(5));
    let (skies, warnings) = check(json!([sky("s", json!([ring.clone()]))]));
    assert_eq!(skies[0].layers.len(), 1, "it stays, standing still");
    assert_eq!(warnings.len(), 1);
    assert_eq!(warnings[0].field.as_deref(), Some("arc"));
    kept(with(ring, "arc", json!(180)));
    // The fixture's wind blows toward 90.
    let along = with(with(horizon(), "speed", json!(5)), "facing", json!(270));
    kept(along);
}

#[test]
fn a_field_no_build_knows_warns_and_is_ignored() {
    let glow = with(blink(), "colour", json!([1, 1, 1]));
    let layer = with(with(overhead(), "speeed", json!(3)), "glow", glow);
    let mut skies = sky("s", json!([layer]));
    skies["tint"] = json!(1);
    let (skies, warnings) = check(json!([skies]));
    assert_eq!(skies[0].layers.len(), 1);
    let named: Vec<_> = warnings
        .iter()
        .map(|w| w.field.as_deref().unwrap())
        .collect();
    assert_eq!(named, ["tint", "glow.colour", "speeed"]);
}

#[test]
fn a_fault_in_the_sky_itself_drops_the_sky_and_leaves_the_others() {
    for (field, to) in [
        ("zenith", json!([0, -1, 0])),
        ("horizon", json!([0, 1])),
        ("wind", Value::Null),
        ("moon.angles", json!([0, null, 0])),
        ("moon.color", json!([-1, 0, 0])),
        ("cityGlow.color", json!("orange")),
        ("cityGlow.strength", json!(-1)),
        (
            "cityGlow.strength",
            with(driven_number(), "from", json!(-0.5)),
        ),
        ("layers", json!(3)),
    ] {
        let broken = with(sky("broken", json!([])), field, to);
        let (skies, warnings) = check(json!([broken, sky("sound", json!([]))]));
        assert_eq!(skies.len(), 1, "{field}");
        assert_eq!(skies[0].descriptor.name, "sound");
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert_eq!(warnings[0].sky.as_deref(), Some("broken"));
        assert!(warnings[0].field.as_deref().unwrap().starts_with(field));
        assert!(warnings[0].message.ends_with(SKY_DROPPED));
    }
}

#[test]
fn only_the_skies_a_level_wears_are_read_and_the_first_of_two_names_stands() {
    let broken = with(sky("other", json!([])), "wind", json!("east"));
    let second = with(sky("rooftop", json!([])), "wind", json!(7));
    let document = document(json!([broken, sky("rooftop", json!([])), second]));
    let (skies, warnings) = document.check(|name| name == "rooftop");
    assert_eq!(skies.len(), 1);
    assert_eq!(skies[0].descriptor.wind, 90.0);
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].to_string().contains("two skies by this name"));
    assert!(document.lists("other") && !document.lists("rooftops"));
}

#[test]
fn a_document_of_another_version_or_shape_is_refused_whole() {
    for (text, said) in [
        ("{", "EOF"),
        ("[]", "missing"),
        (r#"{"version":2,"skies":[]}"#, "version is 2"),
        (r#"{"version":1}"#, "skies"),
    ] {
        let error = SkyDocument::from_json(text).unwrap_err();
        assert!(error.contains(said), "{text}: {error}");
    }
}

/// What the bake's cache follows, and what a script evaluator must write.
#[test]
fn a_checked_sky_writes_the_document_it_would_be_read_from() {
    let mut deck = with(overhead(), "speed", driven_number());
    deck["from"] = json!("cloudDeck");
    deck["emissive"] = json!(2.4);
    deck["glow"] = json!([streak(), blink()]);
    deck["visible"] = with(driven_by(control("clouds", 1.0)), "span", json!(4000));
    let mut city = with(horizon(), "distance", json!(240));
    city["from"] = Value::Null;
    let (first, warnings) = check(json!([sky("s", json!([deck, city]))]));
    assert_eq!(warnings, []);
    let mut written = serde_json::to_value(&first[0].descriptor).unwrap();
    let layers = first[0].layers.iter().map(|layer| &layer.descriptor);
    written["layers"] = layers.map(|layer| json!(layer)).collect();
    assert_eq!(written["layers"][0]["glow"][0]["bind"], "streak");
    assert_eq!(
        written["layers"][0]["visible"][0]["control"]["kind"],
        "skyControl"
    );
    let (again, warnings) = check(json!([written]));
    assert_eq!(warnings, []);
    assert_eq!(again, first);
}
