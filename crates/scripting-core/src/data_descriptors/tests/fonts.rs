// Tests: font weight, style and font files, from the SDK factories and from raw
// data, identically in both runtimes.
// See: context/lib/ui.md §2, §5

use super::super::*;
use super::common::*;
use crate::ui::descriptor::FontWeightValue;
use log::Level;
use postretro_test_log_capture::LogCapture;
use serde_json::{Value, json};
use std::collections::BTreeMap;

fn weight(value: f64) -> FontWeight {
    FontWeight::try_from(value).expect("test weight is valid")
}

fn by_weight<const N: usize>(files: [(f64, &str); N]) -> FontFiles {
    FontFiles::ByWeight(
        files
            .into_iter()
            .map(|(value, path)| (weight(value), path.to_string()))
            .collect::<BTreeMap<_, _>>(),
    )
}

fn upright(normal: FontFiles) -> FontFamilyFiles {
    FontFamilyFiles {
        normal,
        italic: None,
    }
}

fn fonts_js(fonts: &str) -> HashMap<String, FontFamilyFiles> {
    eval_js(&format!("({{ fonts: {fonts} }})"), |_, value| {
        drain_fonts_js(&Object::from_value(value).unwrap(), "test")
            .expect("a malformed family must not abort the drain")
            .families
    })
}

fn fonts_lua(fonts: &str) -> HashMap<String, FontFamilyFiles> {
    eval_lua(&format!("return {{ fonts = {fonts} }}"), |value| {
        drain_fonts_lua(&lua_table(value, "manifest").unwrap(), "test")
            .expect("a malformed family must not abort the drain")
            .families
    })
}

#[test]
fn drain_fonts_reads_every_form_alike_in_both_runtimes() {
    let capture = LogCapture::start();
    let js = fonts_js(
        r#"{
            Grotesk: "fonts/grotesk-variable.ttf",
            Pixel: { 400: "fonts/pixel.ttf", 700: "fonts/pixel-bold.ttf" },
            Edges: { 1: "thin.ttf", 1000: "black.ttf" },
            Chronicle: {
                normal: { 400: "fonts/chronicle.ttf", 700: "fonts/chronicle-bold.ttf" },
                italic: { 400: "fonts/chronicle-italic.ttf" },
            },
            Mixed: { normal: "upright.ttf", italic: { 400: "slanted.ttf" } },
            Upright: { normal: "only.ttf", italic: undefined },
        }"#,
    );
    let lua = fonts_lua(
        r#"{
            Grotesk = "fonts/grotesk-variable.ttf",
            Pixel = { [400] = "fonts/pixel.ttf", ["700"] = "fonts/pixel-bold.ttf" },
            Edges = { [1] = "thin.ttf", [1000] = "black.ttf" },
            Chronicle = {
                normal = { [400] = "fonts/chronicle.ttf", [700] = "fonts/chronicle-bold.ttf" },
                italic = { [400] = "fonts/chronicle-italic.ttf" },
            },
            Mixed = { normal = "upright.ttf", italic = { [400] = "slanted.ttf" } },
            Upright = { normal = "only.ttf", italic = nil },
        }"#,
    );
    let expected = HashMap::from([
        (
            "Grotesk".to_string(),
            FontFamilyFiles::single("fonts/grotesk-variable.ttf"),
        ),
        (
            "Pixel".to_string(),
            upright(by_weight([
                (400.0, "fonts/pixel.ttf"),
                (700.0, "fonts/pixel-bold.ttf"),
            ])),
        ),
        (
            "Edges".to_string(),
            upright(by_weight([(1.0, "thin.ttf"), (1000.0, "black.ttf")])),
        ),
        (
            "Chronicle".to_string(),
            FontFamilyFiles {
                normal: by_weight([
                    (400.0, "fonts/chronicle.ttf"),
                    (700.0, "fonts/chronicle-bold.ttf"),
                ]),
                italic: Some(by_weight([(400.0, "fonts/chronicle-italic.ttf")])),
            },
        ),
        (
            "Mixed".to_string(),
            FontFamilyFiles {
                normal: FontFiles::Single("upright.ttf".to_string()),
                italic: Some(by_weight([(400.0, "slanted.ttf")])),
            },
        ),
        ("Upright".to_string(), FontFamilyFiles::single("only.ttf")),
    ]);
    assert_eq!(js, expected);
    assert_eq!(lua, expected);
    capture.assert_nothing_above(Level::Info);
}

