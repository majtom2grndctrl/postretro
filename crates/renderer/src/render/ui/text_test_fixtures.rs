// What the UI text tests share: a pass driven frame by frame into a readable
// target, builders for texts and screens, and pixel comparisons.
//
// Positions, sizes and shadow lengths are device pixels, the space `UiText`
// arrives in after UI scaling.
//
// See: context/lib/ui.md §5

use postretro_scripting_core::data_descriptors::FontFamilyFiles;
use postretro_ui::descriptor::{AnchoredTree, CaptureMode, ColorValue, TextWidget, Widget};
use postretro_ui::layout::Anchor;
use postretro_ui::modal_stack::ScopeTier;
use postretro_ui::text::{FaceRequest, FontSystem, UI_FONT_FAMILY};
use postretro_ui::theme::UiTheme;
use postretro_ui::{UiText, UiTextShadow, UiTreeEntry};

use super::text::UiTextRenderer;
use super::tree::UiDrawData;
use super::{TextPrepareStats, UiComposition, UiImageRegistry, UiInstance, UiPass};
use crate::render::gpu_test_harness::{
    GpuCtx, Readback, read_texture_rgba8_staged, try_init_gpu_with_limits,
};
use crate::render::uploads::UploadQueue;

pub(super) const W: u32 = 256;
pub(super) const H: u32 = 192;
pub(super) const SIZE: f32 = 24.0;
pub(super) const SHADOW: UiTextShadow = UiTextShadow {
    color: [0.0, 0.0, 0.0, 0.9],
    outline: 1.0,
    blur: 4.0,
    offset: [0.0, 0.0],
    strength: 1.6,
};
pub(super) const WHITE: [f32; 4] = [1.0; 4];
pub(super) const BLACK: [u8; 4] = [0, 0, 0, 255];

/// The HUD screen's four rows, no letter twice.
pub(super) const LETTERS: [&str; 4] = ["ABCDEFGHIJ", "KLMNOPQRST", "UVWXYZabde", "0123456789"];
/// 18 logical px at 4K's UI scale of 3.
pub(super) const HUD_SIZE: f32 = 54.0;

pub(super) fn text(content: &str, position: [f32; 2], font_size: f32) -> UiText {
    UiText::new(
        content,
        position,
        font_size,
        [255; 4],
        FaceRequest::regular(UI_FONT_FAMILY),
    )
}

/// One layer's paint stream, in order.
pub(super) enum Item {
    Text(UiText),
    Panel([f32; 4], [f32; 4]),
}

pub(super) fn layer(items: Vec<Item>) -> UiDrawData {
    let mut draw = UiDrawData::default();
    for item in items {
        match item {
            Item::Text(t) => draw.push_text(t),
            Item::Panel(rect, color) => draw.push_quad(UiInstance::panel(rect, color, [0.0; 4])),
        }
    }
    draw
}

pub(super) fn styled(text: UiText, shadow: UiTextShadow) -> UiText {
    UiText {
        shadow: Some(shadow),
        ..text
    }
}

pub(super) fn shadowed(content: &str, x: f32, y: f32) -> UiText {
    styled(text(content, [x, y], SIZE), SHADOW)
}

/// `texts` in one run over a panel that covers the target.
pub(super) fn over(color: [f32; 4], texts: impl IntoIterator<Item = UiText>) -> UiDrawData {
    let mut items = vec![Item::Panel([0.0, 0.0, 256.0, 256.0], color)];
    items.extend(texts.into_iter().map(Item::Text));
    layer(items)
}

pub(super) fn pixels(rb: &Readback) -> impl Iterator<Item = (u32, u32, [u8; 4])> + '_ {
    (0..rb.height).flat_map(move |y| (0..rb.width).map(move |x| (x, y, rb.at(x, y))))
}

pub(super) fn darkest(rb: &Readback) -> u8 {
    pixels(rb)
        .map(|(_, _, p)| p[0])
        .min()
        .expect("a target has pixels")
}

pub(super) fn count_where(rb: &Readback, keep: impl Fn(u32, u32, [u8; 4]) -> bool) -> usize {
    pixels(rb).filter(|&(x, y, p)| keep(x, y, p)).count()
}

/// Register the dev content's Chakra Petch `file` as every weight and style of
/// "Titles".
pub(super) fn register_titles(fonts: &mut FontSystem, file: &str) {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../content/dev/fonts/chakra-petch");
    assert!(fonts.register_mod_family(&root, "Titles", &FontFamilyFiles::single(file)));
}

/// A white text with nothing else authored. `font_size` is in logical pixels.
pub(super) fn text_widget(content: &str, font_size: f32) -> TextWidget {
    TextWidget {
        content: content.into(),
        font_size,
        color: ColorValue::Literal(WHITE),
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
    }
}

