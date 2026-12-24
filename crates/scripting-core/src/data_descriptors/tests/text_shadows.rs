// Tests: the theme's text shadows and the `textShadow` prop, from the SDK
// factories and from raw data, identically in both runtimes.
// See: context/lib/ui.md §2

use super::super::*;
use super::common::*;
use crate::ui::descriptor::TextShadowValue;
use crate::ui::theme::ThemeDescriptor;
use log::Level;
use postretro_test_log_capture::LogCapture;
use serde_json::{Value, json};

/// What a mod's authored UI becomes: the SDK's own output, then what the
/// engine drains from it.
#[derive(Debug, PartialEq)]
struct Authored {
    sdk: Value,
    theme: Value,
    tree: String,
    template: String,
}

fn authored(
    sdk: Value,
    theme: ModThemeTokens,
    tree: AnchoredTree,
    template: PresentationTemplate,
) -> Authored {
    Authored {
        sdk,
        theme: serde_json::to_value(ThemeDescriptor::from(theme)).expect("theme serializes"),
        tree: serde_json::to_string(&tree).expect("tree serializes"),
        template: serde_json::to_string(&template).expect("template serializes"),
    }
}

/// Run a TypeScript SDK body that returns `{ theme, tree, template }`.
fn author_js(body: &str) -> Authored {
    let runtime = rquickjs::Runtime::new().unwrap();
    let context = rquickjs::Context::full(&runtime).unwrap();
    context.with(|ctx| {
        crate::quickjs::evaluate_prelude(&ctx).unwrap();
        let mod_data: Object = ctx.eval(format!("(() => {{ {body} }})()")).unwrap();
        authored(
            conv::js_to_json(&ctx, mod_data.clone().into_value()).unwrap(),
            drain_theme_js(&mod_data, "test").unwrap(),
            anchored_tree_from_js_value(&ctx, mod_data.get("tree").unwrap()).unwrap(),
            presentation_template_from_js(&ctx, mod_data.get("template").unwrap()).unwrap(),
        )
    })
}

fn author_lua(body: &str) -> Authored {
    let lua = crate::luau::build_lua_state(&[], None, Some(&std::env::temp_dir())).unwrap();
    let mod_data: Table = lua
        .load(format!("local UI = require(\"postretro/ui\") {body}"))
        .eval()
        .unwrap();
    authored(
        conv::lua_to_json(LuaValue::Table(mod_data.clone())).unwrap(),
        drain_theme_lua(&mod_data, "test").unwrap(),
        anchored_tree_from_lua_value(mod_data.get("tree").unwrap()).unwrap(),
        presentation_template_from_lua(mod_data.get("template").unwrap()).unwrap(),
    )
}

