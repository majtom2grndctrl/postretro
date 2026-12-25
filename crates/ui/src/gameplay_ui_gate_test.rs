// Hard-gate CPU assertion for the gameplay UI path.
//
// The renderer's gameplay path (`render_frame_indirect` in `render/mod.rs`) lays
// the snapshot's descriptor tree out and decides whether to open the UI pass:
//   - no tree, or a tree that lays out empty -> EARLY-OUT, no `begin_render_pass`
//   - a tree that produces drawable output -> open the pass and record the batches
//
// This test pins that decision purely on the CPU by reproducing the same layout
// (`UiTree::build_draw_data`) + early-out predicate (`UiDrawData::is_empty`) the
// renderer uses, with a headless `FontSystem` for text measurement. It feeds a
// FIXTURE tree (not a real screen) per the plan, and covers the full new vocab —
// flex distribution, grid placement, measured text, anchoring on non-16:9, and
// integer pixel snapping — by asserting a representative composite tree produces a
// non-empty, well-snapped draw list. No GPU adapter, no wgpu call.
//
// CRITICAL: the early-out is gameplay-path-only. The boot splash is a separate
// renderer-owned pass (`BootSplashPass`) that always clears the swapchain, so
// this gate asserts ONLY the gameplay predicate — it does not touch the splash.
//
// See: context/lib/ui.md

use super::UiReadSnapshot;
use super::descriptor::{
    Align, AnchoredTree, CaptureMode, ColorValue, ContainerWidget, GridWidget, ImageWidget,
    SpacingValue, TextWidget, Widget,
};
use super::layout::Anchor;
use super::theme::UiTheme;
use super::tree::{ImageSizes, UiDrawData, UiTree};

const EPS: f32 = 1e-3;

fn font_system() -> crate::text::FontSystem {
    crate::text::build_font_system()
}

/// Natural reference sizes for the fixture's image assets, threaded into the
/// measure seam so the grid's icon images size content-driven (32x32 each).
fn icon_sizes() -> ImageSizes {
    let mut sizes = ImageSizes::new();
    sizes.insert("ui/icon_a".to_string(), [32.0, 32.0]);
    sizes.insert("ui/icon_b".to_string(), [32.0, 32.0]);
    sizes
}

/// The gate-fixture trees carry no state bindings, so they resolve against an
/// empty slot map (the splash-style unbound path).
fn no_slots() -> std::collections::HashMap<String, postretro_entities::SlotValue> {
    std::collections::HashMap::new()
}

/// Reproduce the renderer's gameplay decision: lay `tree` out (when present) and
/// return the draw data only if it is non-empty — `None` is the early-out signal
/// (no `begin_render_pass`). Mirrors `render_frame_indirect`'s
/// `if let Some(tree) ... if !draw.is_empty() { encode }`.
fn gameplay_draw(tree: Option<&AnchoredTree>, device_size: [u32; 2]) -> Option<UiDrawData> {
    let tree = tree?;
    let mut ui = UiTree::from_descriptor(tree, &UiTheme::engine_default());
    let mut fs = font_system();
    let draw = ui.build_draw_data(device_size, &mut fs, &icon_sizes(), &no_slots());
    if draw.is_empty() { None } else { Some(draw) }
}

fn text(content: &str, font_size: f32) -> Widget {
    Widget::Text(TextWidget {
        content: content.into(),
        font_size,
        color: ColorValue::Literal([1.0, 1.0, 1.0, 1.0]),
        font: None,
        font_weight: None,
        font_style: None,
        bind: None,
        style_ranges: None,
        id: None,
        focus_neighbors: Default::default(),
        visible_when: None,
        role: None,
        mask: false,
        text_shadow: None,
    })
}

