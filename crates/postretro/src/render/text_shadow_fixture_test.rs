// Text shadows through a whole mod: the committed fixture in both runtimes.
// See: context/lib/ui.md §2, §5

use std::collections::HashMap;

use postretro_foundation::TextShadow;
use postretro_test_log_capture::LogCapture;
use postretro_ui::descriptor::{ColorValue, TextShadowValue, Widget};

use super::font_weight_fixture_test::{luau_fixture, typescript_fixture};

const ALERT: TextShadow = TextShadow {
    color: [0.2, 0.0, 0.0, 1.0],
    outline: 2.0,
    blur: 6.0,
    offset: [0.0, 2.0],
    strength: 1.0,
};

/// The authored shadow of every widget under `widget` that draws text, by its
/// content, label or command.
fn shadows(widget: &Widget) -> Vec<(&str, Option<TextShadowValue>)> {
    match widget {
        Widget::VStack(stack) => stack.children.iter().flat_map(shadows).collect(),
        Widget::Text(text) => vec![(&text.content, text.text_shadow.clone())],
        Widget::Button(button) => vec![("Resume", button.text_shadow.clone())],
        Widget::Slider(slider) => vec![("Brightness", slider.text_shadow.clone())],
        Widget::Glyph(glyph) => vec![(&glyph.command, glyph.text_shadow.clone())],
        other => panic!("the fixture holds no {other:?}"),
    }
}

#[test]
fn text_shadow_fixture_gives_the_same_theme_and_descriptors_in_both_runtimes() {
    let capture = LogCapture::start();
    let typescript = typescript_fixture("text-shadow-fixture");
    let luau = luau_fixture("text-shadow-fixture");
    capture.assert_nothing_above(log::Level::Info);

    let token = || Some(TextShadowValue::Token("hud.alert".to_string()));
    let outline_only = TextShadow {
        color: ColorValue::Literal([0.0, 0.0, 0.0, 1.0]),
        outline: 1.0,
        blur: 0.0,
        offset: [0.0, 0.0],
        strength: 1.0,
    };
    let themed_color = TextShadow {
        color: ColorValue::Token("panel.default".to_string()),
        outline: 0.0,
        blur: 8.0,
        offset: [0.0, 0.0],
        strength: 2.0,
    };
    for (runtime, manifest) in [("TypeScript", &typescript), ("Luau", &luau)] {
        assert_eq!(
            manifest.theme.text_shadows,
            HashMap::from([
                ("default".to_string(), TextShadow::ENGINE_DEFAULT),
                ("hud.alert".to_string(), ALERT),
            ]),
            "{runtime}"
        );
        assert_eq!(
            shadows(&manifest.ui_trees[0].tree.root),
            [
                ("OPEN SEATS 2", None),
                ("AMMO", None),
                ("LOW AMMO", token()),
                ("NEW", Some(TextShadowValue::Literal(outline_only.clone()))),
                ("watermark", Some(TextShadowValue::Off)),
                ("Resume", token()),
                ("Brightness", Some(TextShadowValue::Off)),
                (
                    "nav_confirm",
                    Some(TextShadowValue::Literal(themed_color.clone()))
                ),
            ],
            "{runtime}"
        );
        assert_eq!(
            shadows(&manifest.presentation_templates[0].root),
            [("42", token())],
            "{runtime}"
        );
    }
    assert_eq!(typescript.theme, luau.theme);
    assert_eq!(typescript.ui_trees, luau.ui_trees);
    assert_eq!(
        typescript.presentation_templates,
        luau.presentation_templates
    );
}
