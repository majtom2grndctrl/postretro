//! The embedded engine FGD, `base()` inheritance, and the value check an
//! edit runs on a declared key.
//!
//! See: context/lib/testing_guide.md

use super::fgd::{
    ClassKind, Fgd, KeyDecl, KeyType, ValueCheck, check_value, close_keys, did_you_mean, engine,
};

fn engine_key(class: &str, key: &str) -> &'static KeyDecl {
    engine()
        .class(class)
        .unwrap_or_else(|| panic!("the engine FGD declares `{class}`"))
        .key(key)
        .unwrap_or_else(|| panic!("`{class}` declares `{key}`"))
}

fn names(fgd: &Fgd, class: &str) -> Vec<String> {
    fgd.class(class)
        .unwrap_or_else(|| panic!("`{class}`"))
        .keys
        .iter()
        .map(|key| key.name.clone())
        .collect()
}

fn refusal(check: ValueCheck) -> String {
    match check {
        ValueCheck::Refuse(message) => message,
        other => panic!("expected a refusal, got {other:?}"),
    }
}

#[test]
fn engine_fgd_parses_with_light_keys_typed_and_defaulted() {
    let light = engine().class("light").expect("light");
    assert_eq!(light.kind, ClassKind::Point);
    let intensity = engine_key("light", "light");
    assert_eq!(intensity.ty, KeyType::Integer);
    assert_eq!(intensity.default.as_deref(), Some("300"));
    let color = engine_key("light", "_color");
    assert_eq!(color.ty, KeyType::Color255);
    assert_eq!(color.default.as_deref(), Some("255 255 255"));
    assert_eq!(engine_key("light", "_falloff_range").default, None);
    assert_eq!(
        engine_key("light", "origin").ty,
        KeyType::Other("origin".to_string())
    );
    assert_eq!(
        engine_key("light_spot", "angles").ty,
        KeyType::Other("angles".to_string())
    );
    assert_eq!(
        engine_key("worldspawn", "initialGravity")
            .default
            .as_deref(),
        Some("-20.32")
    );
    assert_eq!(engine_key("worldspawn", "ai_wake_lead").default, None);
}

#[test]
fn engine_fgd_types_period_ms_float_wherever_declared() {
    for class in ["light", "light_spot", "light_sun", "light_area"] {
        assert_eq!(engine_key(class, "period_ms").ty, KeyType::Float, "{class}");
    }
    // Dynamic lights bake nothing, so their base omits the curve keys.
    let dynamic = engine().class("light_dynamic").expect("light_dynamic");
    assert!(dynamic.key("period_ms").is_none());
}

#[test]
fn engine_fgd_map_region_declares_name_and_locked_choices() {
    let region = engine().class("map_region").expect("map_region");
    assert_eq!(region.kind, ClassKind::Solid);
    assert_eq!(engine_key("map_region", "name").ty, KeyType::String);
    let locked = engine_key("map_region", "locked");
    assert_eq!(locked.ty, KeyType::Choices);
    assert_eq!(locked.default.as_deref(), Some("0"));
    assert_eq!(locked.choices, ["0", "1"]);
}

#[test]
fn engine_fgd_choices_strip_quotes_from_values() {
    let shadow = engine_key("light", "_shadow_type");
    assert_eq!(shadow.choices, ["static_light_map", "sdf"]);
    assert_eq!(shadow.default.as_deref(), Some("static_light_map"));
}

// The values the compiler reads; any other fails the build, so the editor must
// offer these and a blank for both.
#[test]
fn engine_fgd_blocking_volume_offers_each_kind_and_a_blank_default() {
    let blocks = engine_key("blocking_volume", "blocks");
    assert_eq!(blocks.choices, ["", "players", "npcs"]);
    assert_eq!(blocks.default, None);
    assert_eq!(check_value(blocks, ""), ValueCheck::Fine);
    assert!(matches!(check_value(blocks, "player"), ValueCheck::Warn(_)));
}

