// Tests: which text takes a shadow, and its size on screen.

use super::common::*;
use crate::descriptor::{Border, TextShadow, TreeBackground};
use crate::output::UiTextShadow;
use crate::theme::ThemeDescriptor;
use crate::tree::PresentationTemplateLayout;

const SMALL: [u32; 2] = [1280, 720];
const DOUBLE: [u32; 2] = [2560, 1440];

fn shadows_at(tree: &AnchoredTree, device: [u32; 2]) -> Vec<Option<UiTextShadow>> {
    let mut ui = UiTree::from_descriptor(tree, &theme());
    ui.build_draw_data(device, &mut font_system(), &no_images(), &no_slots())
        .texts
        .iter()
        .map(|text| text.shadow)
        .collect()
}

fn root_shadows(root: Widget) -> Vec<Option<UiTextShadow>> {
    shadows_at(&anchored(root), SMALL)
}

fn stack(fill: Option<[f32; 4]>, border: Option<Border>, children: Vec<Widget>) -> Widget {
    let Widget::VStack(mut column) = vstack(0.0, 8.0, Align::Start, children) else {
        unreachable!("vstack builds a VStack");
    };
    column.fill = fill.map(ColorValue::Literal);
    column.border = border;
    Widget::VStack(column)
}

fn grid(children: Vec<Widget>) -> Widget {
    Widget::Grid(GridWidget {
        cols: 1,
        scroll: None,
        gap: SpacingValue::Literal(0.0),
        padding: SpacingValue::Literal(0.0),
        align: Align::Start,
        id: None,
        focus_neighbors: Default::default(),
        focus: None,
        visible_when: None,
        role: None,
        children,
    })
}

fn slider() -> Widget {
    Widget::Slider(SliderWidget {
        id: "volume".into(),
        label: Some("Volume".into()),
        labelled_by: None,
        bind: SliderBind {
            source: BindSource::Slot {
                slot: "audio.master".into(),
            },
            tween: None,
        },
        min: 0.0,
        max: 1.0,
        step: 0.1,
        value_display: None,
        captures_nav: Vec::new(),
        focus_neighbors: Default::default(),
        disabled: false,
        visible_when: None,
        role: None,
        text_shadow: None,
    })
}

#[test]
fn bare_text_takes_the_theme_s_own_default_shadow() {
    let restyled = TextShadow {
        color: [0.2, 0.0, 0.0, 1.0],
        outline: 2.0,
        blur: 6.0,
        offset: [0.0, 2.0],
        strength: 1.0,
    };
    let theme = theme().with_override(&ThemeDescriptor {
        text_shadows: [("default".to_string(), restyled)].into(),
        ..Default::default()
    });
    let mut ui = UiTree::from_descriptor(&anchored(text("42", 20.0)), &theme);
    let drawn = ui.build_draw_data(SMALL, &mut font_system(), &no_images(), &no_slots());
    let shadow = drawn.texts[0].shadow.expect("bare text takes a shadow");
    assert_eq!(shadow.color, restyled.color);
    assert!((shadow.outline - 2.0).abs() < 1e-6 && (shadow.blur - 6.0).abs() < 1e-6);
    assert!((shadow.offset[1] - 2.0).abs() < 1e-6 && (shadow.strength - 1.0).abs() < 1e-6);
}

#[test]
fn bare_text_and_labels_take_the_default_shadow() {
    let shadows = root_shadows(stack(
        None,
        None,
        vec![
            text("SEATS", 20.0),
            button("play", "startGame"),
            slider(),
            grid(vec![text("GRID", 20.0)]),
        ],
    ));
    assert_eq!(shadows.len(), 4);
    assert!(shadows.iter().all(Option::is_some), "{shadows:?}");
}

#[test]
fn text_under_a_visible_fill_takes_no_shadow_at_any_depth() {
    let shadows = root_shadows(stack(
        Some([0.0, 0.0, 0.0, 0.1]),
        None,
        vec![
            text("AMMO", 20.0),
            button("play", "startGame"),
            slider(),
            grid(vec![stack(Some([0.0; 4]), None, vec![text("DEEP", 20.0)])]),
        ],
    ));
    assert_eq!(shadows, [None; 4]);
}

#[test]
fn a_filled_sibling_leaves_text_bare() {
    let shadows = root_shadows(stack(
        None,
        None,
        vec![
            stack(Some([1.0; 4]), None, vec![text("FILLED", 20.0)]),
            text("BARE", 20.0),
        ],
    ));
    assert_eq!(shadows.len(), 2);
    assert!(shadows[0].is_none());
    assert!(shadows[1].is_some());
}

#[test]
fn a_transparent_fill_a_border_or_a_background_image_leaves_text_bare() {
    let border = Border {
        texture: "ui/frame".into(),
        slice: [4.0; 4],
        tint: ColorValue::Literal([1.0; 4]),
        scale: None,
        draw_center: true,
    };
    for root in [
        stack(Some([1.0, 1.0, 1.0, 0.0]), None, vec![text("A", 20.0)]),
        stack(None, Some(border), vec![text("A", 20.0)]),
    ] {
        assert!(root_shadows(root)[0].is_some());
    }

    let mut tree = anchored(text("A", 20.0));
    tree.background = Some(TreeBackground {
        image: "ui/title".into(),
    });
    assert!(shadows_at(&tree, SMALL)[0].is_some());
}

#[test]
fn shadow_lengths_double_with_the_device_scale() {
    fn assert_doubles(small: UiTextShadow, double: UiTextShadow) {
        assert!(small.outline > 0.0 && small.blur > 0.0);
        assert!(approx(double.outline, small.outline * 2.0));
        assert!(approx(double.blur, small.blur * 2.0));
        assert_eq!(double.color, small.color);
        assert!(approx(double.strength, small.strength));
    }

    let tree = anchored(text("SEATS", 20.0));
    assert_doubles(
        shadows_at(&tree, SMALL)[0].expect("bare text has a shadow"),
        shadows_at(&tree, DOUBLE)[0].expect("bare text has a shadow"),
    );

    let mut template = PresentationTemplateLayout::from_widget(&text("42", 20.0), &theme());
    let mut fs = font_system();
    let mut at = |device| {
        template
            .build_draw_data(device, &mut fs, &no_images(), 0, &no_cells(), 0.0)
            .texts[0]
            .shadow
            .expect("bare presentation text has a shadow")
    };
    assert_doubles(at(SMALL), at(DOUBLE));
}