#[test]
fn a_theme_and_widgets_without_text_shadows_keep_their_old_data() {
    let js = author_js(
        r#"
        const theme = defineTheme({
            color: { panel: { default: [0.25, 0.5, 0.75, 1] } },
            font: { primary: "Inter" },
            fontWeight: { hud: { value: 600 } },
            spacing: { m: 8 },
        });
        const { color, font, fontWeight, spacing } = getDesignTokens(theme);
        return {
            theme,
            tree: Tree({ anchor: "center", offset: [0, 0] }, VStack({ gap: spacing.m, fill: color.panel.default }, [
                Text({ content: "Ammo", font: font.primary, fontWeight: fontWeight.hud.value }),
                Button({ id: "play", label: "Play", onPress: "start" }),
                Slider({ id: "volume", label: "Volume", bind: { slot: "audio.master" }, min: 0, max: 1, step: 0.5 }),
                Glyph({ command: "nav_confirm" }),
            ])),
            template: {
                id: "hit", lifetimeMs: 1, motion: { rise: 0, easing: "linear" },
                root: VStack({}, [Text({ content: "42" }), Glyph({ command: "assist" })]),
                fade: { startMs: 0 }, spawnScatter: { radius: 0 },
            },
        };
        "#,
    );
    let lua = author_lua(
        r#"
        local theme = UI.defineTheme({
            color = { panel = { default = { 0.25, 0.5, 0.75, 1 } } },
            font = { primary = "Inter" },
            fontWeight = { hud = { value = 600 } },
            spacing = { m = 8 },
        })
        local tokens = UI.getDesignTokens(theme)
        return {
            theme = theme,
            tree = UI.Tree({ anchor = "center", offset = { 0, 0 } }, UI.VStack({ gap = tokens.spacing.m, fill = tokens.color.panel.default }, {
                UI.Text({ content = "Ammo", font = tokens.font.primary, fontWeight = tokens.fontWeight.hud.value }),
                UI.Button({ id = "play", label = "Play", onPress = "start" }),
                UI.Slider({ id = "volume", label = "Volume", bind = { slot = "audio.master" }, min = 0, max = 1, step = 0.5 }),
                UI.Glyph({ command = "nav_confirm" }),
            })),
            template = {
                id = "hit", lifetimeMs = 1, motion = { rise = 0, easing = "linear" },
                root = UI.VStack({}, { UI.Text({ content = "42" }), UI.Glyph({ command = "assist" }) }),
                fade = { startMs = 0 }, spawnScatter = { radius = 0 },
            },
        }
        "#,
    );
    // Captured before text shadows existed.
    let before = Authored {
        sdk: json!({
            "theme": {
                "colors": { "panel.default": [0.25, 0.5, 0.75, 1] },
                "fonts": { "primary": "Inter" },
                "fontWeights": { "hud.value": 600 },
                "spacing": { "m": 8 },
            },
            "tree": {
                "anchor": "center",
                "offset": [0, 0],
                "root": {
                    "kind": "vstack", "gap": "m", "padding": 0, "align": "start", "fill": "panel.default",
                    "children": [
                        { "kind": "text", "content": "Ammo", "fontSize": 12, "color": [1, 1, 1, 1],
                          "font": "primary", "fontWeight": "hud.value" },
                        { "kind": "button", "id": "play", "label": "Play", "onPress": "start" },
                        { "kind": "slider", "id": "volume", "label": "Volume",
                          "bind": { "slot": "audio.master" }, "min": 0, "max": 1, "step": 0.5 },
                        { "kind": "glyph", "command": "nav_confirm" },
                    ],
                },
            },
            "template": {
                "id": "hit", "lifetimeMs": 1, "motion": { "rise": 0, "easing": "linear" },
                "root": {
                    "kind": "vstack", "gap": 0, "padding": 0, "align": "start",
                    "children": [
                        { "kind": "text", "content": "42", "fontSize": 12, "color": [1, 1, 1, 1] },
                        { "kind": "glyph", "command": "assist" },
                    ],
                },
                "fade": { "startMs": 0 }, "spawnScatter": { "radius": 0 },
            },
        }),
        theme: json!({
            "colors": { "panel.default": [0.25, 0.5, 0.75, 1.0] },
            "fonts": { "primary": "Inter" },
            "fontWeights": { "hud.value": 600 },
            "spacing": { "m": 8.0 },
        }),
        tree: r#"{"anchor":"center","offset":[0.0,0.0],"root":{"kind":"vstack","gap":"m","padding":0.0,"align":"start","fill":"panel.default","children":[{"kind":"text","content":"Ammo","fontSize":12.0,"color":[1.0,1.0,1.0,1.0],"font":"primary","fontWeight":"hud.value"},{"kind":"button","id":"play","label":"Play","onPress":"start"},{"kind":"slider","id":"volume","label":"Volume","bind":{"slot":"audio.master"},"min":0.0,"max":1.0,"step":0.5},{"kind":"glyph","command":"nav_confirm"}]}}"#.to_string(),
        template: r#"{"id":"hit","root":{"kind":"vstack","gap":0.0,"padding":0.0,"align":"start","children":[{"kind":"text","content":"42","fontSize":12.0,"color":[1.0,1.0,1.0,1.0]},{"kind":"glyph","command":"assist"}]},"lifetimeMs":1,"motion":{"rise":0.0,"easing":"linear"},"fade":{"startMs":0},"spawnScatter":{"radius":0.0}}"#.to_string(),
    };
    assert_eq!(js, before);
    assert_eq!(lua, before);
    let reread: AnchoredTree = serde_json::from_str(&before.tree).expect("a JSON tree loads");
    assert_eq!(serde_json::to_string(&reread).unwrap(), before.tree);
}

/// Spell a JavaScript value in Luau. Cases below keep to syntax this covers:
/// unquoted keys, and no colon, bracket or word it replaces inside a string.
fn luau(js: &str) -> String {
    js.replace(':', " =")
        .replace('[', "{")
        .replace(']', "}")
        .replace("NaN", "0 / 0")
        .replace("Infinity", "math.huge")
        .replace("undefined", "nil")
}

