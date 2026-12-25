// Tests: which text takes a shadow, in what style, and its size on screen.

use log::Level;
use postretro_test_log_capture::LogCapture;
use serde_json::{Value, json};

use super::common::*;
use crate::descriptor::{TextShadow, TreeBackground};
use crate::output::UiTextShadow;
use crate::tree::PresentationTemplateLayout;

const SMALL: [u32; 2] = [1280, 720];
const DOUBLE: [u32; 2] = [2560, 1440];

/// A theme whose shadows, fills and colors each differ from the engine's, so a
/// shadow drawn from the wrong source shows.
fn shadow_theme() -> UiTheme {
    let descriptor: ThemeDescriptor = serde_json::from_value(json!({
        "colors": { "ink": [0.25, 0.5, 0.75, 1], "panel.solid": [0, 0, 0, 1], "panel.clear": [1, 1, 1, 0] },
        "textShadows": { "default": DEFAULT, "alert": ALERT },
    }))
    .expect("the theme loads");
    theme().with_override(&descriptor)
}

const DEFAULT: TextShadow = TextShadow {
    color: [0.0, 0.0, 0.25, 1.0],
    outline: 2.0,
    blur: 6.0,
    offset: [0.0, 3.0],
    strength: 1.5,
};

const ALERT: TextShadow = TextShadow {
    color: [0.25, 0.0, 0.0, 1.0],
    outline: 4.0,
    blur: 0.0,
    offset: [1.0, 0.0],
    strength: 0.5,
};

/// `shadow` as drawn at the reference size, where logical px are device px.
fn drawn(shadow: TextShadow) -> Option<UiTextShadow> {
    Some(UiTextShadow {
        color: shadow.color,
        outline: shadow.outline,
        blur: shadow.blur,
        offset: shadow.offset,
        strength: shadow.strength,
    })
}

fn widget(json: Value) -> Widget {
    serde_json::from_value(json).expect("the widget loads")
}

fn label(content: &str) -> Value {
    json!({ "kind": "text", "content": content, "fontSize": 20, "color": [1, 1, 1, 1] })
}

/// One of each widget that draws its own text, with `shadow` as its
/// `textShadow`; null leaves the prop out.
fn texts(shadow: Value) -> Vec<Value> {
    [
        label("SEATS"),
        json!({ "kind": "button", "id": "play", "label": "Play", "onPress": "start" }),
        json!({ "kind": "slider", "id": "volume", "label": "Volume",
                "bind": { "slot": "audio.master" }, "min": 0, "max": 1, "step": 0.5 }),
    ]
    .into_iter()
    .map(|mut widget| {
        if !shadow.is_null() {
            widget["textShadow"] = shadow.clone();
        }
        widget
    })
    .collect()
}

/// A column holding `children`, with `extra` fields added.
fn column(extra: Value, children: Vec<Value>) -> Value {
    let mut column = json!({ "kind": "vstack", "gap": 4, "padding": 4, "align": "start" });
    let fields = extra.as_object().expect("extra fields").clone();
    column.as_object_mut().unwrap().extend(fields);
    column["children"] = Value::Array(children);
    column
}

fn filled(fill: Value, children: Vec<Value>) -> Value {
    column(json!({ "fill": fill }), children)
}

fn draw(tree: &AnchoredTree, device: [u32; 2]) -> UiDrawData {
    UiTree::from_descriptor(tree, &shadow_theme()).build_draw_data(
        device,
        &mut font_system(),
        &no_images(),
        &no_slots(),
    )
}

fn draw_template(root: &Widget, device: [u32; 2]) -> UiDrawData {
    PresentationTemplateLayout::from_widget(root, &shadow_theme()).build_draw_data(
        device,
        &mut font_system(),
        &no_images(),
        0,
        &no_cells(),
        0.0,
    )
}

fn shadows(draw: &UiDrawData) -> Vec<Option<UiTextShadow>> {
    draw.texts.iter().map(|text| text.shadow).collect()
}

/// The shadow of each text under `root`, which a gameplay tree and a
/// presentation template must agree on.
fn shadows_under(root: Value) -> Vec<Option<UiTextShadow>> {
    let root = widget(root);
    let in_template = shadows(&draw_template(&root, SMALL));
    let in_tree = shadows(&draw(&anchored(root), SMALL));
    assert_eq!(in_tree, in_template);
    in_tree
}

// --- Bare text --------------------------------------------------------------

#[test]
fn bare_text_and_labels_take_the_theme_default() {
    let mut children = texts(Value::Null);
    children.push(json!({
        "kind": "grid", "cols": 1, "gap": 0, "padding": 0, "align": "start", "children": [label("GRID")],
    }));
    assert_eq!(
        shadows_under(column(json!({}), children)),
        [drawn(DEFAULT); 4]
    );
    // With no container at all.
    assert_eq!(shadows_under(label("42")), [drawn(DEFAULT)]);
}

