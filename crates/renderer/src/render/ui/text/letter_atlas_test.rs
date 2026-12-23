// Headless tests for the letter atlas's starting size. glyphon does not report
// its atlas's size. It does draw every custom glyph it holds again when it
// grows, so a probe glyph prepared ahead of the text counts the growths.
// See: context/lib/ui.md §5

use glyphon::Resolution;
use postretro_ui::UiText;

use super::*;
use crate::render::gpu_test_harness::{GpuCtx, Readback, gpu_or_skip, try_init_gpu_with_limits};
use crate::render::ui::pipelines::ui_depth_stencil_state;
use crate::render::ui::text::{shape_span, text_bounds};
use crate::render::ui::text_prepare_gate_test::{Item, Rig, layer, text};
use crate::render::ui::text_shadow_checkpoint::{HUD_SIZE, Screen};
use crate::render::ui::text_shadow_test::assert_close;

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
const VIEWPORT: [u32; 2] = [3840, 2160];
const PROBE: CustomGlyphId = 1;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Start {
    /// As the engine makes it.
    Large,
    /// As glyphon makes it.
    Small,
}

/// One atlas and one span, prepared as `prepare_spans` does but never trimmed.
struct Text<'a> {
    ctx: &'a GpuCtx,
    atlas: TextAtlas,
    renderer: TextRenderer,
    viewport: Viewport,
    fonts: postretro_ui::text::FontSystem,
    swash_cache: SwashCache,
}

impl<'a> Text<'a> {
    fn new(ctx: &'a GpuCtx, start: Start) -> Self {
        let (device, queue) = (&ctx.device, &ctx.queue);
        let depth = ui_depth_stencil_state(false);
        let cache = GlyphCache::new(device);
        let mut viewport = Viewport::new(device, &cache);
        let mut atlas = match start {
            Start::Large => new(device, queue, &cache, &viewport, FORMAT, depth.clone()),
            Start::Small => TextAtlas::new(device, queue, &cache, FORMAT),
        };
        let [width, height] = VIEWPORT;
        viewport.update(queue, Resolution { width, height });
        Self {
            ctx,
            renderer: TextRenderer::new(&mut atlas, device, Default::default(), Some(depth)),
            atlas,
            viewport,
            fonts: postretro_ui::text::build_font_system(),
            swash_cache: SwashCache::new(),
        }
    }

    /// Prepare `custom` and then `texts`. Counts the probe's drawings.
    fn prepare(
        &mut self,
        custom: &[CustomGlyph],
        texts: &[UiText],
    ) -> (Result<(), PrepareError>, usize) {
        let mut buffers = Vec::new();
        shape_span(&mut self.fonts, &mut buffers, texts, VIEWPORT);
        let areas = texts
            .iter()
            .zip(&buffers)
            .enumerate()
            .map(|(index, (text, buffer))| TextArea {
                buffer,
                left: text.position[0],
                top: text.position[1],
                scale: 1.0,
                bounds: text_bounds(None, VIEWPORT),
                default_color: Color::rgb(255, 255, 255),
                custom_glyphs: if index == 0 { custom } else { &[] },
            });
        let mut probes = 0;
        let result = self.renderer.prepare_with_custom(
            &self.ctx.device,
            &self.ctx.queue,
            self.fonts.cosmic_mut(),
            &mut self.atlas,
            &self.viewport,
            areas,
            &mut self.swash_cache,
            |request| {
                if request.id == PROBE {
                    probes += 1;
                    return Some(blank(request));
                }
                rasterize_placeholder(request)
            },
        );
        (result, probes)
    }
}

/// Times the atlas grows to hold `texts`.
fn growths(ctx: &GpuCtx, start: Start, texts: &[UiText]) -> usize {
    let probe = CustomGlyph {
        id: PROBE,
        ..placeholder(1)
    };
    let (result, probes) = Text::new(ctx, start).prepare(&[probe], texts);
    result.expect("the texts fit");
    probes - 1
}

/// The composition's pixels from a fresh pass at `size`.
fn pixels(ctx: GpuCtx, start: Start, size: [u32; 2], texts: &[UiText]) -> Readback {
    let mut rig = Rig::new(ctx);
    rig.size = size;
    if start == Start::Small {
        rig.start_letter_atlas_small();
    }
    let frame = rig.frame(&[layer(texts.iter().cloned().map(Item::Text).collect())]);
    let bytes = &frame.pixels.pixels;
    assert!(bytes.iter().any(|&b| b != bytes[0]), "{start:?} is blank");
    frame.pixels
}