#[test]
fn drain_fonts_skips_a_bad_key_alone_and_names_family_and_key() {
    for (runtime, drain, source) in [
        (
            "JS",
            fonts_js as fn(&str) -> HashMap<String, FontFamilyFiles>,
            r#"{
                Pixel: { 0: "a", 1001: "b", "550.5": "c", bold: "d", "0600": "e", 500: 5, 400: "keep.ttf" },
                Serif: {
                    normal: { 400: "upright.ttf", bold: "x" },
                    italic: { 400: "slanted.ttf", 0: "y" },
                    oblique: "z",
                },
            }"#,
        ),
        (
            "Luau",
            fonts_lua,
            r#"{
                Pixel = { [0] = "a", [1001] = "b", [550.5] = "c", bold = "d", ["0600"] = "e", [500] = 5, [400] = "keep.ttf" },
                Serif = {
                    normal = { [400] = "upright.ttf", bold = "x" },
                    italic = { [400] = "slanted.ttf", [0] = "y" },
                    oblique = "z",
                },
            }"#,
        ),
    ] {
        let capture = LogCapture::start();
        let families = drain(source);
        assert_eq!(
            families,
            HashMap::from([
                (
                    "Pixel".to_string(),
                    upright(by_weight([(400.0, "keep.ttf")]))
                ),
                (
                    "Serif".to_string(),
                    FontFamilyFiles {
                        normal: by_weight([(400.0, "upright.ttf")]),
                        italic: Some(by_weight([(400.0, "slanted.ttf")])),
                    },
                ),
            ]),
            "{runtime}"
        );
        for key in ["0", "1001", "550.5", "bold", "0600", "500"] {
            capture.assert_logged_once(Level::Warn, &format!("`fonts.Pixel` key `{key}`"));
        }
        for named in [
            "`fonts.Serif.normal` key `bold`",
            "`fonts.Serif.italic` key `0`",
            "`fonts.Serif` key `oblique`",
        ] {
            capture.assert_logged_once(Level::Warn, named);
        }
    }
}

#[test]
fn drain_fonts_skips_an_unusable_family_alone_with_its_reason() {
    for (runtime, drain, source) in [
        (
            "JS",
            fonts_js as fn(&str) -> HashMap<String, FontFamilyFiles>,
            r#"{
                Empty: {},
                NoKey: { bold: "a", 0: "b" },
                NoNormal: { italic: "a" },
                Mixed: { normal: "a", 700: "b" },
                BadNormal: { normal: { bold: "a" }, italic: "b" },
                Number: 5,
                BadItalic: { normal: "keep.ttf", italic: { bold: "a" } },
                Good: "good.ttf",
            }"#,
        ),
        (
            "Luau",
            fonts_lua,
            r#"{
                Empty = {},
                NoKey = { bold = "a", [0] = "b" },
                NoNormal = { italic = "a" },
                Mixed = { normal = "a", [700] = "b" },
                BadNormal = { normal = { bold = "a" }, italic = "b" },
                Number = 5,
                BadItalic = { normal = "keep.ttf", italic = { bold = "a" } },
                Good = "good.ttf",
            }"#,
        ),
    ] {
        let capture = LogCapture::start();
        let families = drain(source);
        assert_eq!(
            families,
            HashMap::from([
                ("BadItalic".to_string(), FontFamilyFiles::single("keep.ttf")),
                ("Good".to_string(), FontFamilyFiles::single("good.ttf")),
            ]),
            "{runtime}"
        );
        for reason in [
            "`fonts.Empty` has no usable key; skipping the family",
            "`fonts.NoKey` has no usable key; skipping the family",
            "`fonts.NoNormal` declares `italic` without `normal`; skipping the family",
            "`fonts.Mixed` mixes style keys with weight keys; skipping the family",
            "`fonts.BadNormal` has no usable `normal` files; skipping the family",
            "`fonts.Number` must be a path or a map of paths, got 5; skipping the family",
            "`fonts.BadItalic` has no usable `italic` files; keeping the family upright-only",
        ] {
            capture.assert_logged_once(Level::Warn, reason);
        }
        capture.assert_not_logged(Level::Warn, "fonts.Good");
    }
}

