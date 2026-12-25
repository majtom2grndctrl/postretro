// Headless safety net for the MULTI-LAYER text compositing path — the GPU half
// of the modal-stack text invariant that plain `cargo test` (no GPU) cannot see.
//
// Regression / invariant under test: `render_frame_indirect` historically looped
// `UiPass::encode` ONCE PER modal-stack layer. Each encode reused glyphon's
// internal vertex buffer at offset 0, so an UPPER layer's glyphs clobbered the
// LOWER layer's text. The single-`UiComposition` encode boundary made the
// per-layer loop unrepresentable on the production surface: `encode` now consumes
// ONE whole-frame composition and prepares disjoint buffers for its text spans.
// This test drives the REAL retained gameplay text path (two independently-retained
// `UiDrawData` trees, exactly the modal-stack shape) through that single composed
// encode, reads the offscreen target back, and asserts the lower layer still
// carries ITS OWN text (S0), not the upper layer's (S1).
//
// Discrimination, not exactness: AA glyph rasterization differs per backend, so a
// committed PNG would be backend-fragile (the `splash_golden_test` rationale). We
// instead assert STRUCTURAL ink coverage. S0 and S1 are chosen with deliberately
// different ink footprints — S0 a short run, S1 a long run — so the lower band's
// ink mass discriminates "this is S0" from "this is S1" robustly across backends.
// The `lower < 0.6 * upper` band-ink ratio is the load-bearing discriminator: if
// the clobber is reintroduced, the lower band picks up S1's heavy ink and the
// ratio assertion fails.
//
// Self-skips when no GPU adapter is present (headless CI) — never fails CI for
// adapter absence (testing_guide §3).
//
// See: context/lib/testing_guide.md §3, context/lib/ui.md

use super::descriptor::{AnchoredTree, ColorValue, TextWidget, Widget};
use super::layout::Anchor;
use super::theme::UiTheme;
use super::tree::{ImageSizes, UiDrawData};
use super::{UiComposition, UiInstance, UiPass, UiText};
use crate::render::gpu_test_harness::{GpuCtx, Readback, read_texture_rgba8_staged, try_init_gpu};
use crate::render::uploads::UploadQueue;

/// Offscreen target = the EXACT 1280x720 logical-reference canvas. At this size
/// `layout::device_scale` is 1.0 and the logical canvas is the target, so a `TopLeft`
/// anchored tree's `offset` maps 1:1 to device pixels and `font_size` is its
/// device size. That makes the per-band scan geometry below predictable instead of
/// depending on a sub-1.0 scale (the `splash_golden_test` 1:1 rationale). 1280*4 =
/// 5120 bytes/row already meets `COPY_BYTES_PER_ROW_ALIGNMENT`; readback de-pads
/// generically regardless.
const TARGET_W: u32 = 1280;
const TARGET_H: u32 = 720;

/// The two layers' text. Disjoint ink footprints so a per-band ink-mass scan
/// discriminates which string painted a band:
///
/// - S0 (bottom): a short run — little ink.
/// - S1 (top): a long run — much more ink.
///
/// Under the historical clobber the bottom band would render S1's glyphs (heavy
/// ink) instead of S0's, so the bottom-band ink mass jumps from ~S0 to ~S1.
const S0: &str = "HP";
const S1: &str = "AMMO RESERVE 9999 // OVERDRIVE ENGAGED 0123456789 0123456789";

/// Each single-text-node tree is `TopLeft`-anchored, so its `offset` is its
/// device-pixel top-left (scale 1.0, zero origin at 1280x720). The two offsets are
/// far apart vertically so neither band's glyphs spill into the other; layer 0
/// (S0) is the upper band on screen, layer 1 (S1) the lower band — "lower/upper"
/// here is z-order (stack index), not y. What matters: the two device-pixel text
/// regions DO NOT overlap.
const S0_OFFSET: [f32; 2] = [80.0, 120.0];
const S1_OFFSET: [f32; 2] = [80.0, 420.0];
const FONT_SIZE: f32 = 48.0;

/// Vertical band (inclusive y range, device px) each layer's text occupies on the
/// readback: the offset top plus the ~`FONT_SIZE * LINE_HEIGHT_FACTOR` (≈60px) line
/// box, with a small pad. The scan stays inside these bands so cross-band bleed
/// can't contaminate the ink measurement, and they are disjoint by construction.
const S0_BAND: (u32, u32) = (115, 195);
const S1_BAND: (u32, u32) = (415, 495);
const LOWER_VISIBLE_OFFSET: [f32; 2] = [80.0, 270.0];
const LOWER_VISIBLE_BAND: (u32, u32) = (265, 345);
const OCCLUDED_TEXT_OFFSET: [f32; 2] = [80.0, 120.0];
const OCCLUDED_TEXT_BAND: (u32, u32) = (115, 195);