/// A device whose textures go up to `limit`. Call it once an adapter opened.
fn limited(limit: u32) -> GpuCtx {
    let limits = wgpu::Limits {
        max_texture_dimension_2d: limit,
        ..Default::default()
    };
    try_init_gpu_with_limits(limits).expect("the adapter opened before")
}

/// `letters` in rows of `columns`.
fn rows(letters: &str, columns: usize, font_size: f32) -> Vec<UiText> {
    let letters: Vec<char> = letters.chars().collect();
    letters
        .chunks(columns)
        .enumerate()
        .map(|(row, letters)| {
            let line: String = letters.iter().collect();
            text(&line, [4.0, 1.25 * font_size * row as f32], font_size)
        })
        .collect()
}

#[test]
fn three_hundred_new_hud_letters_do_not_grow_the_atlas() {
    let Some(ctx) = gpu_or_skip("three_hundred_new_hud_letters_do_not_grow_the_atlas") else {
        return;
    };
    let texts = Screen::Distinct300.texts(HUD_SIZE, 0, None);
    assert!(growths(&ctx, Start::Small, &texts) > 0, "the probe works");
    assert_eq!(growths(&ctx, Start::Large, &texts), 0);
}

#[test]
fn text_that_outgrows_the_starting_size_draws_every_letter() {
    let Some(ctx) = gpu_or_skip("text_that_outgrows_the_starting_size_draws_every_letter") else {
        return;
    };
    let letters = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
    let texts = rows(letters, 11, 500.0);
    assert!(growths(&ctx, Start::Large, &texts) > 0, "the letters fit");

    let size = [4096, 3840];
    let large = pixels(ctx, Start::Large, size, &texts);
    let ctx = gpu_or_skip("a second device").expect("the adapter opened above");
    let small = pixels(ctx, Start::Small, size, &texts);
    assert_close(&large, &small, 0, "against glyphon's own start");
}

#[test]
fn a_small_texture_limit_is_the_starting_size() {
    if gpu_or_skip("a_small_texture_limit_is_the_starting_size").is_none() {
        return;
    }
    let ctx = limited(512);
    let texts = rows("ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789", 9, 64.0);
    assert!(growths(&ctx, Start::Small, &texts) > 0, "the probe works");
    assert_eq!(growths(&ctx, Start::Large, &texts), 0);

    let large = pixels(ctx, Start::Large, [512, 512], &texts);
    let small = pixels(limited(512), Start::Small, [512, 512], &texts);
    assert_close(&large, &small, 0, "against glyphon's own start");
}

/// Letters that fit a full-grown atlas one at a time, each kept in use.
fn letters_until_full(ctx: &GpuCtx, start: Start) -> usize {
    let mut one = Text::new(ctx, start);
    let sizes = (0..100).map(|step| 24.0 + step as f32 * 0.5);
    let mut letters = sizes.flat_map(|size| ('A'..='Z').map(move |c| (c, size)));
    letters
        .position(|(c, size)| {
            let letter = text(&c.to_string(), [0.0, 0.0], size);
            one.prepare(&[], &[letter]).0.is_err()
        })
        .expect("the atlas fills")
}

#[test]
fn letters_take_all_the_room_the_placeholder_held() {
    if gpu_or_skip("letters_take_all_the_room_the_placeholder_held").is_none() {
        return;
    }
    for limit in [256, 512] {
        let ctx = limited(limit);
        let small = letters_until_full(&ctx, Start::Small);
        let large = letters_until_full(&ctx, Start::Large);
        assert!(
            large >= small,
            "{limit}: {large} letters fit, {small} without"
        );
    }
}

/// glyphon panics here if the renderer's prepare cannot draw the placeholder.
#[test]
fn growing_while_the_placeholder_is_in_use_draws_every_letter() {
    let test = "growing_while_the_placeholder_is_in_use_draws_every_letter";
    let Some(ctx) = gpu_or_skip(test) else {
        return;
    };
    let screen = |second: Vec<UiText>| {
        [
            layer(vec![Item::Text(text("HP", [4.0, 400.0], 24.0))]),
            layer(second.into_iter().map(Item::Text).collect()),
        ]
    };
    let few = rows("0", 1, 24.0);
    let many = rows("ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789", 9, 64.0);
    assert!(growths(&ctx, Start::Small, &many) > 0, "the letters fit");

    let mut rig = Rig::new(ctx);
    rig.size = [512, 512];
    rig.start_letter_atlas_small();
    rig.frame(&screen(few));
    rig.hold_atlas_placeholder(100);
    let grown = screen(many);
    let frame = rig.frame(&grown);
    assert!(!frame.stats.trimmed, "the placeholder is still in use");
    rig.assert_matches_reference(&frame, &grown, "grown past the placeholder");
}
