// Tests: the 9-slice `border` in the draw list — paint order, device sizing, and
// presentation translation.

use super::common::*;
use crate::UiBorder;
use crate::descriptor::Border;

const KEY: &str = "ui/frame";

/// A filled, bordered column around one text line, at the top-left corner.
fn bordered_tree(scale: Option<f32>) -> AnchoredTree {
    let Widget::VStack(mut column) = vstack(0.0, 40.0, Align::Start, vec![text("AMMO", 20.0)])
    else {
        unreachable!("vstack builds a VStack");
    };
    column.fill = Some(ColorValue::Literal([0.0, 0.0, 0.0, 1.0]));
    column.border = Some(Border {
        texture: KEY.into(),
        slice: [8.0, 4.0, 8.0, 4.0],
        tint: ColorValue::Token("critical".into()),
        scale,
        draw_center: false,
    });
    let mut tree = anchored(Widget::VStack(column));
    tree.anchor = Anchor::TopLeft;
    tree.offset = [0.0, 0.0];
    tree
}

fn draw(scale: Option<f32>, device: [u32; 2]) -> UiDrawData {
    let mut ui = UiTree::from_descriptor(&bordered_tree(scale), &theme());
    ui.build_draw_data(device, &mut font_system(), &no_images(), &no_slots())
}

fn only_border(data: &UiDrawData) -> UiBorder {
    let [(key, borders)] = data.borders.as_slice() else {
        panic!("one texture");
    };
    assert_eq!(key, KEY);
    let [border] = borders.as_slice() else {
        panic!("one border");
    };
    *border
}

#[test]
fn border_paints_over_its_fill_and_under_its_children() {
    let data = draw(None, [1280, 720]);
    assert_eq!(
        data.paint_order,
        [
            UiPaintOp::Quad { index: 0 },
            UiPaintOp::Border { batch: 0, index: 0 },
            UiPaintOp::Text { index: 0 },
        ]
    );
    let border = only_border(&data);
    assert_eq!(border.rect, data.quads.instances[0].rect);
    assert_eq!(border.tint, theme().color("critical").unwrap());
    assert!(!border.draw_center);
}

#[test]
fn border_corner_size_follows_the_ui_scale_and_the_authored_scale() {
    assert_eq!(
        only_border(&draw(None, [1280, 720])).margin,
        [8.0, 4.0, 8.0, 4.0]
    );
    let scaled = only_border(&draw(Some(0.5), [3840, 2160]));
    assert_eq!(scaled.margin, [12.0, 6.0, 12.0, 6.0]);
    assert_eq!(
        scaled.slice,
        [8.0, 4.0, 8.0, 4.0],
        "the cut stays in texture pixels"
    );
}

#[test]
fn border_moves_and_fades_with_a_translated_presentation() {
    let source = draw(None, [1280, 720]);
    let original = only_border(&source);
    let mut placed = UiDrawData::default();
    placed.append_translated(&source, [30.0, 50.0], 0.5);
    let moved = only_border(&placed);
    assert_eq!(moved.rect[0], original.rect[0] + 30.0);
    assert_eq!(moved.rect[1], original.rect[1] + 50.0);
    assert_eq!(moved.tint[3], original.tint[3] * 0.5);
    assert_eq!(placed.paint_order, source.paint_order);

    // A cleared list keeps its key bucket and refills it from zero.
    placed.clear_preserving_capacity();
    placed.append_translated(&source, [0.0, 0.0], 1.0);
    assert_eq!(only_border(&placed), original);
}