/// Every shadow literal that breaks a rule, with the field its error names.
/// Numbers past a limit are the next representable one.
const BAD_LITERALS: [(&str, &str); 29] = [
    ("{ outline: 1 }", "color"),
    ("{ color: undefined, blur: 1 }", "color"),
    ("{ color: [0, 0, 0] }", "color"),
    ("{ color: [0, 0, 0, 1, 1] }", "color"),
    ("{ color: [0, 0, 0, NaN] }", "color"),
    ("{ color: [0, 0, Infinity, 1] }", "color"),
    ("{ color: [0, 0, undefined, 1] }", "color"),
    ("{ color: [0, 0, 1e300, 1] }", "color"),
    ("{ color: true }", "color"),
    ("{ color: { color: [0, 0, 0, 1] } }", "color"),
    ("{ color: [0, 0, 0, 1], outline: -5e-324 }", "outline"),
    (
        "{ color: [0, 0, 0, 1], outline: 8.000000000000002 }",
        "outline",
    ),
    ("{ color: [0, 0, 0, 1], outline: NaN }", "outline"),
    ("{ color: [0, 0, 0, 1], outline: \"1\" }", "outline"),
    ("{ color: [0, 0, 0, 1], blur: -5e-324 }", "blur"),
    ("{ color: [0, 0, 0, 1], blur: 32.00000000000001 }", "blur"),
    ("{ color: [0, 0, 0, 1], blur: NaN }", "blur"),
    ("{ color: [0, 0, 0, 1], blur: Infinity }", "blur"),
    (
        "{ color: [0, 0, 0, 1], offset: [32.00000000000001, 0] }",
        "offset",
    ),
    (
        "{ color: [0, 0, 0, 1], offset: [0, -32.00000000000001] }",
        "offset",
    ),
    ("{ color: [0, 0, 0, 1], offset: [0, NaN] }", "offset"),
    ("{ color: [0, 0, 0, 1], offset: [-Infinity, 0] }", "offset"),
    ("{ color: [0, 0, 0, 1], offset: [0] }", "offset"),
    ("{ color: [0, 0, 0, 1], offset: [0, 0, 0] }", "offset"),
    ("{ color: [0, 0, 0, 1], offset: 2 }", "offset"),
    ("{ color: [0, 0, 0, 1], strength: -5e-324 }", "strength"),
    (
        "{ color: [0, 0, 0, 1], strength: 4.000000000000001 }",
        "strength",
    ),
    ("{ color: [0, 0, 0, 1], strength: NaN }", "strength"),
    ("{ color: [0, 0, 0, 1], outlin: 1 }", "outlin"),
];

/// One end of every limit, then the other.
const LOWEST: &str =
    "{ color: [0, 0, 0, 0], outline: 0, blur: 0, offset: [-32, -32], strength: 0 }";
const HIGHEST: &str =
    "{ color: [1, 1, 1, 1], outline: 8, blur: 32, offset: [32, 32], strength: 4 }";

fn lowest<C>(color: C) -> TextShadow<C> {
    TextShadow {
        color,
        outline: 0.0,
        blur: 0.0,
        offset: [-32.0, -32.0],
        strength: 0.0,
    }
}

fn highest<C>(color: C) -> TextShadow<C> {
    TextShadow {
        color,
        outline: 8.0,
        blur: 32.0,
        offset: [32.0, 32.0],
        strength: 4.0,
    }
}

/// A shadow that sets only its color.
fn color_only<C>(color: C) -> TextShadow<C> {
    TextShadow {
        color,
        outline: 0.0,
        blur: 0.0,
        offset: [0.0, 0.0],
        strength: 1.0,
    }
}

const BLACK: [f32; 4] = [0.0, 0.0, 0.0, 1.0];

// --- SDK --------------------------------------------------------------------

/// Run one SDK expression in both runtimes, after a theme that declares tokens
/// of three categories.
fn sdk_both(expression: &str, lua_expression: &str) -> [Result<Value, String>; 2] {
    [
        sdk_js(&format!(
            r#"const theme = defineTheme({{
                color: {{ ink: [0, 0, 0, 1] }},
                font: {{ primary: "Inter" }},
                textShadow: {{ hud: {{ alert: {{ color: [1, 0, 0, 1] }} }} }},
            }});
            const {{ color, font, textShadow }} = getDesignTokens(theme);
            return {expression};"#
        )),
        sdk_lua(&format!(
            r#"local theme = defineTheme({{
                color = {{ ink = {{ 0, 0, 0, 1 }} }},
                font = {{ primary = "Inter" }},
                textShadow = {{ hud = {{ alert = {{ color = {{ 1, 0, 0, 1 }} }} }} }},
            }})
            local tokens = getDesignTokens(theme)
            local color, font, textShadow = tokens.color, tokens.font, tokens.textShadow
            return {lua_expression}"#
        )),
    ]
}

