//! The embedded engine FGD, `base()` inheritance, many files read as one, and
//! the value check an edit runs on a declared key.
//!
//! See: context/lib/testing_guide.md

use super::merge::merge;
use super::reader::{Declared, read};
use super::{
    Class, ClassKind, Definitions, Fgd, KeyDecl, KeyType, ValueCheck, check_value, did_you_mean,
};

fn engine_class(name: &str) -> &'static Class {
    let engine: &'static Definitions = Box::leak(Box::new(Definitions::of(None)));
    let name: &'static str = Box::leak(name.into());
    engine
        .class(name, ClassKind::Point)
        .found
        .unwrap_or_else(|| panic!("the engine FGD declares `{name}`"))
}

fn engine_key(class: &str, key: &str) -> &'static KeyDecl {
    engine_class(class)
        .key(key)
        .unwrap_or_else(|| panic!("`{class}` declares `{key}`"))
}

/// The classes of `files` read as one, and what was left out: its file, its
/// line, why, the others left out with it, and the classes left on an earlier
/// declaration.
fn merged(files: &[&str]) -> (Fgd, Vec<String>) {
    let read: Vec<Vec<Declared>> = files
        .iter()
        .map(|text| read(text).expect("parses"))
        .collect();
    let files: Vec<&[Declared]> = read.iter().map(Vec::as_slice).collect();
    let (fgd, faults) = merge(&files);
    let says = |fault: super::merge::Fault| {
        format!(
            "{}:{} {} [{}] [{}]",
            fault.file,
            fault.line,
            fault.reason,
            fault.others.join(" "),
            fault.on_earlier.join(" ")
        )
    };
    (fgd, faults.into_iter().map(says).collect())
}

fn point<'f>(fgd: &'f Fgd, name: &str) -> &'f Class {
    fgd.class(name, ClassKind::Point)
        .unwrap_or_else(|| panic!("`{name}`"))
}

fn names(class: &Class) -> Vec<&str> {
    class.keys.iter().map(|key| key.name.as_str()).collect()
}

fn refusal(check: ValueCheck) -> String {
    match check {
        ValueCheck::Refuse(message) => message,
        other => panic!("expected a refusal, got {other:?}"),
    }
}