/// `root` as a passive HUD tree.
pub(super) fn hud_entry(anchor: Anchor, offset: [f32; 2], root: Widget) -> UiTreeEntry {
    let descriptor = AnchoredTree {
        anchor,
        offset,
        root,
        capture_mode: CaptureMode::Passthrough,
        initial_focus: None,
        text_entry_target: None,
        accessible_name: None,
        role: None,
        restore_on_return: None,
        background: None,
    };
    UiTreeEntry {
        name: "hud".into(),
        tier: ScopeTier::Engine,
        capture_mode: descriptor.capture_mode,
        descriptor,
        on_commit: None,
    }
}

/// One pass driven frame after frame, as the windowed path drives it: encode
/// into the same target, submit, `mark_submitted`.
pub(super) struct Rig {
    pub(super) ctx: GpuCtx,
    pub(super) pass: UiPass,
    pub(super) font_system: postretro_ui::text::FontSystem,
    pub(super) size: [u32; 2],
    /// What `frame` clears to.
    pub(super) clear: wgpu::Color,
    /// Reused while `size` holds, as the UI layer is, so a frame that failed
    /// to clear would show the last frame's pixels.
    target: Option<([u32; 2], wgpu::Texture)>,
}

pub(super) struct Frame {
    pub(super) stats: TextPrepareStats,
    pub(super) prepared: Vec<(usize, usize)>,
    pub(super) prepare_counts: Vec<((usize, usize), u8)>,
    pub(super) pixels: Readback,
}

impl Rig {
    pub(super) fn new(ctx: GpuCtx) -> Self {
        let pass = UiPass::new(&ctx.device, &ctx.queue, wgpu::TextureFormat::Rgba8UnormSrgb);
        Self {
            ctx,
            pass,
            font_system: postretro_ui::text::build_font_system(),
            size: [W, H],
            clear: wgpu::Color::BLACK,
            target: None,
        }
    }

    pub(super) fn frame(&mut self, layers: &[UiDrawData]) -> Frame {
        if self
            .target
            .as_ref()
            .is_none_or(|(size, _)| *size != self.size)
        {
            self.target = Some((self.size, make_target(&self.ctx, self.size)));
        }
        let (_, target) = self.target.as_ref().expect("target created above");
        let (stats, pixels) = encode_over(
            self.clear,
            &self.ctx,
            &mut self.pass,
            &mut self.font_system,
            target,
            self.size,
            layers,
        );
        self.pass.mark_submitted();
        Frame {
            stats,
            prepared: self.pass.text_prepared_spans_for_test(),
            prepare_counts: self.pass.text_prepare_counts_for_test(),
            pixels,
        }
    }

    /// Lay `entry` out through the retained tree of the bottom modal layer, with
    /// no slots, at a clock that stands still.
    pub(super) fn lay_out(
        &mut self,
        entry: &UiTreeEntry,
        theme: &UiTheme,
        theme_generation: u64,
    ) -> UiDrawData {
        self.pass.layout_gameplay_tree(
            &mut self.font_system,
            0,
            entry,
            self.size,
            &super::tree::ImageSizes::new(),
            0,
            &Default::default(),
            &super::tree::CellValues::new(),
            theme,
            theme_generation,
            postretro_ui::tree::TweenClock::easing(0.0),
            postretro_ui::tree::ScrollInput::default(),
        )
    }

    pub(super) fn text(&mut self) -> &mut UiTextRenderer {
        self.pass.text_for_test()
    }

    /// Draw from a letter atlas that starts as glyphon makes it.
    pub(super) fn start_letter_atlas_small(&mut self) {
        let format = wgpu::TextureFormat::Rgba8UnormSrgb;
        self.pass.text_for_test().start_letter_atlas_small_for_test(
            &self.ctx.device,
            &self.ctx.queue,
            format,
        );
    }

    /// Put a letter-atlas placeholder of `size` in use until the next trim.
    pub(super) fn hold_atlas_placeholder(&mut self, size: u32) {
        let text = self.pass.text_for_test();
        text.hold_atlas_placeholder_for_test(&self.ctx.device, &self.ctx.queue, size);
    }

    /// The same composition through a fresh pass: no retained span, no
    /// retained atlas. Equal pixels mean nothing the gate skipped went stale.
    pub(super) fn reference(&self, layers: &[UiDrawData]) -> Readback {
        let mut pass = UiPass::new(
            &self.ctx.device,
            &self.ctx.queue,
            wgpu::TextureFormat::Rgba8UnormSrgb,
        );
        let mut font_system = postretro_ui::text::build_font_system();
        let target = make_target(&self.ctx, self.size);
        encode_and_read(
            &self.ctx,
            &mut pass,
            &mut font_system,
            &target,
            self.size,
            layers,
        )
        .1
    }

    pub(super) fn assert_matches_reference(
        &self,
        frame: &Frame,
        layers: &[UiDrawData],
        what: &str,
    ) {
        let reference = self.reference(layers);
        let differing = differing_pixels(&frame.pixels, &reference);
        assert_eq!(
            differing, 0,
            "{what}: {differing} pixels differ from a fresh pass's render of the same composition",
        );
    }
}

pub(super) fn make_target(ctx: &GpuCtx, size: [u32; 2]) -> wgpu::Texture {
    ctx.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("UI text test target"),
        size: wgpu::Extent3d {
            width: size[0],
            height: size[1],
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    })
}