/// A representative gameplay fixture exercising the full new vocab: an outer
/// vstack (flex column) with a backdrop `fill` (so it emits a panel quad sized to
/// its content), holding an hstack row (flex row) of two measured text leaves and
/// a 2-column grid of content-sized images.
fn composite_fixture() -> AnchoredTree {
    AnchoredTree {
        anchor: Anchor::Center,
        offset: [0.0, 0.0],
        root: Widget::VStack(ContainerWidget {
            gap: SpacingValue::Literal(8.0),
            padding: SpacingValue::Literal(6.0),
            align: Align::Start,
            width: None,
            scroll: None,
            // Backdrop fill makes the outer container emit a panel quad sized to
            // its content (the canonical quad-producing path now that bare panels
            // have no intrinsic size).
            fill: Some(ColorValue::Literal([0.2, 0.3, 0.4, 1.0])),
            border: None,
            id: None,
            focus_neighbors: Default::default(),
            focus: None,
            local_state: None,
            visible_when: None,
            role: None,
            children: vec![
                Widget::HStack(ContainerWidget {
                    gap: SpacingValue::Literal(10.0),
                    padding: SpacingValue::Literal(0.0),
                    align: Align::Start,
                    width: None,
                    scroll: None,
                    fill: None,
                    border: None,
                    id: None,
                    focus_neighbors: Default::default(),
                    focus: None,
                    local_state: None,
                    visible_when: None,
                    role: None,
                    children: vec![text("HP 100", 24.0), text("ARMOR 50", 24.0)],
                }),
                Widget::Grid(GridWidget {
                    gap: SpacingValue::Literal(4.0),
                    padding: SpacingValue::Literal(0.0),
                    align: Align::Start,
                    cols: 2,
                    scroll: None,
                    id: None,
                    focus_neighbors: Default::default(),
                    focus: None,
                    visible_when: None,
                    role: None,
                    children: vec![
                        Widget::Image(ImageWidget {
                            asset: "ui/icon_a".into(),
                            width: None,
                            height: None,
                            id: None,
                            focus_neighbors: Default::default(),
                            label: None,
                            decorative: true,
                            visible_when: None,
                            role: None,
                        }),
                        Widget::Image(ImageWidget {
                            asset: "ui/icon_b".into(),
                            width: None,
                            height: None,
                            id: None,
                            focus_neighbors: Default::default(),
                            label: None,
                            decorative: true,
                            visible_when: None,
                            role: None,
                        }),
                    ],
                }),
            ],
        }),
        capture_mode: CaptureMode::Passthrough,
        initial_focus: None,
        text_entry_target: None,
        accessible_name: None,
        role: None,
        restore_on_return: None,
        background: None,
    }
}

#[test]
fn gameplay_path_builds_non_empty_draw_list_from_descriptor_tree() {
    // The renderer builds a non-empty UI draw list from a descriptor tree on the
    // gameplay path. The composite fixture must produce panel quads, image quads
    // (grouped by asset key), and measured text runs — the full vocab.
    let fixture = composite_fixture();
    let draw = gameplay_draw(Some(&fixture), [1280, 720]).expect("non-empty tree opens the pass");

    assert!(!draw.quads.is_empty(), "the sized panel produced a quad");
    assert_eq!(
        draw.images.len(),
        2,
        "two image batches (one per asset key)"
    );
    assert_eq!(draw.images[0].0, "ui/icon_a");
    assert_eq!(draw.images[1].0, "ui/icon_b");
    assert_eq!(draw.texts.len(), 2, "two measured text runs");

    // Measured text sizing: the two runs differ in content, so real shaping gives
    // them different device widths (not a glyph-count estimate). Re-derive the
    // run order is stable, just assert both runs carry their content through.
    assert_eq!(draw.texts[0].content, "HP 100");
    assert_eq!(draw.texts[1].content, "ARMOR 50");

    // Integer pixel snap: every quad rect component is a whole device pixel.
    for q in draw
        .quads
        .instances
        .iter()
        .chain(draw.images.iter().flat_map(|(_, l)| l.instances.iter()))
    {
        for v in q.rect {
            assert!(
                (v - v.round()).abs() <= EPS,
                "gameplay quad rect component {v} not snapped to a whole device pixel",
            );
        }
    }
}

/// Wrap a fixture descriptor in a passthrough modal-stack entry for the snapshot.
fn entry(descriptor: AnchoredTree) -> super::UiTreeEntry {
    super::UiTreeEntry {
        name: "fixture".to_string(),
        tier: crate::modal_stack::ScopeTier::Engine,
        capture_mode: CaptureMode::Passthrough,
        descriptor,
        on_commit: None,
    }
}

#[test]
fn snapshot_carries_gameplay_tree_as_the_content_contract() {
    // The generalized `UiReadSnapshot` carries the modal-stack `trees` (content
    // side); the renderer lays each out bottom→top. A default snapshot carries no
    // trees (the splash path and any no-UI frame), which the gameplay path
    // early-outs per layer.
    let default = UiReadSnapshot::default();
    assert!(default.trees.is_empty(), "default carries no trees");

    let snapshot = UiReadSnapshot::with_trees(
        vec![entry(composite_fixture())],
        std::collections::HashMap::new(),
        crate::tree::CellValues::new(),
        // This gate doesn't exercise tweening; a fixed synthetic time suffices.
        0.0,
        None,
    );
    let tree = &snapshot
        .trees
        .first()
        .expect("snapshot carries the gameplay tree")
        .descriptor;
    assert!(
        gameplay_draw(Some(tree), [1280, 720]).is_some(),
        "the snapshot's tree lays out to a non-empty draw list",
    );
}