#[test]
fn engine_fgd_parses_with_light_keys_typed_and_defaulted() {
    let light = engine_class("light");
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
    let dynamic = engine_class("light_dynamic");
    assert!(dynamic.key("period_ms").is_none());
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

/// The engine spawns each of these with the placement's tags. One that does
/// not declare them has `check` say to remove a key that works.
#[test]
fn engine_fgd_declares_tags_on_every_class_the_engine_spawns_with_them() {
    for class in [
        "billboard_emitter",
        "prop_mesh",
        "projectile_trap",
        "entity_spawner",
        "ai_attack_pool",
        "player_spawn",
    ] {
        assert_eq!(engine_key(class, "_tags").ty, KeyType::String, "{class}");
    }
}

#[test]
fn engine_fgd_map_region_declares_name_and_locked_choices() {
    let region = engine_class("map_region");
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

#[test]
fn engine_fgd_class_reaches_label_only_through_map_label_base() {
    assert_eq!(engine_key("map_note", "label").ty, KeyType::String);
    assert_eq!(engine_key("light", "label").ty, KeyType::String);
    assert!(engine_class("worldspawn").key("label").is_none());
    // Base classes are folded into their users and not returned.
    let engine = Definitions::of(None);
    for base in ["MapLabel", "Light"] {
        assert!(engine.class(base, ClassKind::Point).found.is_none());
    }
}

#[test]
fn engine_fgd_reads_size_and_model() {
    let spawn = engine_class("player_spawn");
    assert_eq!(
        spawn.size,
        Some(([-16.0, -16.0, -24.0], [16.0, 16.0, 32.0]))
    );
    assert_eq!(spawn.model, None);
    let lamp = engine_class("fog_lamp");
    assert_eq!(
        lamp.model.as_deref(),
        Some(r#"{ "path": "models/editor/fog_lamp.obj", "scale": [radius, radius, radius] }"#)
    );
    assert_eq!(lamp.size, Some(([-8.0; 3], [8.0; 3])));
    assert_eq!(engine_class("fog_volume").size, None);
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
    let (fgd, left_out) = merged(&[NESTED]);
    assert_eq!(left_out, [""; 0]);
    let leaf = point(&fgd, "leaf");
    assert_eq!(names(leaf), ["a", "shared", "b", "c"]);
    let shared = leaf.key("shared").expect("shared");
    assert_eq!(shared.ty, KeyType::Integer);
    assert_eq!(shared.default.as_deref(), Some("5"));
    assert_eq!(leaf.key("c").expect("c").choices, ["on"]);
    assert!(fgd.class("Middle", ClassKind::Point).is_none());
    let slab = fgd.class("slab", ClassKind::Solid).expect("slab");
    assert_eq!(slab.kind, ClassKind::Solid);
    let flags = slab.key("spawnflags").expect("spawnflags");
    assert_eq!(flags.ty, KeyType::Flags);
    assert!(flags.choices.is_empty());
}

#[test]
fn fgd_size_and_model_inherit_from_the_first_base_declaring_them() {
    let (fgd, _) = merged(&[NESTED]);
    let leaf = point(&fgd, "leaf");
    assert_eq!(leaf.size, Some(([-4.0, -4.0, 0.0], [4.0, 4.0, 8.0])));
    assert_eq!(leaf.model.as_deref(), Some(r#"{ "path": "root.obj" }"#));
    let sized = point(&fgd, "sized");
    assert_eq!(sized.size, Some(([-2.0; 3], [2.0; 3])));
    assert_eq!(sized.model, None);
}

#[test]
fn a_box_reads_from_any_two_corners_or_its_lengths() {
    let (fgd, _) =
        merged(&["@PointClass size(8 8 0, -8 -8 32) = a []\n@PointClass size(16 32 8) = b []\n"]);
    assert_eq!(
        point(&fgd, "a").size,
        Some(([-8.0, -8.0, 0.0], [8.0, 8.0, 32.0]))
    );
    assert_eq!(
        point(&fgd, "b").size,
        Some(([-8.0, -16.0, -4.0], [8.0, 16.0, 4.0]))
    );
}

/// The engine's own file declares nothing twice: the merge would take the
/// second and say nothing.
#[test]
fn engine_fgd_declares_each_class_once() {
    let text = include_str!("../../../../../sdk/TrenchBroom/postretro.fgd");
    let mut names: Vec<String> = read(text)
        .expect("parses")
        .into_iter()
        .map(|class| class.name)
        .collect();
    let declared = names.len();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), declared);
}

/// As TrenchBroom's `inheritPropertyDefinitions`: a key the class lacks comes
/// from the first base that has it, and a second declaration in one class is
/// skipped.
#[test]
fn of_two_declarations_of_a_key_the_nearest_then_the_first_stands() {
    let (fgd, _) = merged(&["\
@BaseClass = One [ speed(integer) : \"Speed\" ]
@BaseClass = Two [ speed(string) : \"Speed\" ]
@PointClass base(One, Two) = both : \"Both\" []
@PointClass base(Two) = own : \"Own\" [ speed(float) : \"A\" speed(string) : \"B\" ]
"]);
    let speed = |class: &str| &point(&fgd, class).key("speed").expect("speed").ty;
    assert_eq!(speed("both"), &KeyType::Integer);
    assert_eq!(speed("own"), &KeyType::Float);
}

/// A later file's class stands, and a base it declares again reaches the
/// earlier file's classes.
#[test]
fn a_later_file_replaces_a_class_and_a_base_of_an_earlier_one() {
    let first = "@BaseClass = Lit [ light(integer) : \"Light\" ]\n\
                 @PointClass base(Lit) = lamp [ old(string) : \"Old\" ]\n\
                 @PointClass base(Lit) = torch []\n";
    let (fgd, left_out) = merged(&[
        first,
        "@PointClass = lamp [ first(string) : \"First\" ]\n",
        "@BaseClass = Lit [ glow(float) : \"Glow\" ]\n\
         @PointClass base(Lit) = lamp [ new(string) : \"New\" ]\n",
    ]);
    assert_eq!(left_out, [""; 0]);
    assert_eq!(names(point(&fgd, "lamp")), ["glow", "new"]);
    assert_eq!(names(point(&fgd, "torch")), ["glow"]);
}

/// A point and a brush class of one name both stand, each found by what the
/// entity is, and each the base of its own kind.
#[test]
fn a_point_and_a_brush_class_share_a_name() {
    let (fgd, left_out) = merged(&["\
@PointClass = door [ at(string) : \"At\" ]
@SolidClass = door [ around(string) : \"Around\" ]
@SolidClass base(door) = gate []
"]);
    assert_eq!(left_out, [""; 0]);
    assert_eq!(names(point(&fgd, "door")), ["at"]);
    let solid = |name| fgd.class(name, ClassKind::Solid).expect("a brush class");
    assert_eq!(names(solid("door")), ["around"]);
    assert_eq!(names(solid("gate")), ["around"]);
    // The one class of a name answers for either kind.
    assert_eq!(point(&fgd, "gate").kind, ClassKind::Solid);
}

#[test]
fn a_base_and_a_class_of_one_name_keep_the_first() {
    let base = "@BaseClass = Lit [ light(integer) : \"Light\" ]\n\
                @PointClass base(Lit) = lamp []\n";
    let (fgd, left_out) = merged(&[base, "\n@PointClass = Lit [ mine(string) : \"Mine\" ]\n"]);
    assert_eq!(names(point(&fgd, "lamp")), ["light"]);
    assert!(fgd.class("Lit", ClassKind::Point).is_none());
    assert_eq!(left_out.len(), 1);
    assert!(
        left_out[0].starts_with("1:2 `Lit` has the name of a base class"),
        "{left_out:?}"
    );
}

/// A declaration with no base to stand on goes, with those based on it, and
/// an earlier one of its name stands again.
#[test]
fn a_missing_base_or_a_cycle_leaves_out_that_declaration_alone() {
    let first = "@BaseClass = Lit [ light(integer) : \"Light\" ]\n\
                 @PointClass base(Lit) = lamp []\n";
    let (fgd, left_out) = merged(&[
        first,
        "@BaseClass base(Nowhere) = Lit []\n\
         @PointClass base(Lit) = torch []\n\
         @BaseClass base(Gone) = Mine []\n\
         @PointClass base(Mine) = sconce []\n\
         @BaseClass base(Unused) = Idle []\n",
        "@PointClass base(lamp) = lamp []\n",
    ]);
    assert_eq!(names(point(&fgd, "lamp")), ["light"]);
    assert_eq!(names(point(&fgd, "torch")), ["light"]);
    assert!(fgd.class("sconce", ClassKind::Point).is_none());
    assert_eq!(
        left_out,
        [
            "1:1 `Lit` is based on `Nowhere`, which no FGD the tool read declares [] [lamp torch]",
            "1:3 `Mine` is based on `Gone`, which no FGD the tool read declares [sconce] []",
            "2:1 `lamp` is based on itself [] []",
        ]
    );
}

/// One base missing is one fault, however many classes hang on it: at the
/// first of them, naming the rest.
#[test]
fn a_missing_base_is_one_fault() {
    let mut text = "@BaseClass base(Monster) = Flier []\n".to_string();
    for at in 0..3 {
        text += &format!("@PointClass base(Monster) = imp{at} []\n");
        text += &format!("@PointClass base(Flier) = bat{at} []\n");
    }
    let (fgd, left_out) = merged(&[&text]);
    assert!(fgd.classes.is_empty());
    assert_eq!(
        left_out,
        [
            "0:1 `Flier` is based on `Monster`, which no FGD the tool read declares \
          [imp0 imp1 imp2 bat0 bat1 bat2] []"
        ]
    );
}

/// The cost of a merge grows with the classes, not with the classes times
/// those left out: this many would not end otherwise.
#[test]
fn a_large_project_with_many_faults_merges() {
    let mut text = "@BaseClass = B0 [ k0(string) ]\n".to_string();
    for at in 1..100 {
        let base = at - 1;
        text += &format!("@BaseClass base(B{base}) = B{at} [ k{at}(string) ]\n");
    }
    for at in 0..2000 {
        text += &format!("@PointClass base(B99) = sound{at} []\n");
        text += &format!("@PointClass base(Gone{at}) = broken{at} []\n");
    }
    let (fgd, left_out) = merged(&[&text]);
    assert_eq!((fgd.classes.len(), left_out.len()), (2000, 2000));
    assert_eq!(point(&fgd, "sound7").keys.len(), 100);
}

/// What TrenchBroom's parser takes beyond the engine FGD's own forms: `@Main`,
/// strings joined by `+`, and `input` and `output` lines, which are no keys.
/// A key may still be named `input`.
#[test]
fn a_project_fgd_may_use_what_the_engines_does_not() {
    let (fgd, _) = merged(&["\
@Main = [ WorldSpawn = \"a ]\" ]
@PointClass studio(\"lamp.glb\") = lamp : \"A \" + \"lamp\"
[
    input TurnOn(void) : \"On\"
    output OnBroken(void)
    input(string) : \"In\" : \"a\"
        + \"b\"
]
"]);
    let lamp = point(&fgd, "lamp");
    assert_eq!(names(lamp), ["input"]);
    assert_eq!(
        lamp.key("input").expect("a key").default.as_deref(),
        Some("ab")
    );
    assert_eq!(lamp.model.as_deref(), Some("\"lamp.glb\""));
}

/// As TrenchBroom's tokenizers skip them, `//` starts a comment inside a
/// header's parentheses, but not inside a string there.
#[test]
fn a_comment_inside_a_header_is_no_part_of_it() {
    let (fgd, left_out) = merged(&["\
@BaseClass = Named [ name(string) ]
@BaseClass = Lit [ glow(float) ]
@PointClass base(
    Named, // its (name
    Lit
) size(-8 -8 -8, // low
    8 8 8) model({ \"path\": \"a//b.glb\" // was 6\" wide, a.mdl
}) = lamp []
"]);
    assert_eq!(left_out, [""; 0]);
    let lamp = point(&fgd, "lamp");
    assert_eq!(names(lamp), ["name", "glow"]);
    assert_eq!(lamp.size, Some(([-8.0; 3], [8.0; 3])));
    let model = lamp.model.as_deref().expect("a model");
    let words: Vec<&str> = model.split_whitespace().collect();
    assert_eq!(words, ["{", "\"path\":", "\"a//b.glb\"", "}"]);
}

/// A comment ends with its line, whichever way the file ends lines.
#[test]
fn every_line_ending_ends_a_comment_and_a_line() {
    for ending in ["\n", "\r\n", "\r"] {
        let text = ["// ours", "@PointClass = lamp []", "@Nope"].join(ending);
        let error = read(&text).expect_err("no such type");
        assert!(error.starts_with("line 3: "), "{ending:?}: {error}");
        let text = ["// ours", "@PointClass = lamp []"].join(ending);
        assert_eq!(read(&text).expect("parses").len(), 1, "{ending:?}");
    }
}

#[test]
fn a_fault_in_the_text_names_its_line() {
    for (text, says) in [
        (
            "\n@PointClass = lamp : \"Lamp\" [\n key(string : \"Key\"\n]",
            "line 3: expected `)`",
        ),
        (
            "@PointClass = lamp : \"Lamp [\n]\n",
            "line 1: unterminated string",
        ),
        ("\n@PointClass base(A = lamp []\n\n", "line 2: unclosed `(`"),
        ("// a\n@include \"more.fgd\"\n", "line 2: `@include`"),
        ("@PointClass size(1 2) = lamp []", "line 1: size(1 2)"),
    ] {
        let error = read(text).expect_err(text);
        assert!(error.starts_with(says), "{text}: {error}");
    }
    // TrenchBroom's strings hold a backslash as it stands.
    let (fgd, _) = merged(&["@PointClass = lamp : \"a\\\" [ at(string) : \"b\\\" ]"]);
    assert_eq!(names(point(&fgd, "lamp")), ["at"]);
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
        Definitions::of(None)
            .close_classes("ligth")
            .first()
            .map(String::as_str),
        Some("light")
    );
}

#[test]
fn close_keys_suggests_light_for_misspelt_key() {
    let light = engine_class("light");
    assert_eq!(
        light.close_keys("ligth").first().map(String::as_str),
        Some("light")
    );
}