#[test]
fn engine_fgd_class_reaches_label_only_through_map_label_base() {
    assert_eq!(engine_key("map_note", "label").ty, KeyType::String);
    assert_eq!(engine_key("light", "label").ty, KeyType::String);
    assert!(
        engine()
            .class("worldspawn")
            .expect("worldspawn")
            .key("label")
            .is_none()
    );
    // Base classes are folded into their users and not returned.
    assert!(engine().class("MapLabel").is_none());
    assert!(engine().class("Light").is_none());
}

#[test]
fn engine_fgd_reads_size_and_model() {
    let spawn = engine().class("player_spawn").expect("player_spawn");
    assert_eq!(
        spawn.size,
        Some(([-16.0, -16.0, -24.0], [16.0, 16.0, 32.0]))
    );
    assert_eq!(spawn.model, None);
    let lamp = engine().class("fog_lamp").expect("fog_lamp");
    assert_eq!(
        lamp.model.as_deref(),
        Some(r#"{ "path": "models/editor/fog_lamp.obj", "scale": [radius, radius, radius] }"#)
    );
    assert_eq!(lamp.size, Some(([-8.0; 3], [8.0; 3])));
    assert_eq!(engine().class("fog_volume").expect("fog_volume").size, None);
}

const NESTED: &str = r#"// Bases two deep, a key the class redeclares, and a second base.
@BaseClass = Root
[
    a(integer) : "A" : 1
    shared(string) : "Shared" : "x"
]
@BaseClass base(Root) size(-4 -4 0, 4 4 8) model({ "path": "root.obj" }) = Middle
[
    b(float) : "B"
]
@BaseClass size(-1 -1 -1, 1 1 1) = Other [ c(choices) : "C" = [ "on" : "On" ] ]
@PointClass base(Middle, Other)
    color(1 2 3)
    = leaf : "Leaf (point)"
[
    shared(integer) : "Over" : 5
]
@PointClass base(Other) size(-2 -2 -2, 2 2 2) = sized : "Sized" []
@SolidClass base(Root) = slab : "Slab" [ spawnflags(flags) = [ 1 : "First" : 0 ] ]
"#;

#[test]
fn fgd_inheritance_folds_nested_bases_and_own_keys_replace_in_place() {
    let fgd = Fgd::parse(NESTED).expect("parses");
    assert_eq!(names(&fgd, "leaf"), ["a", "shared", "b", "c"]);
    let leaf = fgd.class("leaf").expect("leaf");
    let shared = leaf.key("shared").expect("shared");
    assert_eq!(shared.ty, KeyType::Integer);
    assert_eq!(shared.default.as_deref(), Some("5"));
    assert_eq!(leaf.key("c").expect("c").choices, ["on"]);
    assert!(fgd.class("Middle").is_none());
    let slab = fgd.class("slab").expect("slab");
    assert_eq!(slab.kind, ClassKind::Solid);
    let flags = slab.key("spawnflags").expect("spawnflags");
    assert_eq!(flags.ty, KeyType::Flags);
    assert!(flags.choices.is_empty());
}

#[test]
fn fgd_size_and_model_inherit_from_the_first_base_declaring_them() {
    let fgd = Fgd::parse(NESTED).expect("parses");
    let leaf = fgd.class("leaf").expect("leaf");
    assert_eq!(leaf.size, Some(([-4.0, -4.0, 0.0], [4.0, 4.0, 8.0])));
    assert_eq!(leaf.model.as_deref(), Some(r#"{ "path": "root.obj" }"#));
    let sized = fgd.class("sized").expect("sized");
    assert_eq!(sized.size, Some(([-2.0; 3], [2.0; 3])));
    assert_eq!(sized.model, None);
}

#[test]
fn fgd_parse_refuses_undeclared_base_and_cycle() {
    let missing = Fgd::parse(r#"@PointClass base(Nowhere) = lamp : "Lamp" []"#)
        .expect_err("an undeclared base refuses");
    assert!(missing.contains("`Nowhere`"), "{missing}");
    let cycle = Fgd::parse(
        "@BaseClass base(B) = A []\n@BaseClass base(A) = B []\n@PointClass base(A) = p : \"P\" []\n",
    )
    .expect_err("a base cycle refuses");
    assert!(cycle.contains("inherits from itself"), "{cycle}");
}

#[test]
fn check_value_refuses_integer_outside_plain_form() {
    let light = engine_key("light", "light");
    for value in ["451.5", "bright", "+30", "3 0", "", "-"] {
        assert!(
            matches!(check_value(light, value), ValueCheck::Refuse(_)),
            "{value:?}"
        );
    }
    let fraction = refusal(check_value(light, "451.5"));
    assert!(fraction.contains("whole number"), "{fraction}");
    assert!(!fraction.contains("write"), "{fraction}");
    let zero_fraction = refusal(check_value(light, "30.0"));
    assert!(zero_fraction.ends_with("write 30"), "{zero_fraction}");
}

#[test]
fn check_value_writes_plain_integers() {
    let light = engine_key("light", "light");
    for value in ["-30", "300", "0"] {
        assert_eq!(check_value(light, value), ValueCheck::Fine, "{value:?}");
    }
}

#[test]
fn check_value_refuses_color255_outside_plain_form() {
    let color = engine_key("light", "_color");
    for value in [
        "256 0 0",
        "1.5 0 0",
        "255.0 0 0",
        "255 255",
        "-1 0 0",
        "a b c",
    ] {
        let message = refusal(check_value(color, value));
        assert!(
            message.contains("three whole numbers 0–255"),
            "{value:?}: {message}"
        );
    }
    assert!(refusal(check_value(color, "255.0 0 0")).ends_with("write 255 0 0"));
    assert_eq!(check_value(color, "255 200 160"), ValueCheck::Fine);
}

#[test]
fn check_value_warns_on_value_outside_choices() {
    let shadow = engine_key("light", "_shadow_type");
    assert!(matches!(check_value(shadow, "baked"), ValueCheck::Warn(_)));
    assert_eq!(check_value(shadow, "sdf"), ValueCheck::Fine);
    let locked = engine_key("map_region", "locked");
    assert!(matches!(check_value(locked, "2"), ValueCheck::Warn(_)));
}

#[test]
fn check_value_refuses_integer_wider_than_i32() {
    let light = engine_key("light", "light");
    assert_eq!(check_value(light, "2147483647"), ValueCheck::Fine);
    for value in ["3000000000", "-2147483649"] {
        let message = refusal(check_value(light, value));
        assert!(message.contains("whole number"), "{value:?}: {message}");
    }
}

#[test]
fn check_value_checks_float_keys() {
    let period = engine_key("light", "period_ms");
    for value in ["33.5", "-2", "0", ".5", " 7 "] {
        assert_eq!(check_value(period, value), ValueCheck::Fine, "{value:?}");
    }
    for value in ["bright", "nan", "inf", "-inf", "", "1.2.3", "1 2"] {
        let message = refusal(check_value(period, value));
        assert!(message.contains("takes a number"), "{value:?}: {message}");
    }
}

#[test]
fn did_you_mean_quotes_each_match() {
    assert_eq!(did_you_mean(&[]), None);
    assert_eq!(
        did_you_mean(&["a".to_string(), "b".to_string()]).as_deref(),
        Some("did you mean `a`, `b`")
    );
}

#[test]
fn check_value_leaves_string_values_unchecked() {
    assert_eq!(
        check_value(engine_key("light", "_light_size"), "bright"),
        ValueCheck::Fine
    );
}

#[test]
fn close_classes_suggests_light_for_misspelt_class() {
    assert_eq!(
        engine().close_classes("ligth").first().map(String::as_str),
        Some("light")
    );
}

#[test]
fn close_keys_suggests_light_for_misspelt_key() {
    let light = engine().class("light").expect("light");
    assert_eq!(
        close_keys(light, "ligth").first().map(String::as_str),
        Some("light")
    );
}
