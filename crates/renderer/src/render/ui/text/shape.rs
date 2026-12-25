// Shaping: which spans changed, their texts into glyphon buffers, and the box
// each text draws in.
// See: context/lib/ui.md §5

use glyphon::cosmic_text::Hinting;
use glyphon::{Buffer as TextBuffer, Metrics, Shaping, TextBounds};

use postretro_ui::UiText;
use postretro_ui::text::{FontSystem, LINE_HEIGHT_FACTOR, text_is_snapped};

use super::{SpanState, TextSpan, UiTextRenderer, slot_state};
use crate::render::GpuDevice;
use crate::render::ui::text_shadow::Stage;

/// How an encode's spans compare with their slots.
pub(super) struct SpanChanges {
    pub(super) any_changed: bool,
    pub(super) none_unchanged: bool,
}

impl UiTextRenderer {
    /// Claim each span's slot and compare the two. A changed span shapes here,
    /// once, however many prepare passes follow, and its shadowed letters are
    /// gathered from the result.
    pub(super) fn shape_changed_spans(
        &mut self,
        font_system: &mut FontSystem,
        device: &GpuDevice,
        viewport: [u32; 2],
        spans: &[TextSpan<'_>],
    ) -> SpanChanges {
        let font_generation = font_system.generation();
        let mut changes = SpanChanges {
            any_changed: false,
            none_unchanged: true,
        };
        for (index, span) in spans.iter().enumerate() {
            debug_assert_eq!(
                span.texts.len(),
                span.clips.len(),
                "each shaped UI text run needs one clip entry",
            );
            self.ensure_slot(device, span.layer, span.span);
            let slot = &mut self.slots[span.layer][span.span];
            slot.drawn = true;
            slot.state = slot_state(slot, span, viewport, font_generation);
            match slot.state {
                SpanState::Unchanged => changes.none_unchanged = false,
                SpanState::KnownFailing => {}
                SpanState::Changed => {
                    changes.any_changed = true;
                    shape_span(font_system, &mut slot.buffers, span.texts, viewport);
                    #[cfg(test)]
                    {
                        slot.shapes += 1;
                        if self.shape_texts_alone {
                            slot.buffers.clear();
                            for t in span.texts {
                                font_system.cosmic_mut().shape_run_cache = Default::default();
                                slot.buffers.push(shape_text(font_system, t, viewport));
                            }
                        }
                    }
                    slot.shadows_stale = true;
                    self.shadows.probe.mark(Stage::Shape);
                    self.shadows
                        .gather_span(index, span, &slot.buffers, viewport, font_generation);
                    self.shadows.probe.mark(Stage::Gather);
                }
            }
        }
        changes
    }
}

/// Shape each `UiText` of one span into a glyphon `Buffer`.
pub(in crate::render::ui) fn shape_span(
    font_system: &mut FontSystem,
    buffers: &mut Vec<TextBuffer>,
    texts: &[UiText],
    viewport: [u32; 2],
) {
    buffers.clear();
    buffers.extend(texts.iter().map(|t| shape_text(font_system, t, viewport)));
}

/// Shape one text in its own face at its device-pixel font size. A word layout
/// measured, or an earlier frame drew, comes from the font system's run cache.
/// Add nothing to the attributes that tells one text from another: they are
/// part of the cache's key.
fn shape_text(font_system: &mut FontSystem, t: &UiText, viewport: [u32; 2]) -> TextBuffer {
    let metrics = Metrics::new(t.font_size, t.font_size * LINE_HEIGHT_FACTOR);
    let mut buffer = TextBuffer::new(font_system.cosmic_mut(), metrics);
    if text_is_snapped(t.font_size) {
        // Rounds each letter's advance to a whole pixel.
        buffer.set_hinting(Hinting::Enabled);
    }
    // Bound the layout box to the UI layer (surface extent): glyphon needs a finite
    // layout size to resolve the run (an unbounded box has nothing to lay
    // glyphs against).
    buffer.set_size(Some(viewport[0] as f32), Some(viewport[1] as f32));
    buffer.set_text(
        &t.content,
        &font_system.attrs(t.face(), &t.content),
        Shaping::Advanced,
        None,
    );
    buffer.shape_until_scroll(font_system.cosmic_mut(), false);
    buffer
}

/// glyphon bounds for one text run: its scroll viewport cut to the layer, or
/// the whole layer when nothing clips it. A clip outside the layer collapses
/// to an empty box, which draws no glyph.
pub(in crate::render::ui) fn text_bounds(clip: Option<[f32; 4]>, viewport: [u32; 2]) -> TextBounds {
    let (right, bottom) = (viewport[0] as i32, viewport[1] as i32);
    let Some(clip) = clip else {
        return TextBounds {
            left: 0,
            top: 0,
            right,
            bottom,
        };
    };
    let left = (clip[0].floor() as i32).clamp(0, right);
    let top = (clip[1].floor() as i32).clamp(0, bottom);
    TextBounds {
        left,
        top,
        right: ((clip[0] + clip[2]).ceil() as i32).clamp(left, right),
        bottom: ((clip[1] + clip[3]).ceil() as i32).clamp(top, bottom),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use postretro_ui::descriptor::{FontStyle, FontWeight};
    use postretro_ui::text::FaceRequest;

    /// Layout reserves what the renderer shapes, across the engine's variable
    /// families and one file standing in for every weight and style.
    #[test]
    fn a_shaped_line_is_as_wide_as_the_layout_measured_it() {
        let mut fonts = postretro_ui::text::build_embedded_font_system();
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../content/dev/fonts/chakra-petch");
        let files = postretro_scripting_core::data_descriptors::FontFamilyFiles::single(
            "ChakraPetch-Regular.ttf",
        );
        assert!(fonts.register_mod_family(&root, "Titles", &files));
        let mut buffers = Vec::new();
        for family in ["Inter", "JetBrains Mono", "Titles"] {
            for value in [1.0, 100.0, 400.0, 650.0, 700.0, 900.0, 1000.0] {
                for style in [FontStyle::Normal, FontStyle::Italic] {
                    let weight = FontWeight::try_from(value).expect("a valid weight");
                    let face = FaceRequest {
                        family,
                        weight,
                        style,
                    };
                    let text = UiText::new("Reactor core", [0.0; 2], 24.0, [255; 4], face);
                    let measured =
                        postretro_ui::text::measure_run(&mut fonts, &text.content, 24.0, face).0;
                    shape_span(&mut fonts, &mut buffers, &[text], [1280, 720]);
                    let shaped = buffers[0].layout_runs().next().expect("one line").line_w;
                    assert_eq!(shaped, measured, "{family} {value} {style:?}");
                }
            }
        }
    }

    #[test]
    fn a_clipped_text_run_is_bounded_by_its_scroll_viewport_within_the_layer() {
        let unclipped = text_bounds(None, [1280, 720]);
        assert_eq!(
            (
                unclipped.left,
                unclipped.top,
                unclipped.right,
                unclipped.bottom
            ),
            (0, 0, 1280, 720),
        );
        let clipped = text_bounds(Some([100.5, 50.0, 200.0, 80.25]), [1280, 720]);
        assert_eq!(
            (clipped.left, clipped.top, clipped.right, clipped.bottom),
            (100, 50, 301, 131),
        );
        let outside = text_bounds(Some([1400.0, 800.0, 50.0, 50.0]), [1280, 720]);
        assert_eq!(
            outside.left, outside.right,
            "an off-layer clip draws no glyph"
        );
    }
}