#[test]
fn drain_fonts_ignores_a_field_that_is_not_a_map() {
    let capture = LogCapture::start();
    assert!(fonts_js("[\"a.ttf\"]").is_empty());
    assert!(fonts_lua("5").is_empty());
    assert_eq!(capture.records().len(), 2);
    capture.assert_logged(Level::Warn, "`fonts` must be a map from family to files");
    capture.clear();
    assert!(fonts_js("undefined").is_empty());
    assert!(fonts_lua("nil").is_empty());
    capture.assert_nothing_above(Level::Info);
}

#[test]
fn luau_font_drain_keeps_the_number_key_of_a_weight_spelled_twice() {
    let capture = LogCapture::start();
    let families = fonts_lua(r#"{ Pixel = { ["400"] = "string.ttf", [400] = "number.ttf" } }"#);
    assert_eq!(
        families["Pixel"],
        upright(by_weight([(400.0, "number.ttf")]))
    );
    capture.assert_logged_once(Level::Warn, "`fonts.Pixel` key `400` repeats a weight");
}

#[test]
fn luau_font_drain_ends_on_a_table_that_contains_itself() {
    let families = eval_lua(
        r#"
            local loop = {}
            loop.normal = loop
            return { fonts = { Loop = loop, Good = "good.ttf" } }
        "#,
        |value| {
            drain_fonts_lua(&lua_table(value, "manifest").unwrap(), "test")
                .unwrap()
                .families
        },
    );
    assert_eq!(
        families,
        HashMap::from([("Good".to_string(), FontFamilyFiles::single("good.ttf"))])
    );
}

#[test]
fn drain_theme_skips_a_bad_font_weight_token_alone_in_both_runtimes() {
    let theme_js = |weights: &str| {
        eval_js(
            &format!("({{ theme: {{ fontWeights: {weights}, spacing: {{ m: 8 }} }} }})"),
            |_, value| drain_theme_js(&Object::from_value(value).unwrap(), "test").unwrap(),
        )
    };
    let theme_lua = |weights: &str| {
        eval_lua(
            &format!("return {{ theme = {{ fontWeights = {weights}, spacing = {{ m = 8 }} }} }}"),
            |value| drain_theme_lua(&lua_table(value, "manifest").unwrap(), "test").unwrap(),
        )
    };

    let capture = LogCapture::start();
    let js = theme_js(
        r#"{ zero: 0, over: 1001, half: 550.5, nan: NaN, yes: true, word: "700",
             thin: 1, black: 1000, "hud.value": 600 }"#,
    );
    let expect_bad_tokens_named = || {
        for token in ["zero", "over", "half", "nan", "yes", "word"] {
            capture.assert_logged_once(
                Level::Warn,
                &format!("theme `fontWeights.{token}` is malformed and was skipped"),
            );
        }
        assert_eq!(capture.records().len(), 6);
    };
    expect_bad_tokens_named();
    capture.clear();
    let lua = theme_lua(
        r#"{ zero = 0, over = 1001, half = 550.5, nan = 0 / 0, yes = true, word = "700",
             thin = 1, black = 1000, ["hud.value"] = 600 }"#,
    );
    expect_bad_tokens_named();

    assert_eq!(js, lua);
    assert_eq!(
        js.font_weights,
        HashMap::from([
            ("thin".to_string(), weight(1.0)),
            ("black".to_string(), weight(1000.0)),
            ("hud.value".to_string(), weight(600.0)),
        ])
    );
    assert_eq!(js.spacing.get("m"), Some(&8.0));

    capture.clear();
    for tokens in [theme_js("5"), theme_lua("5")] {
        assert!(tokens.font_weights.is_empty());
        assert_eq!(tokens.spacing.get("m"), Some(&8.0));
    }
    assert_eq!(capture.records().len(), 2);
    capture.assert_logged(Level::Warn, "theme `fontWeights` must be a map of numbers");
}

fn raw_text_js(extra: &str) -> Result<TextWidget, DescriptorError> {
    let source = format!(
        r#"({{ kind: "text", content: "x", fontSize: 12, color: [1, 1, 1, 1], {extra} }})"#
    );
    eval_js(&source, widget_from_js).map(expect_text)
}

