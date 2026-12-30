// Layout of snapped text: boxes follow the letters as drawn at every
// resolution, so a resize measures every text again.
//
// See: context/lib/ui.md §1

use super::super::presentation_layout::PresentationTemplateLayout;
use super::common::*;
use crate::layout::device_scale;
use crate::text::{FontSystem, build_embedded_font_system, shape_text};

const FHD: [u32; 2] = [1920, 1080];
const QHD: [u32; 2] = [2560, 1440];
const UHD: [u32; 2] = [3840, 2160];
/// Below the threshold at 1080p and above it at 1440p and 4K, where the
/// rounded advances give the line different widths.
const LOGICAL_SIZE: f32 = 17.0;
const LINE: &str = "Power loss on decks 1, 2, 3, 4, 5 and 6. Report to the cooling tower through the lower corridor.";

fn mono_line() -> Widget {
    let Widget::Text(plain) = text(LINE, LOGICAL_SIZE) else {
        unreachable!("`text` builds a text widget");
    };
    Widget::Text(TextWidget {
        font: Some("mono".into()),
        ..plain
    })
}

/// A filled box around the line, as wide as the line or `width` logical px.
fn boxed_line(width: Option<f32>) -> Widget {
    let Widget::VStack(plain) = vstack(0.0, 0.0, Align::Center, vec![mono_line()]) else {
        unreachable!("`vstack` builds a stack");
    };
    Widget::VStack(ContainerWidget {
        fill: Some(ColorValue::Literal([1.0; 4])),
        width,
        ..plain
    })
}

/// Where everything landed: each text's position and size, and each box.
#[derive(Debug, PartialEq)]
struct Placed {
    texts: Vec<([f32; 2], f32)>,
    boxes: Vec<[f32; 4]>,
}

impl Placed {
    fn of(data: &UiDrawData) -> Self {
        let texts = data.texts.iter();
        let boxes = data.quads.instances.iter();
        Self {
            texts: texts.map(|text| (text.position, text.font_size)).collect(),
            boxes: boxes.map(|quad| quad.rect).collect(),
        }
    }
}

/// Resize one layout through every resolution and back, against a layout built
/// for each.
fn assert_resizes_like_a_fresh_build<L>(
    what: &str,
    build: impl Fn() -> L,
    lay_out: impl Fn(&mut L, [u32; 2], &mut FontSystem) -> UiDrawData,
) {
    let mut fonts = build_embedded_font_system();
    let mut resized = build();
    let mut widths = Vec::new();
    for device in [FHD, QHD, UHD, QHD, FHD, UHD, FHD] {
        let placed = Placed::of(&lay_out(&mut resized, device, &mut fonts));
        let fresh = Placed::of(&lay_out(&mut build(), device, &mut fonts));
        assert_eq!(placed, fresh, "{what} at {device:?}");
        widths.push(placed.boxes[0][2] / device_scale(device));
    }
    // The fixture must expose stale layout even after the boxes snap to pixels.
    for (a, b) in [(0, 1), (1, 2), (2, 0)] {
        let apart = (widths[a] - widths[b]).abs();
        assert!(apart > 1.0, "{what}: the resolutions tell apart {widths:?}");
    }
}

#[test]
fn a_resized_tree_lays_out_as_one_built_at_that_size() {
    let build = || {
        // Centered, so the line's width moves it as well as its box.
        let tree = AnchoredTree {
            anchor: Anchor::Center,
            ..anchored(boxed_line(None))
        };
        UiTree::from_descriptor(&tree, &theme())
    };
    assert_resizes_like_a_fresh_build("a one-shot tree", build, |tree, device, fonts| {
        tree.build_draw_data(device, fonts, &no_images(), &no_slots())
    });
    assert_resizes_like_a_fresh_build("a retained tree", build, |tree, device, fonts| {
        let (images, slots, cells) = (no_images(), no_slots(), no_cells());
        tree.build_draw_data_retained(device, fonts, &images, &slots, &cells, 0.0)
    });
}

#[test]
fn a_resized_presentation_template_lays_out_as_one_built_at_that_size() {
    assert_resizes_like_a_fresh_build(
        "a template",
        || PresentationTemplateLayout::from_widget(&boxed_line(None), &theme()),
        |layout, device, fonts| {
            layout.build_draw_data(device, fonts, &no_images(), 0, &no_cells(), 0.0)
        },
    );
}

#[test]
fn a_centered_space_grotesk_line_draws_in_the_middle_of_its_box() {
    let tree = anchored(boxed_line(Some(900.0)));
    let mut fonts = build_embedded_font_system();
    for device in [FHD, QHD, UHD] {
        let data = UiTree::from_descriptor(&tree, &theme()).build_draw_data(
            device,
            &mut fonts,
            &no_images(),
            &no_slots(),
        );
        let ([line], [container]) = (&data.texts[..], &data.quads.instances[..]) else {
            panic!("one line in one box");
        };
        let shaped = shape_text(&mut fonts, LINE, line.font_size, line.face(), None);
        let run = shaped.layout_runs().next().expect("one line");
        let drawn: f32 = run.glyphs.iter().map(|glyph| glyph.w).sum();
        let [left, _, width, _] = container.rect;
        let off = (line.position[0] + drawn / 2.0) - (left + width / 2.0);
        let off = off / device_scale(device);
        assert!(off.abs() <= 1.0, "{off} logical px off at {device:?}");
    }
}