fn sdk_theme(shadows: &str) -> [Result<Value, String>; 2] {
    sdk_both(
        &format!("defineTheme({{ textShadow: {shadows} }}).textShadows"),
        &format!(
            "(defineTheme({{ textShadow = {} }}) :: any).textShadows",
            luau(shadows)
        ),
    )
}

/// The four widgets that take a shadow, as SDK calls holding `shadow`.
fn sdk_widgets(shadow: &str) -> Vec<(&'static str, [Result<Value, String>; 2])> {
    [
        ("Text", r#"content: "x""#),
        ("Button", r#"id: "x", label: "x", onPress: "x""#),
        (
            "Slider",
            r#"id: "x", label: "x", bind: { slot: "x" }, min: 0, max: 1, step: 1"#,
        ),
        ("Glyph", r#"command: "nav_confirm""#),
    ]
    .into_iter()
    .map(|(factory, props)| {
        let call = format!("{factory}({{ {props}, textShadow: {shadow} }})");
        (factory, sdk_both(&call, &luau(&call)))
    })
    .collect()
}

#[test]
fn sdk_theme_flattens_nested_shadows_and_keeps_only_authored_fields() {
    for built in sdk_theme(&format!(
        "{{ default: {{ color: [0, 0, 0, 1] }}, hud: {{ low: {LOWEST}, deep: {{ high: {HIGHEST} }} }},
           none: {{ ever: {{ color: [0, 0, 0, 1], blur: undefined }} }} }}"
    )) {
        assert_eq!(
            built.expect("the theme builds"),
            json!({
                "default": { "color": [0, 0, 0, 1] },
                "hud.low": { "color": [0, 0, 0, 0], "outline": 0, "blur": 0, "offset": [-32, -32], "strength": 0 },
                "hud.deep.high": { "color": [1, 1, 1, 1], "outline": 8, "blur": 32, "offset": [32, 32], "strength": 4 },
                "none.ever": { "color": [0, 0, 0, 1] },
            })
        );
    }
}

#[test]
fn sdk_widgets_carry_a_token_name_a_literal_or_none() {
    for (shadow, wire) in [
        ("textShadow.hud.alert", json!("hud.alert")),
        (r#""none""#, json!("none")),
        (
            "{ color: color.ink, blur: 2 }",
            json!({ "color": "ink", "blur": 2 }),
        ),
        (
            LOWEST,
            json!({ "color": [0, 0, 0, 0], "outline": 0, "blur": 0, "offset": [-32, -32], "strength": 0 }),
        ),
        (
            HIGHEST,
            json!({ "color": [1, 1, 1, 1], "outline": 8, "blur": 32, "offset": [32, 32], "strength": 4 }),
        ),
    ] {
        for (factory, built) in sdk_widgets(shadow) {
            for widget in built {
                let widget = widget.expect("the widget builds");
                assert_eq!(widget["textShadow"], wire, "{factory}: {shadow}");
            }
        }
    }
    for (factory, built) in sdk_widgets("undefined") {
        for widget in built {
            let widget = widget.expect("the widget builds");
            assert_eq!(widget.get("textShadow"), None, "{factory}");
        }
    }
}

#[test]
fn sdk_refuses_every_bad_shadow_literal_naming_the_field() {
    for (literal, field) in BAD_LITERALS {
        for error in sdk_theme(&format!("{{ hud: {{ alert: {literal} }} }}")) {
            let error = error.expect_err(literal);
            // Without a color the object is a group, so no error can name a
            // field of the shadow it was meant to be.
            let is_group = literal.starts_with("{ outline") || literal.contains("color: undefined");
            let field = if is_group { "" } else { field };
            let named = format!("defineTheme: textShadow.hud.alert.{field}");
            assert!(error.contains(&named), "{literal}: {error}");
        }
        for (factory, built) in sdk_widgets(literal) {
            for error in built {
                let error = error.expect_err(literal);
                assert!(
                    error.contains(&format!("{factory}: `textShadow.{field}")),
                    "{literal}: {error}"
                );
            }
        }
    }
}

#[test]
fn sdk_theme_refuses_a_color_with_a_hole() {
    for error in sdk_both(
        "defineTheme({ textShadow: { default: { color: [0, , 0, 1] } } })",
        "defineTheme({ textShadow = { default = { color = { 0, nil, 0, 1 } } } } :: any)",
    ) {
        let error = error.expect_err("the color has three channels");
        assert!(
            error.contains("defineTheme: textShadow.default.color"),
            "{error}"
        );
    }
}

#[test]
fn sdk_colors_reach_the_largest_f32_and_no_further() {
    let max = f64::from(f32::MAX);
    // Narrowing this to an f32 would round it back down to the limit.
    let past = max.next_up();
    let shadow = |channel: f64| format!("{{ color: [{channel:e}, 0, 0, 1] }}");
    for built in sdk_theme(&format!("{{ default: {} }}", shadow(max))) {
        let theme = built.expect("the theme builds");
        assert_eq!(theme["default"]["color"][0], json!(max));
    }
    for error in sdk_theme(&format!("{{ default: {} }}", shadow(past))) {
        let error = error.expect_err("the channel is past the limit");
        assert!(error.contains("textShadow.default.color"), "{error}");
    }
    for (factory, built) in sdk_widgets(&shadow(max)) {
        for widget in built {
            let widget = widget.expect("the widget builds");
            assert_eq!(widget["textShadow"]["color"][0], json!(max), "{factory}");
        }
    }
    for (factory, built) in sdk_widgets(&shadow(past)) {
        for error in built {
            let error = error.expect_err("the channel is past the limit");
            assert!(error.contains("textShadow.color"), "{factory}: {error}");
        }
    }
}

#[test]
fn sdk_theme_refuses_names_that_would_hide_a_shadow() {
    for (shadows, named) in [
        // `color` as a token and as a group, at the top and nested.
        ("{ color: { color: [0, 0, 0, 1] } }", "textShadow.color"),
        (
            "{ color: { alert: { color: [0, 0, 0, 1] } } }",
            "textShadow.color",
        ),
        (
            "{ hud: { color: { color: [0, 0, 0, 1] } } }",
            "textShadow.hud.color",
        ),
        (
            "{ hud: { color: { alert: { color: [0, 0, 0, 1] } } } }",
            "textShadow.hud.color",
        ),
        ("{ none: { color: [0, 0, 0, 1] } }", "textShadow.none"),
        // A color, a number and a name where a shadow belongs.
        ("{ default: [0, 0, 0, 1] }", "textShadow.default"),
        ("{ default: 4 }", "textShadow.default"),
        (r#"{ default: "none" }"#, "textShadow.default"),
        (
            "{ default: { color: color.ink } }",
            "textShadow.default.color",
        ),
        (
            r#"{ default: { color: "ink" } }"#,
            "textShadow.default.color",
        ),
    ] {
        for error in sdk_theme(shadows) {
            let error = error.expect_err(shadows);
            assert!(
                error.contains("defineTheme: ") && error.contains(named),
                "{shadows}: {error}"
            );
        }
    }
    for error in sdk_both(
        "defineTheme({ textShadows: {} })",
        "defineTheme({ textShadows = {} } :: any)",
    ) {
        let error = error.expect_err("the plural key is refused");
        assert!(
            error.contains("defineTheme: `textShadows` is unsupported"),
            "{error}"
        );
    }
}

#[test]
fn sdk_widgets_refuse_what_is_neither_a_shadow_token_nor_a_shadow_nor_none() {
    for shadow in [
        "color.ink",
        "font.primary",
        "textShadow.hud",
        r#""hud.alert""#,
        r#""default""#,
        r#""""#,
        "4",
        "true",
        "[0, 0, 0, 1]",
        r#"{ __postretroToken: "textShadow", token: "hud.alert" }"#,
        "{ color: textShadow.hud.alert }",
        "{ color: font.primary }",
        r#"{ color: "ink" }"#,
    ] {
        for (factory, built) in sdk_widgets(shadow) {
            for error in built {
                let error = error.expect_err(shadow);
                assert!(
                    error.contains(&format!("{factory}: `textShadow")),
                    "{shadow}: {error}"
                );
            }
        }
    }
}

#[test]
fn an_undeclared_shadow_token_is_unknown_in_both_runtimes() {
    for error in sdk_both(
        "getDesignTokens(defineTheme({})).textShadow.default",
        "getDesignTokens(defineTheme({})).textShadow.default",
    ) {
        let error = error.expect_err("the theme declares no shadow");
        assert!(
            error.contains("unknown textShadow token `default`"),
            "{error}"
        );
    }
}

// --- Raw data ---------------------------------------------------------------

/// Drain `{ theme: { textShadows: … } }` in one runtime.
type DrainTheme = fn(&str) -> ModThemeTokens;

fn drain_js(shadows: &str) -> ModThemeTokens {
    let source = format!("({{ theme: {{ textShadows: {shadows}, spacing: {{ m: 8 }} }} }})");
    eval_js(&source, |_, value| {
        drain_theme_js(&Object::from_value(value).unwrap(), "test").unwrap()
    })
}

fn drain_lua(shadows: &str) -> ModThemeTokens {
    let source = format!(
        "return {{ theme = {{ textShadows = {}, spacing = {{ m = 8 }} }} }}",
        luau(shadows)
    );
    eval_lua(&source, |value| {
        drain_theme_lua(&lua_table(value, "manifest").unwrap(), "test").unwrap()
    })
}

const DRAINS: [(&str, DrainTheme); 2] = [("JS", drain_js), ("Luau", drain_lua)];

#[test]
fn a_bad_raw_theme_shadow_is_skipped_alone_and_named() {
    let bad: Vec<(String, &str, Option<&str>)> = BAD_LITERALS
        .iter()
        .enumerate()
        .map(|(index, (literal, field))| (format!("bad{index}"), *literal, Some(*field)))
        .chain([
            ("number".to_string(), "4", None),
            ("nothing".to_string(), r#""none""#, None),
            ("list".to_string(), "[0, 0, 0, 1]", None),
            ("tokened".to_string(), r#"{ color: "ink" }"#, Some("color")),
            ("none".to_string(), "{ color: [0, 0, 0, 1] }", None),
            ("color".to_string(), "{ color: [0, 0, 0, 1] }", None),
        ])
        .collect();
    let entries: String = bad
        .iter()
        .map(|(token, literal, _)| format!("{token}: {literal}, "))
        .collect();
    let shadows =
        format!("{{ {entries} low: {LOWEST}, high: {HIGHEST}, plain: {{ color: [0, 0, 0, 1] }} }}");
    for (runtime, drain) in DRAINS {
        let capture = LogCapture::start();
        let tokens = drain(&shadows);
        assert_eq!(
            tokens.text_shadows,
            HashMap::from([
                ("low".to_string(), lowest([0.0; 4])),
                ("high".to_string(), highest([1.0; 4])),
                ("plain".to_string(), color_only(BLACK)),
            ]),
            "{runtime}"
        );
        assert_eq!(tokens.spacing.get("m"), Some(&8.0), "{runtime}");
        assert_eq!(capture.records().len(), bad.len(), "{runtime}");
        for (token, literal, field) in &bad {
            let skipped = format!("theme `textShadows.{token}` is malformed and was skipped: ");
            capture.assert_logged_once(Level::Warn, &skipped);
            let Some(field) = field else { continue };
            let record = capture
                .records()
                .into_iter()
                .find(|record| record.message.contains(&skipped))
                .expect("just asserted");
            let reason = record.message.split(&skipped).nth(1).unwrap().to_string();
            assert!(reason.contains(field), "{runtime}: {literal}: {reason}");
        }
    }
}

#[test]
fn a_raw_theme_color_segment_is_skipped_at_any_depth() {
    let capture = LogCapture::start();
    let theme = r#"{ theme: { textShadows: {
        "hud.color": { color: [0, 0, 0, 1] },
        "color.hud": { color: [0, 0, 0, 1] },
        "hud.none": { color: [0, 0, 0, 1] },
    } } }"#;
    let tokens = eval_js(&format!("({theme})"), |_, value| {
        drain_theme_js(&Object::from_value(value).unwrap(), "test").unwrap()
    });
    assert_eq!(
        tokens.text_shadows,
        HashMap::from([("hud.none".to_string(), color_only(BLACK))])
    );
    assert_eq!(capture.records().len(), 2);
}

#[test]
fn a_raw_theme_whose_shadows_are_not_a_map_keeps_its_other_tokens() {
    for (runtime, drain) in DRAINS {
        let capture = LogCapture::start();
        let tokens = drain("4");
        assert!(tokens.text_shadows.is_empty(), "{runtime}");
        assert_eq!(tokens.spacing.get("m"), Some(&8.0), "{runtime}");
        capture.assert_logged_once(Level::Warn, "theme `textShadows` must be a map of shadows");
        capture.clear();
        assert!(drain("undefined").text_shadows.is_empty(), "{runtime}");
        capture.assert_nothing_above(Level::Info);
    }
}

#[test]
fn a_raw_theme_that_lists_its_shadows_registers_none_of_them() {
    for (runtime, drain) in DRAINS {
        let capture = LogCapture::start();
        let tokens = drain("[{ color: [0, 0, 0, 1] }]");
        assert_eq!(tokens.text_shadows, HashMap::new(), "{runtime}");
        assert_eq!(tokens.spacing.get("m"), Some(&8.0), "{runtime}");
        capture.assert_logged_once(Level::Warn, "theme `textShadows` must be a map");
    }
}

#[test]
fn a_raw_luau_shadow_without_a_string_key_is_skipped_alone() {
    let capture = LogCapture::start();
    let theme = r#"return { theme = { textShadows = {
        { color = { 0, 0, 0, 1 } },
        [2.5] = { color = { 0, 0, 0, 1 } },
        [true] = { color = { 0, 0, 0, 1 } },
        alert = { color = { 0, 0, 0, 1 } },
    } } }"#;
    let tokens = eval_lua(theme, |value| {
        drain_theme_lua(&lua_table(value, "manifest").unwrap(), "test").unwrap()
    });
    assert_eq!(
        tokens.text_shadows,
        HashMap::from([("alert".to_string(), color_only(BLACK))])
    );
    for key in ["1", "2.5", "a boolean"] {
        capture.assert_logged_once(Level::Warn, &format!("got the key {key};"));
    }
    assert_eq!(capture.records().len(), 3);
}