#[test]
fn text_and_labels_under_a_visible_fill_take_none() {
    for fill in [
        json!([0, 0, 0, 1]),
        json!([1, 1, 1, 0.001]),
        json!("panel.solid"),
    ] {
        assert_eq!(
            shadows_under(filled(fill.clone(), texts(Value::Null))),
            [None; 3],
            "{fill}"
        );
    }
}

#[test]
fn a_fill_reaches_text_at_any_depth_through_every_container() {
    // The clear stack between them does not undo the outer fill.
    let clear = filled(json!([1, 1, 1, 0]), vec![label("DEEP")]);
    let grid = json!({
        "kind": "grid", "cols": 2, "gap": 0, "padding": 0, "align": "start", "children": [clear],
    });
    let row = json!({
        "kind": "hstack", "gap": 0, "padding": 0, "align": "start", "children": [grid],
    });
    let scrolled = column(json!({ "scroll": { "maxHeight": 90 } }), vec![row]);
    assert_eq!(
        shadows_under(column(json!({}), vec![scrolled.clone()])),
        [drawn(DEFAULT)]
    );
    assert_eq!(
        shadows_under(filled(json!([0, 0, 0, 0.5]), vec![scrolled])),
        [None]
    );
}

#[test]
fn a_fill_with_zero_alpha_leaves_text_bare() {
    for fill in [json!([1, 1, 1, 0]), json!("panel.clear")] {
        assert_eq!(
            shadows_under(filled(fill.clone(), texts(Value::Null))),
            [drawn(DEFAULT); 3],
            "{fill}"
        );
    }
}

#[test]
fn a_border_with_no_fill_leaves_text_bare() {
    let border = json!({ "texture": "ui/frame", "slice": [4, 4, 4, 4], "tint": [1, 1, 1, 1] });
    assert_eq!(
        shadows_under(column(json!({ "border": border }), texts(Value::Null))),
        [drawn(DEFAULT); 3]
    );
}

#[test]
fn a_tree_background_image_leaves_text_bare() {
    let mut tree = anchored(widget(column(json!({}), texts(Value::Null))));
    tree.background = Some(TreeBackground {
        image: "ui/title".into(),
    });
    assert_eq!(shadows(&draw(&tree, SMALL)), [drawn(DEFAULT); 3]);
}

#[test]
fn a_filled_sibling_leaves_text_bare() {
    let panel = json!({ "kind": "panel", "fill": [0, 0, 0, 1] });
    assert_eq!(
        shadows_under(column(
            json!({}),
            vec![
                filled(json!([1, 1, 1, 1]), vec![label("FILLED")]),
                panel,
                label("BARE"),
            ],
        )),
        [None, drawn(DEFAULT)]
    );
}

// --- The prop ---------------------------------------------------------------

#[test]
fn none_removes_the_shadow_from_bare_text_and_labels() {
    assert_eq!(
        shadows_under(column(json!({}), texts(json!("none")))),
        [None; 3]
    );
}

#[test]
fn a_token_draws_its_shadow_bare_or_on_a_fill() {
    for fill in [json!([0, 0, 0, 0]), json!([0, 0, 0, 1])] {
        assert_eq!(
            shadows_under(filled(fill, texts(json!("alert")))),
            [drawn(ALERT); 3]
        );
    }
}

#[test]
fn a_literal_draws_its_shadow_on_a_fill_with_its_color_token_resolved() {
    let literal =
        json!({ "color": "ink", "outline": 1, "blur": 8, "offset": [2, -2], "strength": 3 });
    let expected = drawn(TextShadow {
        color: [0.25, 0.5, 0.75, 1.0],
        outline: 1.0,
        blur: 8.0,
        offset: [2.0, -2.0],
        strength: 3.0,
    });
    assert_eq!(
        shadows_under(filled(json!([0, 0, 0, 1]), texts(literal))),
        [expected; 3]
    );
}

#[test]
fn an_unknown_color_token_in_a_literal_falls_back_as_any_color_does() {
    let capture = LogCapture::start();
    let mut text = label("A");
    text["textShadow"] = json!({ "color": "no.such.color", "outline": 1 });
    let shadow = shadows(&draw(&anchored(widget(text)), SMALL))[0].expect("the literal draws");
    assert_eq!(shadow.color, [1.0, 0.0, 1.0, 1.0]);
    capture.assert_logged_once(Level::Warn, "unknown color token 'no.such.color'");
}