#[test]
fn snapshot_default_time_is_zero() {
    // The fresh/splash default takes no time — inertness is structural. The
    // tween runtime reads `time_seconds`, so the default must pin to
    // `0.0` so an unfed snapshot eases nothing.
    let default = UiReadSnapshot::default();
    assert_eq!(default.time_seconds, 0.0, "default carries no frame time");
}

#[test]
fn with_trees_carries_the_passed_time() {
    // The gameplay constructor plumbs the deterministic, dt-accumulated frame
    // time straight onto the snapshot (stays `f64` end-to-end). A non-zero,
    // fractional value proves it is carried verbatim, not narrowed or reset.
    let t = 12.5_f64;
    let snapshot = UiReadSnapshot::with_trees(
        vec![entry(composite_fixture())],
        std::collections::HashMap::new(),
        crate::tree::CellValues::new(),
        t,
        None,
    );
    assert_eq!(
        snapshot.time_seconds, t,
        "with_trees carries the passed time onto the snapshot",
    );
}

#[test]
fn snapshot_preserves_tree_painter_order_bottom_to_top() {
    // The modal stack draws bottom→top: `trees[0]` is the bottom layer, the last
    // entry the top. The snapshot must preserve that ordering verbatim so the
    // renderer's per-layer loop composites in painter's order.
    let bottom = entry(composite_fixture());
    let mut top = entry(composite_fixture());
    top.name = "top".to_string();
    let snapshot = UiReadSnapshot::with_trees(
        vec![bottom, top],
        std::collections::HashMap::new(),
        crate::tree::CellValues::new(),
        0.0,
        None,
    );
    assert_eq!(snapshot.trees.len(), 2);
    assert_eq!(snapshot.trees[0].name, "fixture", "trees[0] is the bottom");
    assert_eq!(snapshot.trees[1].name, "top", "last entry is the top");
}

#[test]
fn empty_gameplay_tree_early_outs_the_ui_pass() {
    // No tree in the snapshot -> early-out (no `begin_render_pass`).
    assert!(
        gameplay_draw(None, [1280, 720]).is_none(),
        "absent gameplay tree must early-out the UI pass",
    );

    // A structurally-present but drawable-empty tree (a container with no drawing
    // descendants) also early-outs: it lays out to zero quads / zero text.
    let empty = AnchoredTree {
        anchor: Anchor::Center,
        offset: [0.0, 0.0],
        root: Widget::VStack(ContainerWidget {
            gap: SpacingValue::Literal(0.0),
            padding: SpacingValue::Literal(0.0),
            align: Align::Start,
            width: None,
            scroll: None,
            fill: None,
            border: None,
            id: None,
            focus_neighbors: Default::default(),
            focus: None,
            local_state: None,
            visible_when: None,
            role: None,
            children: vec![],
        }),
        capture_mode: CaptureMode::Passthrough,
        initial_focus: None,
        text_entry_target: None,
        accessible_name: None,
        role: None,
        restore_on_return: None,
        background: None,
    };
    let draw_empty = {
        let mut ui = UiTree::from_descriptor(&empty, &UiTheme::engine_default());
        let mut fs = font_system();
        ui.build_draw_data([1280, 720], &mut fs, &icon_sizes(), &no_slots())
    };
    assert!(
        draw_empty.is_empty(),
        "an empty container tree lays out to no drawable output",
    );
    assert!(
        gameplay_draw(Some(&empty), [1280, 720]).is_none(),
        "an empty-laying-out tree must early-out the UI pass",
    );
}

#[test]
fn gameplay_tree_stays_centered_on_non_16_9() {
    // A center-anchored fixture on a non-16:9 viewport moves to the backbuffer's
    // center rather than stretching. At 1280x1440 the scale stays 1.0 and the
    // logical canvas is the 1280x1440 backbuffer, so the same fixture's draw
    // moves down by 360 vs the 1280x720 result.
    let fixture = composite_fixture();
    let ref_draw = gameplay_draw(Some(&fixture), [1280, 720]).expect("non-empty");
    let tall = gameplay_draw(Some(&fixture), [1280, 1440]).expect("non-empty");

    // The first text run's y shifts down by half the extra height (360),
    // proving the whole tree centers on the backbuffer (scale stays 1.0, so x
    // is unchanged — uniform scale, not an x/y stretch).
    let dy = tall.texts[0].position[1] - ref_draw.texts[0].position[1];
    assert!(
        (dy - 360.0).abs() <= 1.0,
        "centered tree shifts down by 360px, got {dy}",
    );
    let dx = tall.texts[0].position[0] - ref_draw.texts[0].position[0];
    assert!(dx.abs() <= 1.0, "uniform scale: x unchanged, got dx {dx}");
}
