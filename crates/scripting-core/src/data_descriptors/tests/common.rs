// Shared test helpers and fixtures.

use super::super::*;

pub fn eval_js<F, R>(src: &str, f: F) -> R
where
    F: for<'js> FnOnce(&Ctx<'js>, JsValue<'js>) -> R,
{
    let rt = rquickjs::Runtime::new().unwrap();
    let ctx = rquickjs::Context::full(&rt).unwrap();
    ctx.with(|jsctx| {
        let value: JsValue = jsctx.eval(src).unwrap();
        f(&jsctx, value)
    })
}

/// The globals the prelude installs before it loads the widget modules.
pub fn install_widget_sdk_globals(lua: &mlua::Lua) {
    let expression_refs: mlua::Table = lua
        .load(include_str!(
            "../../../../../sdk/lib/util/expression_refs.luau"
        ))
        .eval()
        .expect("expression_refs.luau must evaluate to a module table");
    lua.globals()
        .set("__postretroExpressionRefs", expression_refs)
        .expect("install the expression helper");

    const THEME_SRC: &str = include_str!("../../../../../sdk/lib/ui/theme.luau");
    let theme: mlua::Table = lua
        .load(THEME_SRC)
        .set_name("theme.luau")
        .eval()
        .expect("theme.luau must evaluate to a module table");
    for (exported, global) in [
        ("__unwrapThemeToken", "__postretroUnwrapThemeToken"),
        ("__readTextShadowProp", "__postretroReadTextShadowProp"),
    ] {
        let validator: mlua::Value = theme
            .get(exported)
            .expect("theme.luau must expose its internal validators");
        lua.globals()
            .set(global, validator)
            .expect("install temporary validator");
    }
}

/// Float equality within a relative tolerance (testing_guide §3).
pub fn assert_close(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() <= 1e-9 * expected.abs().max(1.0),
        "{actual} is not {expected}"
    );
}

pub fn eval_lua<F, R>(src: &str, f: F) -> R
where
    F: FnOnce(LuaValue) -> R,
{
    let lua = mlua::Lua::new();
    let value: LuaValue = lua.load(src).eval().unwrap();
    f(value)
}

/// Evaluate a function body against the TypeScript SDK prelude; `Err` carries
/// the thrown message.
pub fn sdk_js(body: &str) -> Result<serde_json::Value, String> {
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

/// The Luau twin of [`sdk_js`], with the same names in scope.
pub fn sdk_lua(body: &str) -> Result<serde_json::Value, String> {
    let lua = crate::luau::build_lua_state(&[], None, Some(&std::env::temp_dir())).unwrap();
    let source = format!(
        "local UI = require(\"postretro/ui\")
         local Text, Button, Slider, Glyph = UI.Text, UI.Button, UI.Slider, UI.Glyph
         local defineTheme, getDesignTokens = UI.defineTheme, UI.getDesignTokens
         {body}"
    );
    lua.load(source)
        .eval::<LuaValue>()
        .map(|value| conv::lua_to_json(value).expect("result converts"))
        .map_err(|error| error.to_string())
}

pub const JS_PLAYER_MOVEMENT: &str = r#"({
    canonicalName: "player",
    components: {
        movement: {
            capsule: { radius: 0.4, halfHeight: 0.8, eyeHeight: 0.5 },
            ground: { speed: { walk: 7.0, run: 11.0, crouch: 3.0 }, accel: 10.0, stepHeight: 0.3 },
            air: { forwardSteer: 0.0, accel: 0.7, maxControlSpeed: 0.5, bunnyHop: false, jumps: 0, jumpVelocity: 5.5, jumpCeiling: 0.0 },
            fall: { terminalVelocity: 40.0 }
        }
    }
})"#;

pub const UI_ALL_KINDS_JS: &str = r#"({
    anchor: "center",
    offset: [10.0, -20.0],
    root: {
        kind: "vstack", gap: 4.0, padding: 8.0, align: "start",
        children: [
            { kind: "text", content: "hello", fontSize: 18.0, color: [1.0, 1.0, 1.0, 1.0] },
            { kind: "panel", fill: [0.1, 0.2, 0.3, 1.0],
              border: { texture: "ui/frame", slice: [8.0, 8.0, 8.0, 8.0], tint: [1.0, 1.0, 1.0, 1.0] } },
            { kind: "hstack", gap: 2.0, padding: 0.0, align: "center",
              children: [
                  { kind: "image", asset: "ui/logo", decorative: true },
                  { kind: "spacer", flexGrow: 1.0 }
              ] },
            { kind: "grid", gap: 1.0, padding: 3.0, align: "stretch", cols: 2,
              children: [ { kind: "image", asset: "ui/icon", decorative: true } ] }
        ]
    }
})"#;

/// Expected wire form. Mirrors `descriptor::tests::ALL_KINDS_JSON` but the two
/// images carry `decorative: true` — the bridge enforces the M13 G2 image
/// name-XOR-decorative precondition, so a bare-asset image is no longer valid
/// authored input through the live path.
pub const UI_ALL_KINDS_WIRE: &str = r#"{"anchor":"center","offset":[10.0,-20.0],"root":{"kind":"vstack","gap":4.0,"padding":8.0,"align":"start","children":[{"kind":"text","content":"hello","fontSize":18.0,"color":[1.0,1.0,1.0,1.0]},{"kind":"panel","fill":[0.1,0.2,0.3,1.0],"border":{"texture":"ui/frame","slice":[8.0,8.0,8.0,8.0],"tint":[1.0,1.0,1.0,1.0]}},{"kind":"hstack","gap":2.0,"padding":0.0,"align":"center","children":[{"kind":"image","asset":"ui/logo","decorative":true},{"kind":"spacer","flexGrow":1.0}]},{"kind":"grid","gap":1.0,"padding":3.0,"align":"stretch","cols":2,"children":[{"kind":"image","asset":"ui/icon","decorative":true}]}]}}"#;