/// A single-`text`-node tree placed at `offset` from the top-left, rendering
/// `content`. Literal white text — no bind needed; the assertion is over drawn
/// glyph coverage, and white maximizes contrast against the black clear.
fn text_tree(content: &str, offset: [f32; 2]) -> AnchoredTree {
    AnchoredTree {
        anchor: Anchor::TopLeft,
        offset,
        root: Widget::Text(TextWidget {
            content: content.into(),
            font_size: FONT_SIZE,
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
        }),
        capture_mode: super::descriptor::CaptureMode::Passthrough,
        initial_focus: None,
        text_entry_target: None,
        accessible_name: None,
        role: None,
        restore_on_return: None,
        background: None,
    }
}

/// A stack entry for `tree`; the owner does not affect drawing.
fn layer_entry(tree: AnchoredTree) -> postretro_ui::UiTreeEntry {
    postretro_ui::UiTreeEntry {
        name: "layer".into(),
        tier: postretro_ui::modal_stack::ScopeTier::Engine,
        capture_mode: tree.capture_mode,
        descriptor: tree,
        on_commit: None,
    }
}

/// Lay both layers out through the pass's RETAINED gameplay path — layer 0
/// (bottom) then layer 1 (top) against ONE `UiPass`, so each is independently
/// retained under its own stack index. This is the exact modal-stack shape the
/// production gameplay path produces. Returns the two owned `UiDrawData` in
/// bottom→top order.
fn layout_two_layers(
    pass: &mut UiPass,
    font_system: &mut postretro_ui::text::FontSystem,
) -> [UiDrawData; 2] {
    let viewport = [TARGET_W, TARGET_H];
    let theme = UiTheme::engine_default();
    let images = ImageSizes::new();
    let slots = std::collections::HashMap::new();
    let cells = super::tree::CellValues::new();

    let lower = pass.layout_gameplay_tree(
        font_system,
        0,
        &layer_entry(text_tree(S0, S0_OFFSET)),
        viewport,
        &images,
        0,
        &slots,
        &cells,
        &theme,
        0,
        postretro_ui::tree::TweenClock::easing(0.0),
        postretro_ui::tree::ScrollInput::default(),
    );
    let upper = pass.layout_gameplay_tree(
        font_system,
        1,
        &layer_entry(text_tree(S1, S1_OFFSET)),
        viewport,
        &images,
        0,
        &slots,
        &cells,
        &theme,
        0,
        postretro_ui::tree::TweenClock::easing(0.0),
        postretro_ui::tree::ScrollInput::default(),
    );
    [lower, upper]
}

/// A fresh offscreen `Rgba8UnormSrgb` render target + its view. Same format
/// family the live surface uses, so glyphon's sRGB atlas blend matches.
fn make_target(ctx: &GpuCtx) -> (wgpu::Texture, wgpu::TextureView) {
    let format = wgpu::TextureFormat::Rgba8UnormSrgb;
    let target = ctx.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("multi_layer_text offscreen target"),
        size: wgpu::Extent3d {
            width: TARGET_W,
            height: TARGET_H,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = target.create_view(&wgpu::TextureViewDescriptor::default());
    (target, view)
}

/// The PRODUCTION path: fold both retained layers into ONE `UiComposition` and
/// encode it ONCE. Each layer's text span owns its own retained glyphon buffer,
/// so the lower layer's text survives.
fn render_single_composition(ctx: &GpuCtx) -> Readback {
    let format = wgpu::TextureFormat::Rgba8UnormSrgb;
    let mut pass = UiPass::new(&ctx.device, &ctx.queue, format);
    let mut font_system = postretro_ui::text::build_font_system();
    let (target, view) = make_target(ctx);

    let layers = layout_two_layers(&mut pass, &mut font_system);
    let white = pass.white_bind_group().clone();
    let images = super::UiImageRegistry::default();
    // The text-only drivers carry no image nodes, so the image branch of
    // `from_layer_draws` is unexercised — an empty registry suffices.
    let composition = UiComposition::from_layer_draws(&layers, &white, &images);

    let mut encoder = ctx
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("multi_layer_text single-composition encoder"),
        });
    let uploads = UploadQueue::new(&ctx.device, ctx.queue.clone(), true);
    let stats = pass.encode(
        &mut font_system,
        &ctx.device,
        &uploads,
        &mut encoder,
        &view,
        [TARGET_W, TARGET_H],
        wgpu::LoadOp::Clear(wgpu::Color::BLACK),
        &composition,
        Default::default(),
    );

    let expected_writes = 1
        + composition
            .batches
            .iter()
            .filter(|batch| !batch.instances.is_empty())
            .count()
        + composition
            .ring_batches
            .iter()
            .filter(|batch| !batch.instances.is_empty())
            .count();
    // Both layers' text is bare, so it takes the default shadow.
    assert!(stats.shadow_uploads > 0);
    assert_eq!(
        uploads.counts().writes,
        expected_writes as u64 + u64::from(stats.shadow_uploads)
    );
    read_texture_rgba8_staged(ctx, &uploads, &target, TARGET_W, TARGET_H, encoder)
}