pub(super) fn encode_and_read(
    ctx: &GpuCtx,
    pass: &mut UiPass,
    font_system: &mut postretro_ui::text::FontSystem,
    target: &wgpu::Texture,
    size: [u32; 2],
    layers: &[UiDrawData],
) -> (TextPrepareStats, Readback) {
    let clear = wgpu::Color::BLACK;
    encode_over(clear, ctx, pass, font_system, target, size, layers)
}

fn encode_over(
    clear: wgpu::Color,
    ctx: &GpuCtx,
    pass: &mut UiPass,
    font_system: &mut postretro_ui::text::FontSystem,
    target: &wgpu::Texture,
    size: [u32; 2],
    layers: &[UiDrawData],
) -> (TextPrepareStats, Readback) {
    let view = target.create_view(&wgpu::TextureViewDescriptor::default());
    let white = pass.white_bind_group().clone();
    let images = UiImageRegistry::default();
    let composition = UiComposition::from_layer_draws(layers, &white, &images);
    let mut encoder = ctx
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("UI text test encoder"),
        });
    let uploads = UploadQueue::new(&ctx.device, ctx.queue.clone(), true);
    let stats = pass.encode(
        font_system,
        &ctx.device,
        &uploads,
        &mut encoder,
        &view,
        size,
        wgpu::LoadOp::Clear(clear),
        &composition,
        Default::default(),
    );
    let pixels = read_texture_rgba8_staged(ctx, &uploads, target, size[0], size[1], encoder);
    (stats, pixels)
}

pub(super) fn differing_pixels(a: &Readback, b: &Readback) -> usize {
    assert_eq!((a.width, a.height), (b.width, b.height));
    a.pixels
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.pixels.as_chunks::<4>().0)
        .filter(|(x, y)| x != y)
        .count()
}

/// A rig whose letter atlas stays at glyphon's first 256 px, which the device
/// limit keeps it from outgrowing.
pub(super) fn pinned_atlas_rig() -> Option<Rig> {
    const LIMIT: u32 = 256;
    let limits = wgpu::Limits {
        max_texture_dimension_2d: LIMIT,
        ..wgpu::Limits::default()
    };
    let mut rig = Rig::new(try_init_gpu_with_limits(limits)?);
    // Target and depth target must fit the same limit as the atlas.
    rig.size = [LIMIT, LIMIT];
    Some(rig)
}

pub(super) fn assert_close(a: &Readback, b: &Readback, tolerance: u8, what: &str) {
    let apart = count_where(a, |x, y, p| {
        let other = b.at(x, y);
        (0..4).any(|c| p[c].abs_diff(other[c]) > tolerance)
    });
    assert_eq!(
        apart, 0,
        "{what}: {apart} pixels differ by over {tolerance}"
    );
}

/// How much of the white behind it a pixel lost, in linear light.
pub(super) fn shade(pixel: [u8; 4]) -> f64 {
    let c = f64::from(pixel[0]) / 255.0;
    1.0 - if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// Whole 4K screens of text, `size_base` device px high.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Screen {
    /// The 40-letter HUD screen.
    Hud40,
    /// 1,000 letters in 20 rows of 50, a long mission tracker.
    Tracker1000,
    /// 300 different letter-and-size pairs, so none shares a mask.
    Distinct300,
    /// 30 damage numbers drifting upward, five changing value each frame.
    Damage,
}

impl Screen {
    pub(super) fn texts(
        self,
        size_base: f32,
        step: u32,
        shadow: Option<UiTextShadow>,
    ) -> Vec<UiText> {
        let line = |content: String, x: f32, y: f32, size: f32| UiText {
            shadow,
            ..text(&content, [x, y], size)
        };
        let printable: Vec<char> = ('!'..='~').collect();
        match self {
            Screen::Hud40 => LETTERS
                .iter()
                .enumerate()
                .map(|(row, s)| line((*s).into(), 120.0, 120.0 + 90.0 * row as f32, size_base))
                .collect(),
            Screen::Tracker1000 => (0..20)
                .map(|row| {
                    let s: String = (0..50)
                        .map(|c| printable[(row * 50 + c) % printable.len()])
                        .collect();
                    line(s, 120.0, 60.0 + 100.0 * row as f32, size_base)
                })
                .collect(),
            Screen::Distinct300 => (0..6)
                .map(|row| {
                    let s: String = printable.iter().skip(row % 2 * 40).take(50).collect();
                    line(
                        s,
                        60.0,
                        100.0 + 300.0 * row as f32,
                        size_base + 4.0 * row as f32,
                    )
                })
                .collect(),
            Screen::Damage => (0..30u32)
                .map(|i| {
                    let value = if i < 5 {
                        100 + (step * 7 + i * 13) % 900
                    } else {
                        100 + i * 29
                    };
                    let x = 200.0 + 340.0 * (i % 10) as f32;
                    let y = 1500.0 - 400.0 * (i / 10) as f32 - (step % 60) as f32 * 3.25;
                    line(value.to_string(), x, y, size_base)
                })
                .collect(),
        }
    }
}
