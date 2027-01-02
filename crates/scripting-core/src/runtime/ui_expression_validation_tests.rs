//! Widget expressions from both authoring languages through mod init: what fails
//! a tree's load, and what a loaded one reads each frame.
//! See: context/lib/ui.md §3

use std::collections::HashMap;

use log::Level;
use postretro_entities::{ScriptCtx, SlotValue};
use postretro_test_log_capture::LogCapture;

use super::mod_root_test_fixtures::{ModRoot, reload, runtime};
use crate::data_descriptors::{RegisteredUiTree, Widget};
use crate::ui::descriptor::{BarMax, Disabled, UiExpression};
use crate::ui::expressions::{UiExpressionEvaluator, retain_trees_with_bound_expressions};

const TYPESCRIPT: &str = r#"
import { defineMod, defineStore, read, runtime } from "postretro";
import { Bar, Button, Slider, Text, VStack, defineUiTree, getGameState, stateEquals } from "postretro/ui";

const wallet = defineStore({
  coins: { type: "number", default: 0, perOwner: true, network: "ownerPrivate" },
  open: { type: "boolean", default: true },
  title: { type: "string", default: "shop" },
});
const white = [1, 1, 1, 1] as [number, number, number, number];
const tree = (name: string, children: any[]) =>
  defineUiTree({ name, tree: { anchor: "center", offset: [0, 0], root: VStack({ id: `${name}Root` }, children) } } as any);
const button = (id: string, props: object) => Button({ id, label: id, onPress: "noop", ...props } as any);
const missing = runtime.ge(runtime.read("wallet.missing"), 1);
const health = read(getGameState().player.health);

export default defineMod({
  name: "Shop", id: "shop", version: "1", stores: [wallet],
  uiTrees: [
    tree("good", [
      button("buy", {
        disabled: read(wallet.coins).lt(50),
        selected: read(wallet.open),
        valueText: [{ when: [read(wallet.coins).ge(50), stateEquals(wallet.open, true)], text: "Buy" }],
      }),
      Text({ content: "-", bind: { ...runtime.mul(runtime.read("wallet.coins"), 2), format: "{} c" } }),
      Text({ content: "-", visibleWhen: health.gt(0).not() }),
      Bar({ bind: read(wallet.coins).plus(1), max: read(wallet.coins).times(4), fill: white, background: white }),
      Slider({ id: "volume", label: "V", bind: { local: "v" }, min: 0, max: 1, step: 0.1, disabled: health.le(0) }),
    ]),
    tree("unknown", [
      Text({ content: "-", visibleWhen: missing }),
      button("a", { disabled: missing }),
      button("b", { valueText: [{ text: "x", when: [missing] }] }),
    ]),
    tree("wrongType", [
      button("c", { disabled: runtime.read("wallet.coins") }),
      Text({ id: "total", content: "-", bind: runtime.read("wallet.open") }),
      Bar({ id: "gauge", bind: wallet.coins, max: runtime.read("wallet.title"), fill: white, background: white }),
    ]),
  ],
} as any);
"#;

const LUAU: &str = r#"
local UI = require("postretro/ui")

local wallet = defineStore("wallet", {
  coins = { type = "number", default = 0, perOwner = true, network = "ownerPrivate" },
  open = { type = "boolean", default = true },
  title = { type = "string", default = "shop" },
})
local white = { 1, 1, 1, 1 }
local function tree(name, children)
  return UI.defineUiTree({ name = name, tree = { anchor = "center", offset = { 0, 0 }, root = UI.VStack({ id = name .. "Root" }, children) } })
end
local function button(id, props)
  props.id = id
  props.label = id
  props.onPress = "noop"
  return UI.Button(props)
end
local missing = runtime.ge(runtime.read("wallet.missing"), 1)
local health = read(UI.getGameState().player.health)
local alive = health:gt(0)
local doubled = runtime.mul(runtime.read("wallet.coins"), 2)
local formatted = { op = doubled.op, a = doubled.a, b = doubled.b, format = "{} c" }