fn render_cross_layer_panel(ctx: &GpuCtx, alpha: f32) -> Readback {
    let format = wgpu::TextureFormat::Rgba8UnormSrgb;
    let mut pass = UiPass::new(&ctx.device, &ctx.queue, format);
    let mut font_system = postretro_ui::text::build_font_system();
    let (target, view) = make_target(ctx);

    let mut lower = UiDrawData::default();
    lower.texts.push(UiText::new(
        "LOWER SHOULD BE COVERED",
        OCCLUDED_TEXT_OFFSET,
        FONT_SIZE,
        [255, 255, 255, 255],
        postretro_ui::text::FaceRequest::regular(postretro_ui::text::UI_FONT_FAMILY),
    ));
    lower.texts.push(UiText::new(
        "LOWER SURVIVES",
        LOWER_VISIBLE_OFFSET,
        FONT_SIZE,
        [255, 255, 255, 255],
        postretro_ui::text::FaceRequest::regular(postretro_ui::text::UI_FONT_FAMILY),
    ));

    let mut upper = UiDrawData::default();
    upper.quads.push(UiInstance::panel(
        [0.0, 105.0, TARGET_W as f32, 110.0],
        [1.0, 0.0, 0.0, alpha],
        [0.0; 4],
    ));
    upper.texts.push(UiText::new(
        S1,
        S1_OFFSET,
        FONT_SIZE,
        [255, 255, 255, 255],
        postretro_ui::text::FaceRequest::regular(postretro_ui::text::UI_FONT_FAMILY),
    ));

    let layers = [lower, upper];
    let white = pass.white_bind_group().clone();
    let images = super::UiImageRegistry::default();
    let composition = UiComposition::from_layer_draws(&layers, &white, &images);

    let mut encoder = ctx
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("multi_layer_text occlusion encoder"),
        });
    let uploads = UploadQueue::new(&ctx.device, ctx.queue.clone(), true);
    pass.encode(
        &mut font_system,
        &ctx.device,
        &uploads,
        &mut encoder,
        &view,
        [TARGET_W, TARGET_H],
        wgpu::LoadOp::Clear(wgpu::Color::BLACK),
        &composition,
        Default::default(),
    );

    let expected_writes = 1
        + composition
            .batches
            .iter()
            .filter(|batch| !batch.instances.is_empty())
            .count()
        + composition
            .ring_batches
            .iter()
            .filter(|batch| !batch.instances.is_empty())
            .count();
    assert_eq!(uploads.counts().writes, expected_writes as u64);
    read_texture_rgba8_staged(ctx, &uploads, &target, TARGET_W, TARGET_H, encoder)
}

fn render_cross_layer_occlusion(ctx: &GpuCtx) -> Readback {
    render_cross_layer_panel(ctx, 1.0)
}

fn render_cross_layer_translucent_overlay(ctx: &GpuCtx) -> Readback {
    render_cross_layer_panel(ctx, 0.5)
}

/// Count "inked" pixels (meaningfully brighter than the black clear) within a
/// horizontal band `[y0, y1]`. White glyphs over a black clear, so any channel
/// rising above the threshold marks glyph coverage. This is the structural ink
/// signature each band carries — heavy for the long run (S1), light for the short
/// run (S0).
fn band_ink(rb: &Readback, y0: u32, y1: u32) -> u32 {
    const INK_THRESHOLD: u8 = 48;
    let mut count = 0;
    for y in y0..=y1.min(rb.height - 1) {
        for x in 0..rb.width {
            let p = rb.at(x, y);
            if p[0] > INK_THRESHOLD || p[1] > INK_THRESHOLD || p[2] > INK_THRESHOLD {
                count += 1;
            }
        }
    }
    count
}

