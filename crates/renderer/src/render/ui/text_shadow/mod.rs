// Drop shadows behind UI text: which letters need a mask this encode, and where
// each shadow lands. Masks and instances stay with the GPU, so a settled UI
// only draws.
// See: context/lib/ui.md §5

mod atlas;
mod build;
mod draw;
mod mask_plan;

use glyphon::cosmic_text::LayoutRun;
use glyphon::{Buffer as TextBuffer, SwashCache, TextBounds};

use postretro_ui::text::FontSystem;
use postretro_ui::{UiText, UiTextShadow};

use self::atlas::{LetterBox, Mask, MaskKey, ShadowAtlas};
use self::build::MaskBuilder;
pub(super) use self::draw::SpanShadows;
use self::draw::{ShadowDraw, ShadowInstance};
use super::text::{TextPrepareStats, TextSpan, text_bounds};
use crate::render::uploads::UploadQueue;
use crate::render::{GpuBuffer, GpuDevice};

/// What placing a span's shadows borrows from the text renderer and the frame.
pub(super) struct ShadowFrame<'a> {
    pub(super) font_system: &'a mut FontSystem,
    pub(super) swash_cache: &'a mut SwashCache,
    pub(super) device: &'a GpuDevice,
    pub(super) uploads: &'a UploadQueue,
    pub(super) viewport: [u32; 2],
}

pub(super) struct TextShadows {
    atlas: ShadowAtlas,
    builder: MaskBuilder,
    draw: ShadowDraw,
    /// Reused while placing one span.
    instances: Vec<ShadowInstance>,
}

impl TextShadows {
    /// `viewport` is the UI pass's `UiUniform` buffer.
    pub(super) fn new(
        device: &GpuDevice,
        color_format: wgpu::TextureFormat,
        depth_stencil: wgpu::DepthStencilState,
        viewport: &GpuBuffer,
    ) -> Self {
        let atlas = ShadowAtlas::new(device.limits().max_texture_dimension_2d);
        Self {
            builder: MaskBuilder::new(device, atlas.size()),
            draw: ShadowDraw::new(device, color_format, depth_stencil, viewport, atlas.size()),
            atlas,
            instances: Vec::new(),
        }
    }

    /// Place the shadows of one span whose letters just prepared, queueing the
    /// masks it lacks for `build_masks`. `buffers` are the span's shaped texts.
    pub(super) fn place_span(
        &mut self,
        frame: &mut ShadowFrame<'_>,
        span: &TextSpan<'_>,
        buffers: &[TextBuffer],
        shadows: &mut SpanShadows,
        stats: &mut TextPrepareStats,
    ) {
        self.instances.clear();
        for (((text, buffer), clip), depth) in span
            .texts
            .iter()
            .zip(buffers)
            .zip(span.clips)
            .zip(span.depths)
        {
            if let Some(shadow) = faded_shadow(text) {
                let bounds = text_bounds(*clip, frame.viewport);
                self.place_text(frame, text, &shadow, buffer, bounds, *depth);
            }
        }
        if shadows.store(frame.device, frame.uploads, &self.instances) {
            stats.shadow_uploads += 1;
        }
    }

