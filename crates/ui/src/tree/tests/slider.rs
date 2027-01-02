// Slider retained-layout and presentation-mapping tests.
// See: context/lib/ui.md

use super::common::*;
use crate::tree::{ScrollInput, TweenClock};

fn sensitivity_slider() -> Widget {
    Widget::Slider(SliderWidget {
        id: "sensitivity".into(),
        label: None,
        labelled_by: Some("sensitivityLabel".into()),
        bind: SliderBind {
            source: BindSource::Slot {
                slot: "options.mouseSensitivity".into(),
            },
            tween: None,
        },
        min: 0.0005,
        max: 0.01,
        step: 0.0005,
        value_display: Some(SliderValueDisplay {
            min: 1.0,
            max: 100.0,
            suffix: "%".into(),
            decimal_places: Some(0),
        }),
        captures_nav: vec!["nav.left".into(), "nav.right".into()],
        focus_neighbors: Default::default(),
        disabled: Default::default(),
        visible_when: None,
        role: None,
        text_shadow: None,
    })
}

#[test]
fn slider_composes_track_thumb_and_presentation_only_percentage() {
    let tree = anchored(sensitivity_slider());
    let mut slots = HashMap::from([(
        "options.mouseSensitivity".to_string(),
        SlotValue::Number(0.002),
    )]);
    let mut ui = UiTree::from_descriptor(&tree, &theme());
    let mut fs = font_system();
    let data =
        ui.build_draw_data_retained([1280, 720], &mut fs, &no_images(), &slots, &no_cells(), 0.0);

    assert_eq!(data.texts.len(), 1);
    assert_eq!(data.texts[0].content, "17%");
    assert_eq!(data.quads.instances.len(), 3, "track, fill, and thumb");
    let track = data.quads.instances[0];
    let fill = data.quads.instances[1];
    let expected_fraction = (0.002_f32 - 0.0005) / (0.01 - 0.0005);
    assert!(approx(
        fill.rect[2],
        (track.rect[2] * expected_fraction).round()
    ));
    let SlotValue::Number(raw_value) = slots["options.mouseSensitivity"] else {
        panic!("mouse sensitivity remains numeric");
    };
    assert!(
        approx(raw_value, 0.002),
        "presentation mapping never rewrites the authoritative value"
    );

    slots.insert("options.mouseSensitivity".into(), SlotValue::Number(0.01));
    let maximum =
        ui.build_draw_data_retained([1280, 720], &mut fs, &no_images(), &slots, &no_cells(), 0.1);
    assert_eq!(maximum.texts[0].content, "100%");

    slots.insert("options.mouseSensitivity".into(), SlotValue::Number(0.0005));
    let minimum =
        ui.build_draw_data_retained([1280, 720], &mut fs, &no_images(), &slots, &no_cells(), 0.2);
    assert_eq!(minimum.texts[0].content, "1%");
}

// A click maps onto the track the player sees, so the export must carry the
// drawn quad exactly, wherever the slider sits.
#[test]
fn slider_exports_the_track_rect_it_draws_through_scale_and_scroll() {
    let json = r#"{
        "anchor": "center", "offset": [13.0, 7.0],
        "root": {
            "kind": "vstack", "gap": 5.0, "padding": 11.0, "align": "start",
            "id": "list", "scroll": {"maxHeight": 60.0},
            "children": [
                {"kind": "slider", "id": "a", "label": "A", "bind": {"slot": "s.a"}, "min": 0.0, "max": 1.0, "step": 0.1},
                {"kind": "slider", "id": "b", "label": "B", "bind": {"slot": "s.b"}, "min": 0.0, "max": 1.0, "step": 0.1},
                {"kind": "slider", "id": "c", "label": "C", "bind": {"slot": "s.c"}, "min": 0.0, "max": 1.0, "step": 0.1}
            ]
        }
    }"#;
    let tree: AnchoredTree = serde_json::from_str(json).expect("fixture parses");
    let slots = HashMap::new();
    for device in [[1280, 720], [2560, 1440], [1711, 963]] {
        for lines in [0.0, -1.0] {
            let mut ui = UiTree::from_descriptor(&tree, &theme());
            let mut fs = font_system();
            let mut build = |wheel| {
                ui.build_draw_data_retained_with_image_generation(
                    device,
                    &mut fs,
                    &no_images(),
                    0,
                    &slots,
                    &no_cells(),
                    TweenClock::easing(0.0),
                    ScrollInput {
                        focused_id: None,
                        wheel,
                    },
                )
            };
            build(None);
            let data = build(Some(crate::UiWheelScroll {
                position: [device[0] as f32 * 0.5, device[1] as f32 * 0.5],
                lines,
                pixels: 0.0,
            }));
            let focus = ui.export_focus_rects(&tree, device, &slots, &no_cells());

            // Unset slots draw an empty bar: a track then a thumb per slider.
            let drawn: Vec<[f32; 4]> = data.quads.instances.chunks(2).map(|q| q[0].rect).collect();
            let exported: Vec<[f32; 4]> = focus
                .rects
                .iter()
                .map(|rect| match rect.interaction {
                    Some(NodeInteraction::Slider { track, .. }) => track,
                    ref other => panic!("{} exports {other:?}", rect.id),
                })
                .collect();
            assert_eq!(exported.len(), 3);
            assert_eq!(exported, drawn, "{device:?}, wheel {lines}");
        }
    }
}