fn band_non_red_ink(rb: &Readback, y0: u32, y1: u32) -> u32 {
    const INK_THRESHOLD: u8 = 48;
    let mut count = 0;
    for y in y0..=y1.min(rb.height - 1) {
        for x in 0..rb.width {
            let p = rb.at(x, y);
            if p[1] > INK_THRESHOLD || p[2] > INK_THRESHOLD {
                count += 1;
            }
        }
    }
    count
}

/// The single-composition production path keeps EACH layer's own text: the lower
/// band carries S0's ink signature (not S1's), the upper band carries S1's, and
/// the two bands differ. This is the safety net the historical per-layer encode
/// loop would fail.
#[test]
fn single_composition_keeps_each_layer_text() {
    let Some(ctx) = try_init_gpu() else {
        eprintln!("[multi_layer_text_golden_test] skipping: no GPU adapter available");
        return;
    };

    let rb = render_single_composition(&ctx);

    let lower = band_ink(&rb, S0_BAND.0, S0_BAND.1);
    let upper = band_ink(&rb, S1_BAND.0, S1_BAND.1);

    // (a) The lower band differs from background — S0's glyphs drew.
    assert!(
        lower > 0,
        "lower band has no ink — layer 0's text (S0) did not render",
    );
    // The upper band also drew (the long run S1).
    assert!(
        upper > 0,
        "upper band has no ink — layer 1's text (S1) did not render"
    );

    // (b) The two bands differ — each carries its own (differently-sized) run.
    assert_ne!(
        lower, upper,
        "the two bands have identical ink ({lower}) — layers did not render distinct text",
    );

    // (c) The lower band's coverage signature is S0's, not S1's. S1 is a much
    // longer run, so the upper band's ink dwarfs the lower's. If the lower band
    // had been clobbered with S1, the two bands would carry COMPARABLE (heavy)
    // ink. We assert the lower band's ink is well below the upper's — the
    // discriminating signature of "this is the short run S0".
    assert!(
        (lower as f32) < (upper as f32) * 0.6,
        "lower band ink ({lower}) is not clearly lighter than upper ({upper}) — \
         the lower layer may have been clobbered with S1's glyphs (S0 should be the \
         short run, far less ink than the long run S1)",
    );
}

// Regression: flattening all layer text after all layer quads let lower-layer
// text draw over a top modal's panel/backdrop.
#[test]
fn upper_layer_panel_occludes_lower_layer_text_without_losing_other_text() {
    let Some(ctx) = try_init_gpu() else {
        eprintln!("[multi_layer_text_golden_test] skipping: no GPU adapter available");
        return;
    };

    let rb = render_cross_layer_occlusion(&ctx);

    let hidden_non_red = band_non_red_ink(&rb, OCCLUDED_TEXT_BAND.0, OCCLUDED_TEXT_BAND.1);
    assert!(
        hidden_non_red < 8,
        "lower-layer text leaked over the upper red panel: {hidden_non_red} non-red ink pixels",
    );

    let lower_visible = band_ink(&rb, LOWER_VISIBLE_BAND.0, LOWER_VISIBLE_BAND.1);
    assert!(
        lower_visible > 0,
        "uncovered lower-layer text did not render through the coordinated prepare path",
    );

    let upper = band_ink(&rb, S1_BAND.0, S1_BAND.1);
    assert!(
        upper > 0,
        "upper-layer text did not render through the coordinated prepare path",
    );
}

// Regression: translucent upper quads used the opaque depth-writing path, so
// lower-layer text failed depth and contributed nothing through the overlay.
#[test]
fn translucent_upper_layer_panel_does_not_hard_erase_lower_layer_text() {
    let Some(ctx) = try_init_gpu() else {
        eprintln!("[multi_layer_text_golden_test] skipping: no GPU adapter available");
        return;
    };

    let rb = render_cross_layer_translucent_overlay(&ctx);

    let hidden_non_red = band_non_red_ink(&rb, OCCLUDED_TEXT_BAND.0, OCCLUDED_TEXT_BAND.1);
    assert!(
        hidden_non_red > 0,
        "lower-layer text contributed no ink through the translucent upper panel",
    );
}