#[test]
fn an_unknown_token_draws_the_default_and_warns_once_per_build() {
    let mut children = texts(json!("no.such.shadow"));
    children.push(filled(json!([0, 0, 0, 1]), texts(json!("no.such.shadow"))));
    children.push(filled(json!([0, 0, 0, 1]), texts(json!("other.typo"))));
    let root = widget(column(json!({}), children));
    let warnings = [
        "unknown textShadow token 'no.such.shadow'",
        "unknown textShadow token 'other.typo'",
    ];

    let capture = LogCapture::start();
    let tree = anchored(root.clone());
    for _ in 0..2 {
        // Each build reports for itself; the last one's log is not spent.
        assert_eq!(shadows(&draw(&tree, SMALL)), [drawn(DEFAULT); 9]);
        for warning in warnings {
            capture.assert_logged_once(Level::Warn, warning);
        }
        capture.clear();
    }

    assert_eq!(shadows(&draw_template(&root, SMALL)), [drawn(DEFAULT); 9]);
    for warning in warnings {
        capture.assert_logged_once(Level::Warn, warning);
    }
}

// --- Retained trees ---------------------------------------------------------

#[test]
fn a_retained_tree_keeps_its_shadows_as_content_and_visibility_change_then_settles() {
    let mut bound = label("--");
    bound["bind"] = json!({ "slot": "ammo" });
    bound["textShadow"] = json!("alert");
    let mut prompt = label("LOW");
    prompt["visibleWhen"] = json!({ "slot": "ammo", "equals": 3.0 });
    let tree = anchored(widget(column(json!({}), vec![bound, prompt])));
    let mut ui = UiTree::from_descriptor(&tree, &shadow_theme());
    let mut fonts = font_system();
    let mut frame = |ammo: f32| {
        let draw = ui.build_draw_data_retained(
            SMALL,
            &mut fonts,
            &no_images(),
            &number_slots("ammo", ammo),
            &no_cells(),
            0.0,
        );
        (shadows(&draw), ui.draw_rebuild_count())
    };
    assert_eq!(frame(12.0).0, [drawn(ALERT)]);
    let (shown, rebuilds) = frame(3.0);
    assert_eq!(shown, [drawn(ALERT), drawn(DEFAULT)]);
    assert_eq!(
        frame(3.0),
        (shown, rebuilds),
        "a settled tree redraws nothing"
    );
}

// --- Layout and scale -------------------------------------------------------

#[test]
fn shadows_leave_layout_and_focus_data_alone() {
    let widest = json!({ "color": [0, 0, 0, 1], "outline": 8, "blur": 32, "offset": [32, 32], "strength": 4 });
    let lay_out = |shadow: Value| {
        // A fill makes the box the text sizes visible as a quad.
        let root = filled(json!([0, 0, 0, 1]), texts(shadow));
        let tree = anchored(widget(root.clone()));
        let mut ui = UiTree::from_descriptor(&tree, &shadow_theme());
        let mut draw = ui.build_draw_data(SMALL, &mut font_system(), &no_images(), &no_slots());
        let focus = ui.export_focus_rects(&tree, SMALL, &no_slots(), &no_cells());
        let mut template = draw_template(&widget(root), SMALL);
        let had_shadow = shadows(&draw).iter().all(Option::is_some);
        for text in draw.texts.iter_mut().chain(&mut template.texts) {
            text.shadow = None;
        }
        (
            had_shadow,
            format!("{draw:?}"),
            format!("{template:?}"),
            focus,
        )
    };
    let (with, tree, template, focus) = lay_out(widest);
    let (without, plain_tree, plain_template, plain_focus) = lay_out(json!("none"));
    assert!(with && !without);
    assert_eq!(focus.rects.len(), 2);
    assert_eq!(focus, plain_focus);
    assert_eq!(tree, plain_tree);
    assert_eq!(template, plain_template);
}

#[test]
fn shadow_lengths_double_with_the_device_scale() {
    let doubled = |shadow: TextShadow| {
        drawn(TextShadow {
            outline: shadow.outline * 2.0,
            blur: shadow.blur * 2.0,
            offset: shadow.offset.map(|axis| axis * 2.0),
            ..shadow
        })
    };
    let mut alert = label("LOW AMMO");
    alert["textShadow"] = json!("alert");
    let root = widget(column(json!({}), vec![label("SEATS"), alert]));
    let tree = anchored(root.clone());
    for (small, double) in [
        (draw(&tree, SMALL), draw(&tree, DOUBLE)),
        (draw_template(&root, SMALL), draw_template(&root, DOUBLE)),
    ] {
        assert_eq!(shadows(&small), [drawn(DEFAULT), drawn(ALERT)]);
        assert_eq!(shadows(&double), [doubled(DEFAULT), doubled(ALERT)]);
    }
}