fn raw_text_lua(extra: &str) -> Result<TextWidget, DescriptorError> {
    let source = format!(
        r#"return {{ kind = "text", content = "x", fontSize = 12, color = {{1, 1, 1, 1}}, {extra} }}"#
    );
    eval_lua(&source, widget_from_lua).map(expect_text)
}

fn expect_text(widget: Widget) -> TextWidget {
    match widget {
        Widget::Text(text) => text,
        other => panic!("expected a text widget, got {other:?}"),
    }
}

#[test]
fn raw_text_font_weight_and_style_convert_alike_in_both_runtimes() {
    let read = |js: &str, lua: &str| {
        let from_js = raw_text_js(js).expect("JS text converts");
        let from_lua = raw_text_lua(lua).expect("Luau text converts");
        assert_eq!(from_js, from_lua);
        (from_js.font_weight, from_js.font_style)
    };
    let literal = |value| Some(FontWeightValue::Literal(weight(value)));
    assert_eq!(read("", ""), (None, None));
    assert_eq!(
        read("fontWeight: 1", "fontWeight = 1"),
        (literal(1.0), None)
    );
    assert_eq!(
        read(
            r#"fontWeight: 1000, fontStyle: "normal""#,
            r#"fontWeight = 1000, fontStyle = "normal""#
        ),
        (literal(1000.0), Some(FontStyle::Normal))
    );
    assert_eq!(
        read(
            r#"fontWeight: "hud.value", fontStyle: "italic""#,
            r#"fontWeight = "hud.value", fontStyle = "italic""#
        ),
        (
            Some(FontWeightValue::Token("hud.value".to_string())),
            Some(FontStyle::Italic)
        )
    );
}

#[test]
fn a_bad_raw_font_weight_or_style_rejects_its_tree_and_template_naming_the_field() {
    for (js, lua, field) in [
        ("fontWeight: 0", "fontWeight = 0", "`fontWeight`"),
        ("fontWeight: 1001", "fontWeight = 1001", "`fontWeight`"),
        ("fontWeight: 550.5", "fontWeight = 550.5", "`fontWeight`"),
        ("fontWeight: NaN", "fontWeight = 0 / 0", "`fontWeight`"),
        ("fontWeight: true", "fontWeight = true", "`fontWeight`"),
        (
            r#"fontStyle: "oblique""#,
            r#"fontStyle = "oblique""#,
            "`fontStyle`",
        ),
        ("fontStyle: 1", "fontStyle = 1", "`fontStyle`"),
    ] {
        let text_js =
            format!(r#"{{ kind: "text", content: "x", fontSize: 12, color: [1, 1, 1, 1], {js} }}"#);
        let text_lua = format!(
            r#"{{ kind = "text", content = "x", fontSize = 12, color = {{1, 1, 1, 1}}, {lua} }}"#
        );
        let errors = [
            eval_js(
                &format!(r#"({{ anchor: "center", offset: [0, 0], root: {text_js} }})"#),
                |ctx, value| anchored_tree_from_js_value(ctx, value).unwrap_err(),
            ),
            eval_lua(
                &format!(r#"return {{ anchor = "center", offset = {{0, 0}}, root = {text_lua} }}"#),
                |value| anchored_tree_from_lua_value(value).unwrap_err(),
            ),
            eval_js(
                &format!(
                    r#"({{ id: "t", lifetimeMs: 1, root: {text_js}, motion: {{ rise: 0, easing: "linear" }},
                           fade: {{ startMs: 0 }}, spawnScatter: {{ radius: 0 }} }})"#
                ),
                |ctx, value| presentation_template_from_js(ctx, value).unwrap_err(),
            ),
            eval_lua(
                &format!(
                    r#"return {{ id = "t", lifetimeMs = 1, root = {text_lua}, motion = {{ rise = 0, easing = "linear" }},
                                 fade = {{ startMs = 0 }}, spawnScatter = {{ radius = 0 }} }}"#
                ),
                |value| presentation_template_from_lua(value).unwrap_err(),
            ),
        ];
        for error in errors {
            assert!(error.to_string().contains(field), "{js}: {error}");
        }
    }
}

