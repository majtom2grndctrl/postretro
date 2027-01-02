// Weight and style from widget data to layout and the draw list.

use postretro_test_log_capture::LogCapture;

use super::super::presentation_layout::PresentationTemplateLayout;
use super::common::*;
use crate::descriptor::{FontStyle, FontWeight, FontWeightValue};
use crate::text::{UI_FONT_FAMILY, UI_MONO_FONT_FAMILY, measure_run};

fn weight(value: u16) -> FontWeight {
    FontWeight::try_from(f64::from(value)).expect("a valid test weight")
}

fn token(name: &str) -> Option<FontWeightValue> {
    Some(FontWeightValue::Token(name.to_string()))
}

fn literal(value: u16) -> Option<FontWeightValue> {
    Some(FontWeightValue::Literal(weight(value)))
}

fn styled(
    content: &str,
    font: Option<&str>,
    font_weight: Option<FontWeightValue>,
    font_style: Option<FontStyle>,
) -> Widget {
    let Widget::Text(plain) = text(content, 20.0) else {
        unreachable!("`text` builds a text widget");
    };
    Widget::Text(TextWidget {
        font: font.map(str::to_string),
        font_weight,
        font_style,
        ..plain
    })
}

fn weight_theme(weights: &[(&str, u16)]) -> UiTheme {
    UiTheme::engine_default().with_override(&ThemeDescriptor {
        font_weights: weights
            .iter()
            .map(|&(name, value)| (name.to_string(), weight(value)))
            .collect(),
        ..Default::default()
    })
}

fn draw(widgets: Vec<Widget>, theme: &UiTheme) -> UiDrawData {
    let tree = anchored(vstack(0.0, 0.0, Align::Start, widgets));
    UiTree::from_descriptor(&tree, theme).build_draw_data(
        [1280, 720],
        &mut crate::text::build_embedded_font_system(),
        &no_images(),
        &no_slots(),
    )
}

fn drawn_weights(data: &UiDrawData) -> Vec<u16> {
    data.texts.iter().map(|text| text.weight.get()).collect()
}

fn every_weight_source() -> Vec<Widget> {
    let slider = Widget::Slider(SliderWidget {
        id: "volume".into(),
        label: Some("Volume".into()),
        labelled_by: None,
        bind: SliderBind {
            source: BindSource::Slot {
                slot: "audio.volume".into(),
            },
            tween: None,
        },
        min: 0.0,
        max: 1.0,
        step: 0.1,
        value_display: None,
        captures_nav: Vec::new(),
        focus_neighbors: Default::default(),
        disabled: Default::default(),
        visible_when: None,
        role: None,
        text_shadow: None,
    });
    vec![
        styled("plain", None, None, None),
        styled("strong", None, token("strong"), None),
        styled("strong mono", Some("mono"), token("strong"), None),
        styled("literal", None, literal(650), None),
        button("resume", "resumeGame"),
        slider,
    ]
}

#[test]
fn an_override_moves_only_the_text_that_resolves_through_its_token() {
    let weights = |theme: &UiTheme| drawn_weights(&draw(every_weight_source(), theme));
    assert_eq!(
        weights(&UiTheme::engine_default()),
        [400, 700, 700, 650, 400, 400],
    );
    assert_eq!(
        weights(&weight_theme(&[("regular", 500)])),
        [500, 700, 700, 650, 500, 500],
    );
    assert_eq!(
        weights(&weight_theme(&[("strong", 800)])),
        [400, 800, 800, 650, 400, 400],
    );
}

#[test]
fn an_unknown_weight_token_draws_at_regular_and_warns_once_per_build() {
    let theme = weight_theme(&[("regular", 450)]);
    let tree = anchored(styled("X", None, token("no.such.weight"), None));
    let capture = LogCapture::start();
    let mut ui = UiTree::from_descriptor(&tree, &theme);
    let mut fonts = crate::text::build_embedded_font_system();
    for _ in 0..3 {
        let data = ui.build_draw_data([1280, 720], &mut fonts, &no_images(), &no_slots());
        assert_eq!(drawn_weights(&data), [450]);
    }
    let warning = "[UI] unknown fontWeight token 'no.such.weight' — using the regular weight";
    capture.assert_logged_once(log::Level::Warn, warning);
}

#[test]
fn a_container_grows_to_the_weight_its_text_draws_at() {
    let width_at = |value: u16| {
        let Widget::VStack(plain) = vstack(
            0.0,
            0.0,
            Align::Start,
            vec![styled("Reactor core breach", None, literal(value), None)],
        ) else {
            unreachable!("`vstack` builds a stack");
        };
        let filled = Widget::VStack(ContainerWidget {
            fill: Some(ColorValue::Literal([1.0; 4])),
            ..plain
        });
        let data = draw(vec![filled], &theme());
        let text = &data.texts[0];
        let mut fonts = crate::text::build_embedded_font_system();
        let (text_width, _) =
            measure_run(&mut fonts, &text.content, text.font_size, text.face(), 1.0);
        let container_width = data.quads.instances[0].rect[2];
        assert!(
            (container_width - text_width).abs() <= 1.0,
            "at {value} the container is {container_width} and its text {text_width}",
        );
        container_width
    };
    assert!(width_at(700) > width_at(400));
}

#[test]
fn style_and_family_reach_the_draw_list_beside_the_weight() {
    let widgets = vec![
        styled("a", Some("mono"), literal(300), Some(FontStyle::Italic)),
        styled("b", None, None, Some(FontStyle::Normal)),
    ];
    let data = draw(widgets, &theme());
    let faces: Vec<_> = data
        .texts
        .iter()
        .map(|text| (text.family.as_str(), text.weight.get(), text.style))
        .collect();
    assert_eq!(
        faces,
        [
            (UI_MONO_FONT_FAMILY, 300, FontStyle::Italic),
            (UI_FONT_FAMILY, 400, FontStyle::Normal),
        ],
    );
}

// Regression: translated text is copied into a retired instance's record field
// by field, so a face the copy missed would survive from the instance before.
#[test]
fn a_presentation_instance_draws_its_own_face_in_a_reused_record() {
    let mut fonts = crate::text::build_embedded_font_system();
    let mut template = |widget: Widget| {
        PresentationTemplateLayout::from_widget(&widget, &theme()).build_draw_data(
            [1280, 720],
            &mut fonts,
            &no_images(),
            0,
            &no_cells(),
            0.0,
        )
    };
    let heavy = template(styled("-9", None, token("strong"), Some(FontStyle::Italic)));
    let light = template(styled("-1", None, literal(300), None));

    let mut scene = UiDrawData::default();
    for (source, expected) in [
        (&heavy, (700, FontStyle::Italic)),
        (&light, (300, FontStyle::Normal)),
        (&heavy, (700, FontStyle::Italic)),
    ] {
        scene.clear_preserving_capacity();
        scene.append_translated(source, [10.0, 20.0], 1.0);
        let text = &scene.texts[0];
        assert_eq!((text.weight.get(), text.style), expected);
    }
}