return defineMod({
  name = "Shop", id = "shop", version = "1", stores = { wallet },
  uiTrees = {
    tree("good", {
      button("buy", {
        disabled = read(wallet.coins):lt(50),
        selected = read(wallet.open),
        valueText = { { when = { read(wallet.coins):ge(50), UI.stateEquals(wallet.open, true) }, text = "Buy" } },
      }),
      UI.Text({ content = "-", bind = formatted }),
      UI.Text({ content = "-", visibleWhen = alive["not"](alive) }),
      UI.Bar({ bind = read(wallet.coins):plus(1), max = read(wallet.coins):times(4), fill = white, background = white }),
      UI.Slider({ id = "volume", label = "V", bind = { ["local"] = "v" }, min = 0, max = 1, step = 0.1, disabled = health:le(0) }),
    }),
    tree("unknown", {
      UI.Text({ content = "-", visibleWhen = missing }),
      button("a", { disabled = missing }),
      button("b", { valueText = { { text = "x", when = { missing } } } }),
    }),
    tree("wrongType", {
      button("c", { disabled = runtime.read("wallet.coins") }),
      UI.Text({ id = "total", content = "-", bind = runtime.read("wallet.open") }),
      UI.Bar({ id = "gauge", bind = wallet.coins, max = runtime.read("wallet.title"), fill = white, background = white }),
    }),
  },
})
"#;

fn shop_roots() -> [(&'static str, ModRoot); 2] {
    let source = ModRoot::with_script("start-script.ts", TYPESCRIPT);
    let entry = std::fs::canonicalize(source.0.join("start-script.ts")).unwrap();
    let bundled = postretro_script_compiler::bundle_entry(&entry).expect("the mod bundles");
    [
        ("ts", ModRoot::with_script("start-script.js", &bundled)),
        ("luau", ModRoot::with_script("start-script.luau", LUAU)),
    ]
}

fn expression<'a>(tree: &'a RegisteredUiTree, child: usize) -> &'a UiExpression {
    match &tree.tree.root.children()[child] {
        Widget::Button(button) => match &button.disabled {
            Disabled::When(expression) => expression,
            Disabled::Fixed(_) => panic!("the button's disabled is an expression"),
        },
        Widget::Slider(slider) => match &slider.disabled {
            Disabled::When(expression) => expression,
            Disabled::Fixed(_) => panic!("the slider's disabled is an expression"),
        },
        Widget::Text(text) => text
            .bind
            .as_ref()
            .map(|bind| &bind.source)
            .or(text
                .visible_when
                .as_ref()
                .map(|predicate| &predicate.source))
            .and_then(|source| source.expression())
            .expect("the text carries an expression"),
        Widget::Bar(bar) => bar.bind.source.expression().expect("the bar's bind"),
        other => panic!("no expression on {}", other.kind()),
    }
}