/// The four widgets as raw data holding `shadow`, in JavaScript syntax.
fn raw_widgets(shadow: &str) -> [String; 4] {
    [
        r#"kind: "text", content: "x", fontSize: 12, color: [1, 1, 1, 1]"#,
        r#"kind: "glyph", command: "nav_confirm""#,
        r#"kind: "button", id: "x", label: "x", onPress: "x""#,
        r#"kind: "slider", id: "x", label: "x", bind: { slot: "x" }, min: 0, max: 1, step: 1"#,
    ]
    .map(|fields| format!("{{ {fields}, textShadow: {shadow} }}"))
}

fn text_shadow_of(widget: Widget) -> Option<TextShadowValue> {
    match widget {
        Widget::Text(text) => text.text_shadow,
        Widget::Glyph(glyph) => glyph.text_shadow,
        Widget::Button(button) => button.text_shadow,
        Widget::Slider(slider) => slider.text_shadow,
        other => panic!("{other:?} takes no shadow"),
    }
}

/// JavaScript object syntax as JSON: the cases quote no keys.
fn json_text(js: &str) -> String {
    let mut out = String::new();
    let mut word = String::new();
    for c in js.chars() {
        if c.is_alphabetic() && !word.starts_with(|c: char| c.is_numeric()) || c.is_alphanumeric() {
            word.push(c);
            continue;
        }
        if c == ':' && !word.is_empty() {
            out.push_str(&format!("\"{word}\""));
        } else {
            out.push_str(&word);
        }
        word.clear();
        out.push(c);
    }
    out + &word
}