#[test]
fn presentation_text_keeps_its_font_weight_and_rejects_an_empty_token() {
    let template = |font_weight: &str| {
        eval_js(
            &format!(
                r#"({{ id: "t", lifetimeMs: 1, motion: {{ rise: 0, easing: "linear" }},
                       root: {{ kind: "text", content: "x", fontSize: 12, color: [1, 1, 1, 1],
                                fontWeight: {font_weight}, fontStyle: "italic" }},
                       fade: {{ startMs: 0 }}, spawnScatter: {{ radius: 0 }} }})"#
            ),
            presentation_template_from_js,
        )
    };
    let text = expect_text(template("650").expect("a literal weight is valid").root);
    assert_eq!(
        text.font_weight,
        Some(FontWeightValue::Literal(weight(650.0)))
    );
    assert_eq!(text.font_style, Some(FontStyle::Italic));
    let error = template("\"\"").unwrap_err();
    assert!(
        error
            .to_string()
            .contains(".fontWeight token must be nonempty"),
        "{error}"
    );
}

// --- SDK twins --------------------------------------------------------------

/// Evaluate a function body against the TypeScript SDK prelude; `Err` carries
/// the thrown message.
fn sdk_js(body: &str) -> Result<Value, String> {
    let runtime = rquickjs::Runtime::new().unwrap();
    let context = rquickjs::Context::full(&runtime).unwrap();
    context.with(|ctx| {
        crate::quickjs::evaluate_prelude(&ctx).unwrap();
        match ctx.eval::<JsValue, _>(format!("(() => {{ {body} }})()")) {
            Ok(value) => Ok(conv::js_to_json(&ctx, value).expect("result converts")),
            Err(_) => Err(ctx
                .catch()
                .as_object()
                .and_then(|error| error.get::<_, String>("message").ok())
                .expect("the SDK throws an Error")),
        }
    })
}

fn sdk_lua(body: &str) -> Result<Value, String> {
    let lua = crate::luau::build_lua_state(&[], None, Some(&std::env::temp_dir())).unwrap();
    let source = format!(
        "local UI = require(\"postretro/ui\")
         local Text, defineTheme, getDesignTokens = UI.Text, UI.defineTheme, UI.getDesignTokens
         {body}"
    );
    lua.load(source)
        .eval::<LuaValue>()
        .map(|value| conv::lua_to_json(value).expect("result converts"))
        .map_err(|error| error.to_string())
}

const THEME_JS: &str = r#"
    const theme = defineTheme({
        font: { primary: "Inter" },
        fontWeight: { regular: 400, strong: 700, hud: { value: 600 }, thin: 1, black: 1000 },
    });
    const { font, fontWeight } = getDesignTokens(theme);
"#;
const THEME_LUA: &str = r#"
    local theme = defineTheme({
        font = { primary = "Inter" },
        fontWeight = { regular = 400, strong = 700, hud = { value = 600 }, thin = 1, black = 1000 },
    })
    local tokens = getDesignTokens(theme)
    local font, fontWeight = tokens.font, tokens.fontWeight
"#;

#[test]
fn sdk_font_weight_tokens_flatten_and_reach_text_descriptors_in_both_runtimes() {
    let js = sdk_js(&format!(
        r#"{THEME_JS} return {{ weights: theme.fontWeights, texts: [
            Text({{ content: "a", fontWeight: fontWeight.strong }}),
            Text({{ content: "b", fontWeight: fontWeight.hud.value, fontStyle: "italic" }}),
            Text({{ content: "c", fontWeight: 1, fontStyle: "normal" }}),
            Text({{ content: "d", fontWeight: 1000 }}),
        ].map(({{ fontWeight, fontStyle }}) => [fontWeight, fontStyle ?? "absent"]) }};"#
    ))
    .expect("valid weights and styles build");
    let lua = sdk_lua(&format!(
        r#"{THEME_LUA}
        local texts = {{}}
        for index, text in ipairs({{
            Text({{ content = "a", fontWeight = fontWeight.strong }}),
            Text({{ content = "b", fontWeight = fontWeight.hud.value, fontStyle = "italic" }}),
            Text({{ content = "c", fontWeight = 1, fontStyle = "normal" }}),
            Text({{ content = "d", fontWeight = 1000 }}),
        }}) do
            texts[index] = {{ text.fontWeight, text.fontStyle or "absent" }}
        end
        return {{ weights = (theme :: any).fontWeights, texts = texts }}"#
    ))
    .expect("valid weights and styles build");
    assert_eq!(js, lua);
    assert_eq!(
        js,
        json!({
            "weights": { "regular": 400, "strong": 700, "hud.value": 600, "thin": 1, "black": 1000 },
            "texts": [["strong", "absent"], ["hud.value", "italic"], [1, "normal"], [1000, "absent"]],
        })
    );
}

