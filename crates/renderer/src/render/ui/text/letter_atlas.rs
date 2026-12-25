// glyphon's letter atlas, made at its working size before any letter is in it.
// See: context/lib/ui.md §5

use glyphon::cosmic_text::{FontSystem, fontdb};
use glyphon::{
    Buffer as TextBuffer, Cache as GlyphCache, Color, ContentType, CustomGlyph, CustomGlyphId,
    Metrics, PrepareError, RasterizeCustomGlyphRequest, RasterizedCustomGlyph, SwashCache,
    TextArea, TextAtlas, TextBounds, TextRenderer, Viewport,
};

use crate::render::GpuDevice;

/// Room for hundreds of letters at 4K HUD size, in 4 MB. glyphon alone starts
/// at 256 and draws every letter it holds again each time it doubles.
const STARTING_SIZE: u32 = 2048;

const PLACEHOLDER: CustomGlyphId = 0;

/// An empty letter atlas of `STARTING_SIZE`, or the device's texture limit if
/// that is smaller. It still grows when text outgrows it.
pub(super) fn new(
    device: &GpuDevice,
    queue: &wgpu::Queue,
    cache: &GlyphCache,
    viewport: &Viewport,
    color_format: wgpu::TextureFormat,
    depth_stencil: wgpu::DepthStencilState,
) -> TextAtlas {
    let mut atlas = TextAtlas::new(device, queue, cache, color_format);
    // The pipeline is the one every text span uses, cached by glyphon.
    let mut renderer =
        TextRenderer::new(&mut atlas, device, Default::default(), Some(depth_stencil));
    let size = starting_size(device);
    let grown = fill(device, queue, &mut atlas, &mut renderer, viewport, size);
    if let Err(e) = grown {
        log::warn!("[Renderer] UI letter atlas starts small, and grows as text needs it: {e}");
    }
    // Out of use, the placeholder makes way for the first letter.
    atlas.trim();
    atlas
}

fn starting_size(device: &GpuDevice) -> u32 {
    STARTING_SIZE.min(device.limits().max_texture_dimension_2d)
}

/// For the measurements that report what text holds.
#[cfg(test)]
impl super::UiTextRenderer {
    pub(in crate::render::ui) fn letter_atlas_starting_size_for_test(device: &GpuDevice) -> u32 {
        starting_size(device)
    }
}

/// Prepare a placeholder `size` square, which glyphon must grow to hold.
///
/// `new` has it cover the whole atlas, so the first letter evicts it. A smaller
/// one would leave room beside it, stay until the atlas filled, and then leave
/// behind one shelf as tall as itself that takes a single row of letters.
pub(super) fn fill(
    device: &GpuDevice,
    queue: &wgpu::Queue,
    atlas: &mut TextAtlas,
    renderer: &mut TextRenderer,
    viewport: &Viewport,
    size: u32,
) -> Result<(), PrepareError> {
    // No text is shaped, so no font is needed.
    let mut no_fonts = FontSystem::new_with_locale_and_db("en-US".into(), fontdb::Database::new());
    let no_text = TextBuffer::new_empty(Metrics::new(1.0, 1.0));
    let placeholder = [placeholder(size)];
    renderer.prepare_with_custom(
        device,
        queue,
        &mut no_fonts,
        atlas,
        viewport,
        [TextArea {
            buffer: &no_text,
            left: 0.0,
            top: 0.0,
            scale: 1.0,
            bounds: TextBounds::default(),
            default_color: Color::rgba(0, 0, 0, 0),
            custom_glyphs: &placeholder,
        }],
        &mut SwashCache::new(),
        rasterize_placeholder,
    )
}

/// Left of the screen, so it makes no vertices.
fn placeholder(size: u32) -> CustomGlyph {
    let size = size as f32;
    CustomGlyph {
        id: PLACEHOLDER,
        left: -2.0 * size,
        width: size,
        height: size,
        snap_to_physical_pixel: true,
        ..Default::default()
    }
}

/// The custom-glyph rasterizer for every prepare on the atlas. glyphon panics
/// if it grows while it holds a custom glyph it cannot draw again. The
/// placeholder should be gone by then, but only by glyphon's eviction order.
pub(super) fn rasterize_placeholder(
    request: RasterizeCustomGlyphRequest,
) -> Option<RasterizedCustomGlyph> {
    (request.id == PLACEHOLDER).then(|| blank(request))
}

fn blank(request: RasterizeCustomGlyphRequest) -> RasterizedCustomGlyph {
    RasterizedCustomGlyph {
        data: vec![0; usize::from(request.width) * usize::from(request.height)],
        content_type: ContentType::Mask,
    }
}

#[cfg(test)]
#[path = "letter_atlas_test.rs"]
mod tests;