#[test]
fn raw_widget_shadows_read_alike_from_both_runtimes_and_json() {
    let token = |name: &str| Some(TextShadowValue::Token(name.to_string()));
    let literal = |shadow| Some(TextShadowValue::Literal(shadow));
    for (shadow, expected) in [
        ("null", None),
        (r#""none""#, Some(TextShadowValue::Off)),
        (r#""alert""#, token("alert")),
        (
            "{ color: [0, 0, 0, 1] }",
            literal(color_only(ColorValue::Literal(BLACK))),
        ),
        (
            r#"{ color: "ink", blur: null }"#,
            literal(color_only(ColorValue::Token("ink".to_string()))),
        ),
        (LOWEST, literal(lowest(ColorValue::Literal([0.0; 4])))),
        (HIGHEST, literal(highest(ColorValue::Literal([1.0; 4])))),
    ] {
        for widget in raw_widgets(shadow) {
            let from_js = eval_js(&format!("({widget})"), widget_from_js).expect("JS converts");
            let from_lua = eval_lua(
                &format!("return {}", luau(&widget).replace("null", "nil")),
                widget_from_lua,
            )
            .expect("Luau converts");
            let from_json: Widget =
                serde_json::from_str(&json_text(&widget)).expect("JSON converts");
            assert_eq!(from_js, from_lua, "{widget}");
            assert_eq!(from_js, from_json, "{widget}");
            let reread: Widget =
                serde_json::from_str(&serde_json::to_string(&from_js).unwrap()).unwrap();
            assert_eq!(reread, from_js, "{widget}");
            assert_eq!(text_shadow_of(from_js), expected, "{widget}");
        }
    }
}

#[test]
fn a_bad_raw_widget_shadow_rejects_its_tree_and_template_naming_the_field() {
    let bad = BAD_LITERALS.iter().copied().chain([
        ("4", "textShadow"),
        ("true", "textShadow"),
        ("[0, 0, 0, 1]", "textShadow"),
    ]);
    for (shadow, field) in bad {
        for (index, widget) in raw_widgets(shadow).into_iter().enumerate() {
            let tree = format!(r#"{{ anchor: "center", offset: [0, 0], root: {widget} }}"#);
            let mut errors = vec![
                eval_js(&format!("({tree})"), |ctx, value| {
                    anchored_tree_from_js_value(ctx, value).unwrap_err()
                })
                .to_string(),
                eval_lua(&format!("return {}", luau(&tree)), |value| {
                    anchored_tree_from_lua_value(value).unwrap_err()
                })
                .to_string(),
            ];
            // JSON spells neither, so no JSON tree can hold them.
            if !["NaN", "Infinity", "undefined"]
                .iter()
                .any(|word| shadow.contains(word))
            {
                errors.push(
                    serde_json::from_str::<AnchoredTree>(&json_text(&tree))
                        .unwrap_err()
                        .to_string(),
                );
            }
            // A template takes no button or slider at all.
            if index < 2 {
                let template = format!(
                    r#"{{ id: "t", lifetimeMs: 1, motion: {{ rise: 0, easing: "linear" }},
                          root: {{ kind: "vstack", gap: 0, padding: 0, align: "start", children: [{widget}] }},
                          fade: {{ startMs: 0 }}, spawnScatter: {{ radius: 0 }} }}"#
                );
                errors.push(
                    eval_js(&format!("({template})"), |ctx, value| {
                        presentation_template_from_js(ctx, value).unwrap_err()
                    })
                    .to_string(),
                );
                errors.push(
                    eval_lua(&format!("return {}", luau(&template)), |value| {
                        presentation_template_from_lua(value).unwrap_err()
                    })
                    .to_string(),
                );
            }
            for error in errors {
                assert!(
                    error.contains("textShadow") && error.contains(field),
                    "{widget}: {error}"
                );
            }
        }
    }
}

#[test]
fn presentation_widgets_refuse_an_empty_shadow_or_color_token() {
    for (shadow, named) in [
        (r#""""#, "textShadow token must be nonempty"),
        (
            r#"{ color: "" }"#,
            "textShadow.color token must be nonempty",
        ),
    ] {
        for widget in &raw_widgets(shadow)[..2] {
            let template = format!(
                r#"({{ id: "t", lifetimeMs: 1, motion: {{ rise: 0, easing: "linear" }}, root: {widget},
                       fade: {{ startMs: 0 }}, spawnScatter: {{ radius: 0 }} }})"#
            );
            let error = eval_js(&template, |ctx, value| {
                presentation_template_from_js(ctx, value).unwrap_err()
            })
            .to_string();
            assert!(error.contains(named), "{widget}: {error}");
        }
    }
}

// --- Docs -------------------------------------------------------------------

#[test]
fn the_reference_tells_authors_to_put_long_passages_on_a_filled_container() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../docs/scripting-reference.md"
    );
    let docs = std::fs::read_to_string(path).expect("the scripting reference reads");
    let (_, rest) = docs
        .split_once("\n### Text shadows")
        .expect("the reference has a text shadows section");
    let section = rest.split("\n## ").next().unwrap();
    let section = section.split("\n### ").next().unwrap();
    let advised = section.split("\n- ").any(|bullet| {
        let bullet = bullet.split_whitespace().collect::<Vec<_>>().join(" ");
        bullet.contains("long passages") && bullet.contains("filled container")
    });
    assert!(advised, "no advice on long passages in:{section}");
}