#[test]
fn sdk_theme_and_text_without_weight_or_style_keep_their_wire_data() {
    let js = sdk_js(
        r#"return { theme: defineTheme({ font: { primary: "Inter" }, spacing: { m: 8 } }), text: Text({ content: "Ammo" }) };"#,
    )
    .unwrap();
    let lua = sdk_lua(
        r#"return { theme = defineTheme({ font = { primary = "Inter" }, spacing = { m = 8 } }), text = Text({ content = "Ammo" }) }"#,
    )
    .unwrap();
    for built in [&js, &lua] {
        let keys = |value: &Value| {
            let mut keys: Vec<String> = value.as_object().unwrap().keys().cloned().collect();
            keys.sort();
            keys
        };
        assert_eq!(keys(&built["theme"]), ["colors", "fonts", "spacing"]);
        assert_eq!(
            keys(&built["text"]),
            ["color", "content", "fontSize", "kind"]
        );
    }
}

#[test]
fn an_absent_font_weight_group_still_rejects_unknown_tokens_in_both_runtimes() {
    let js = sdk_js(
        r#"return getDesignTokens(defineTheme({ font: { primary: "Inter" } })).fontWeight.strong;"#,
    );
    let lua = sdk_lua(
        r#"return getDesignTokens(defineTheme({ font = { primary = "Inter" } })).fontWeight.strong"#,
    );
    for error in [js.unwrap_err(), lua.unwrap_err()] {
        assert!(
            error.contains("unknown fontWeight token `strong`"),
            "{error}"
        );
    }
}

#[test]
fn sdk_theme_rejects_a_bad_weight_naming_the_token_and_the_flat_plural_key() {
    for (js, lua) in [
        ("0", "0"),
        ("1001", "1001"),
        ("550.5", "550.5"),
        ("NaN", "0 / 0"),
        ("true", "true"),
        (r#""700""#, r#""700""#),
    ] {
        for error in [
            sdk_js(&format!(
                "return defineTheme({{ fontWeight: {{ hud: {{ value: {js} }} }} }});"
            ))
            .unwrap_err(),
            sdk_lua(&format!(
                "return defineTheme({{ fontWeight = {{ hud = {{ value = {lua} }} }} }})"
            ))
            .unwrap_err(),
        ] {
            assert!(
                error.contains("defineTheme") && error.contains("fontWeight.hud.value"),
                "{js}: {error}"
            );
        }
    }
    for error in [
        sdk_js("return defineTheme({ fontWeights: { strong: 700 } });").unwrap_err(),
        sdk_lua("return defineTheme({ fontWeights = { strong = 700 } } :: any)").unwrap_err(),
    ] {
        assert!(
            error.contains("defineTheme: `fontWeights` is unsupported"),
            "{error}"
        );
    }
}

#[test]
fn sdk_text_rejects_a_bad_weight_style_or_token_category_naming_the_field() {
    for (field, js, lua) in [
        ("fontWeight", "font.primary", "font.primary"),
        ("font", "fontWeight.strong", "fontWeight.strong"),
        ("fontWeight", r#""strong""#, r#""strong""#),
        ("fontStyle", r#""oblique""#, r#""oblique""#),
        ("fontWeight", "0", "0"),
        ("fontWeight", "1001", "1001"),
        ("fontWeight", "550.5", "550.5"),
        ("fontWeight", "NaN", "0 / 0"),
        ("fontWeight", "true", "true"),
    ] {
        for error in [
            sdk_js(&format!(
                r#"{THEME_JS} return Text({{ content: "x", {field}: {js} }});"#
            ))
            .unwrap_err(),
            sdk_lua(&format!(
                r#"{THEME_LUA} return Text({{ content = "x", {field} = {lua} }})"#
            ))
            .unwrap_err(),
        ] {
            assert!(
                error.contains(&format!("Text: `{field}` must be")),
                "{field}: {js}: {error}"
            );
        }
    }
}
