// Shaping: which spans changed, their texts into glyphon buffers, and the box
// each text draws in.
// See: context/lib/ui.md §5

use glyphon::{Buffer as TextBuffer, TextBounds};

use postretro_ui::UiText;
use postretro_ui::text::FontSystem;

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
                        if self.shape_unsnapped {
                            for buffer in &mut slot.buffers {
                                buffer.set_hinting(glyphon::cosmic_text::Hinting::Disabled);
                                buffer.shape_until_scroll(font_system.cosmic_mut(), false);
                            }
                        }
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

/// Shape one text in its own face at its device-pixel font size, as layout
/// measured it. A line wider than the UI layer wraps, though its box has room
/// for one line.
fn shape_text(font_system: &mut FontSystem, t: &UiText, viewport: [u32; 2]) -> TextBuffer {
    let bounds = Some(viewport.map(|side| side as f32));
    postretro_ui::text::shape_text(font_system, &t.content, t.font_size, t.face(), bounds)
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
    use postretro_ui::text::{FaceRequest, measure_run};

    /// Layout reserves the advances the renderer draws, across the engine's
    /// variable families and one file standing in for every weight and style.
    /// Measured at 1080p, 1440p and 4K, with the threshold for snapped text
    /// between the first two.
    #[test]
    fn layout_measures_a_line_as_wide_as_its_drawn_letters() {
        const LOGICAL_SIZE: f32 = 17.0;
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
                    for (viewport, snapped) in [
                        ([1920, 1080], false),
                        ([2560, 1440], true),
                        ([3840, 2160], true),
                    ] {
                        let face = FaceRequest {
                            family,
                            weight: FontWeight::try_from(value).expect("a valid weight"),
                            style,
                        };
                        let what = format!("{family} {value} {style:?} on {viewport:?}");
                        let scale = postretro_ui::layout::device_scale(viewport);
                        let text = "Reactor core breach, deck 11";
                        let (width, _) = measure_run(&mut fonts, text, LOGICAL_SIZE, face, scale);

                        let size = LOGICAL_SIZE * scale;
                        let text = UiText::new(text, [0.0; 2], size, [255; 4], face);
                        shape_span(&mut fonts, &mut buffers, &[text], viewport);
                        let line = buffers[0].layout_runs().next().expect("one line");
                        let advances = line.glyphs.iter().map(|glyph| glyph.w);
                        let whole = advances.clone().all(|advance| advance.fract() == 0.0);
                        assert_eq!(whole, snapped, "{what}");
                        let drawn: f32 = advances.sum();
                        let measured = width * scale;
                        assert!(
                            (measured - drawn).abs() < 0.01,
                            "{what}: measured {measured}, drew {drawn}",
                        );
                    }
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