    /// Letters land where glyphon draws them: the same layout runs through the
    /// same `physical` call.
    fn place_text(
        &mut self,
        frame: &mut ShadowFrame<'_>,
        text: &UiText,
        shadow: &UiTextShadow,
        buffer: &TextBuffer,
        bounds: TextBounds,
        depth: f32,
    ) {
        let font_generation = frame.font_system.generation();
        // A line scrolled just out of view still casts into it.
        let reach = shadow
            .outline
            .max(shadow.blur * 1.5 + shadow.offset[1].abs());
        let line_shows = |run: &LayoutRun<'_>| {
            let top = text.position[1] + run.line_top;
            top - reach <= bounds.bottom as f32
                && top + run.line_height + reach >= bounds.top as f32
        };
        for run in buffer.layout_runs().filter(line_shows) {
            for glyph in run.glyphs {
                let letter = glyph.physical((text.position[0], text.position[1]), 1.0);
                let key = MaskKey::new(
                    letter.cache_key,
                    font_generation,
                    shadow.blur,
                    shadow.outline,
                );
                let Some(mask) = self.mask(frame, key) else {
                    continue;
                };
                let pen = [
                    letter.x as f32 + letter.cache_key.x_bin.as_float(),
                    run.line_y.round() + letter.y as f32,
                ];
                self.instances
                    .extend(ShadowInstance::new(&mask, pen, shadow, depth, bounds));
            }
        }
    }

    /// The letter's mask, queued to build if it is new. `None` for a letter
    /// with no ink, or one the atlas has no room for.
    fn mask(&mut self, frame: &mut ShadowFrame<'_>, key: MaskKey) -> Option<Mask> {
        if let Some(known) = self.atlas.get(&key) {
            return known;
        }
        let image = frame
            .swash_cache
            .get_image_uncached(frame.font_system.cosmic_mut(), key.letter())
            .filter(|image| image.placement.width > 0 && image.placement.height > 0);
        let Some(image) = image else {
            self.atlas.insert_inkless(key);
            return None;
        };
        let letter = LetterBox {
            offset: [image.placement.left, -image.placement.top],
            size: [image.placement.width, image.placement.height],
        };
        let mask = self.atlas.insert(key, letter)?;
        self.builder.push(image, mask);
        Some(mask)
    }

    /// Record the passes that build every queued mask.
    pub(super) fn build_masks(
        &mut self,
        device: &GpuDevice,
        uploads: &UploadQueue,
        encoder: &mut wgpu::CommandEncoder,
        timestamps: Option<wgpu::RenderPassTimestampWrites<'_>>,
        stats: &mut TextPrepareStats,
    ) {
        self.builder.record(
            device,
            uploads,
            encoder,
            &self.draw.atlas_view,
            timestamps,
            stats,
        );
    }

    pub(super) fn draw(&self, shadows: &SpanShadows, pass: &mut wgpu::RenderPass<'_>) {
        self.draw.draw(shadows, pass);
    }
}

/// The text's shadow at its current opacity, or `None` when it draws none.
/// Cubing the opacity keeps the shadow from showing through its own fading
/// letters.
fn faded_shadow(text: &UiText) -> Option<UiTextShadow> {
    let mut shadow = text.shadow?;
    shadow.color[3] *= (f32::from(text.color[3]) / 255.0).powi(3);
    (shadow.color[3] > 0.0).then_some(shadow)
}

#[cfg(test)]
mod tests {
    use super::*;
    use postretro_ui::text::{FaceRequest, UI_FONT_FAMILY};

    fn assert_valid(name: &str, source: &str, entry_points: &[&str]) {
        let module = naga::front::wgsl::parse_str(source)
            .unwrap_or_else(|e| panic!("{name} should parse as WGSL: {e}"));
        for wanted in entry_points {
            assert!(
                module.entry_points.iter().any(|ep| ep.name == *wanted),
                "{name} must export {wanted}"
            );
        }
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::all(),
        )
        .validate(&module)
        .unwrap_or_else(|e| panic!("{name} must pass naga validation: {e:?}"));
    }

    #[test]
    fn shadow_wgsl_parses_and_validates() {
        assert_valid(
            "ui_text_shadow.wgsl",
            draw::SHADOW_WGSL,
            &["vs_main", "fs_main"],
        );
        assert_valid(
            "ui_text_shadow_mask.wgsl",
            build::MASK_WGSL,
            &[
                "vs_horizontal",
                "fs_horizontal",
                "vs_vertical",
                "fs_vertical",
            ],
        );
    }

    #[test]
    fn shadow_opacity_is_the_texts_opacity_cubed() {
        let shadow = UiTextShadow {
            color: [0.0, 0.0, 0.0, 0.9],
            outline: 1.0,
            blur: 4.0,
            offset: [0.0, 0.0],
            strength: 1.6,
        };
        let faded = |alpha| {
            let face = FaceRequest::regular(UI_FONT_FAMILY);
            let mut text = UiText::new("A", [0.0, 0.0], 24.0, [255, 255, 255, alpha], face);
            text.shadow = Some(shadow);
            faded_shadow(&text).map(|s| s.color[3])
        };
        assert_eq!(faded(255), Some(0.9));
        assert_eq!(faded(0), None);
        let third = faded(85).expect("a third of full opacity still shades");
        assert!((third - 0.9 / 27.0).abs() < 1e-6, "{third}");
    }
}
