// Both VM bridges read a border's `scale` and `drawCenter` and refuse the same
// bad values, for descriptors that skipped the SDK factories.

use super::super::*;
use super::common::*;

fn js(slice: &str, extra: &str) -> Result<Widget, String> {
    let src = format!(
        r#"({{ kind: "panel", fill: [0, 0, 0, 1], border: {{ texture: "ui/frame", slice: [{slice}], tint: [1, 1, 1, 1], {extra} }} }})"#
    );
    eval_js(&src, |ctx, value| {
        widget_from_js(ctx, value).map_err(|error| error.to_string())
    })
}

fn luau(slice: &str, extra: &str) -> Result<Widget, String> {
    let src = format!(
        r#"return {{ kind = "panel", fill = {{0, 0, 0, 1}}, border = {{ texture = "ui/frame", slice = {{{slice}}}, tint = {{1, 1, 1, 1}}, {} }} }}"#,
        extra.replace(':', " =")
    );
    eval_lua(&src, |value| {
        widget_from_lua(value).map_err(|error| error.to_string())
    })
}

#[test]
fn border_scale_and_center_cross_both_bridges() {
    for bridge in [js, luau] {
        for (extra, scale, draw_center) in [
            ("", None, true),
            ("drawCenter: true", None, true),
            ("scale: 0.5, drawCenter: false", Some(0.5), false),
        ] {
            let Widget::Panel(panel) = bridge("8, 4, 8, 4", extra).expect("must convert") else {
                panic!("a panel");
            };
            let border = panel.border.expect("a border");
            assert_eq!(border.slice, [8.0, 4.0, 8.0, 4.0]);
            assert_eq!(border.scale, scale, "{extra}");
            assert_eq!(border.draw_center, draw_center, "{extra}");
        }
    }
}

#[test]
fn bad_border_numbers_are_named_errors_in_both_bridges() {
    for bridge in [js, luau] {
        for (slice, extra, field) in [
            ("8, -1, 8, 8", "", "border.slice"),
            ("8, 1e300, 8, 8", "", "border.slice"),
            ("8, 8, 8, 8", "scale: 0", "border.scale"),
            ("8, 8, 8, 8", "scale: -2", "border.scale"),
            ("8, 8, 8, 8", "drawCenter: 1", "drawCenter"),
        ] {
            let error = bridge(slice, extra).expect_err("must be refused");
            assert!(error.contains(field), "slice {slice}, {extra}: {error}");
        }
    }
}