#[test]
fn unknown_slot_or_wrong_type_fails_tree_load_naming_widget_local_per_player_read_and_absent_fallback()
 {
    let mut wire = Vec::new();
    for (language, root) in shop_roots() {
        let ctx = ScriptCtx::new();
        let mut runtime = runtime(&ctx);
        runtime
            .run_mod_init(&root.0)
            .unwrap_or_else(|error| panic!("{language}: {error}"));
        let trees = runtime.mod_manifest().unwrap().ui_trees.clone();
        assert_eq!(trees.len(), 3, "{language}: every tree parses");
        wire.push(serde_json::to_value(trees.iter().map(|t| &t.tree).collect::<Vec<_>>()).unwrap());

        let log = LogCapture::start();
        let loaded = retain_trees_with_bound_expressions(trees, &ctx);
        assert_eq!(
            loaded.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(),
            ["good"],
            "{language}: one bad expression fails its own tree alone"
        );
        for fault in [
            "text at root.children[0].visibleWhen: unknown slot `wallet.missing`",
            "button `a` (root.children[1]).disabled: unknown slot `wallet.missing`",
            "button `b` (root.children[2]).valueText[0].when[0]: unknown slot `wallet.missing`",
            "button `c` (root.children[0]).disabled: needs a Bool expression, but this one is a Number",
            "text `total` (root.children[1]).bind: needs a Number expression, but this one is a Bool",
            "bar `gauge` (root.children[2]).max: slot `wallet.title` is a String slot",
        ] {
            log.assert_logged_once(Level::Error, fault);
        }
        drop(log);

        let good = &loaded[0];
        let [buy, text, hidden, bar, slider] =
            [0, 1, 2, 3, 4].map(|child| expression(good, child).result_key());
        let Widget::Bar(bar_widget) = &good.tree.root.children()[3] else {
            panic!("the fourth child is the bar");
        };
        let BarMax::Expression(max) = &bar_widget.max else {
            panic!("the bar's max is an expression");
        };
        let Widget::Button(button) = &good.tree.root.children()[0] else {
            panic!("the first child is the button");
        };
        let case = button.value_text[0].when[0].source.expression().unwrap();
        let selected = button.selected.as_ref().unwrap().source.expression();

        // The snapshot holds this machine's own player's coins. Health is not
        // there yet, so nothing that reads it has a value, its negation included.
        let mut slots = HashMap::from([
            ("wallet.coins".to_string(), SlotValue::Number(49.0)),
            ("wallet.open".to_string(), SlotValue::Boolean(true)),
        ]);
        let mut evaluator = UiExpressionEvaluator::new(ctx.clone());
        let mut frame = slots.clone();
        evaluator.evaluate([&good.tree], &mut frame);
        assert_eq!(
            frame.get(buy),
            Some(&SlotValue::Boolean(true)),
            "{language}"
        );
        assert_eq!(
            frame.get(selected.unwrap().result_key()),
            Some(&SlotValue::Boolean(true))
        );
        assert_eq!(
            frame.get(case.result_key()),
            Some(&SlotValue::Boolean(false))
        );
        assert_eq!(frame.get(text), Some(&SlotValue::Number(98.0)));
        assert_eq!(frame.get(bar), Some(&SlotValue::Number(50.0)));
        assert_eq!(frame.get(max.result_key()), Some(&SlotValue::Number(196.0)));
        assert_eq!(frame.get(hidden), None, "{language}: `not` of no value");
        assert_eq!(frame.get(slider), None, "{language}: no value is not zero");

        slots.insert("wallet.coins".to_string(), SlotValue::Number(50.0));
        slots.insert("player.health".to_string(), SlotValue::Number(0.0));
        evaluator.evaluate([&good.tree], &mut slots);
        assert_eq!(slots.get(buy), Some(&SlotValue::Boolean(false)));
        assert_eq!(
            slots.get(case.result_key()),
            Some(&SlotValue::Boolean(true))
        );
        assert_eq!(slots.get(hidden), Some(&SlotValue::Boolean(true)));
        assert_eq!(slots.get(slider), Some(&SlotValue::Boolean(true)));

        reload(&mut runtime, &ctx, &root)
            .unwrap_or_else(|error| panic!("{language}: the reload commits: {error}"));
    }
    assert_eq!(wire[0], wire[1], "both languages write the same trees");
}

#[test]
fn an_expression_where_a_widget_needs_the_slot_itself_fails_to_load_naming_the_prop() {
    let expression = r#"{"op":"input","name":"player.health"}"#;
    let tree = |widget: String| {
        format!(
            r#"globalThis.__postretroModManifest = {{ name: "M", id: "m", version: "1", uiTrees: [
                 {{ name: "t", tree: {{ anchor: "center", offset: [0, 0], root: {widget} }} }}
               ] }};"#
        )
    };
    for (widget, fault) in [
        (
            format!(r#"{{ kind: "panel", fill: [1,1,1,1], bind: {expression} }}"#),
            "UI tree `root`.bind must be a slot or local reference, not an expression",
        ),
        (
            format!(
                r#"{{ kind: "slider", id: "s", label: "S", min: 0, max: 1, step: 1, bind: {expression} }}"#
            ),
            "UI tree `root`.bind must be a slot or local reference, not an expression",
        ),
        (
            r#"{ kind: "text", content: "x", fontSize: 16, color: [1,1,1,1], visibleWhen: { op: "input", name: "player.health", equals: 1 } }"#
                .to_string(),
            "UI tree `root`.visibleWhen: an expression carries its own test",
        ),
        (
            r#"{ kind: "button", id: "b", label: "B", onPress: "x", disabled: "yes" }"#.to_string(),
            "`disabled` must be a boolean or a boolean expression",
        ),
    ] {
        let root = ModRoot::with_script("start-script.js", &tree(widget));
        let ctx = ScriptCtx::new();
        let mut runtime = runtime(&ctx);
        let log = LogCapture::start();
        let loaded = runtime.run_mod_init(&root.0);
        let trees = runtime.mod_manifest().map_or(0, |manifest| manifest.ui_trees.len());
        assert_eq!(trees, 0, "{fault}: the tree must not load ({loaded:?})");
        log.assert_logged_once(Level::Warn, fault);
    }
}
