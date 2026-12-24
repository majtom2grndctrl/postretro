// Which letters of a changed span cast a shadow, where each lands and which
// mask it draws from: read off the shaped text once, before glyphon prepares it.
// See: context/lib/ui.md §5

use glyphon::cosmic_text::LayoutRun;
use glyphon::{Buffer as TextBuffer, TextBounds};

use postretro_ui::{UiText, UiTextShadow};

use super::TextShadows;
use super::atlas::{MaskId, MaskKey};
use crate::render::ui::text::{TextSpan, text_bounds};

/// One letter's shadow, but for its mask.
pub(super) struct ShadowLetter {
    pub(super) mask: MaskId,
    /// The drawn letter's pen position in device px, its quarter-pixel
    /// fraction included.
    pub(super) pen: [f32; 2],
    pub(super) shadow: UiTextShadow,
    pub(super) bounds: TextBounds,
    pub(super) depth: f32,
}

impl TextShadows {
    /// Record the letters of the encode's span `index`, unless it has them, and
    /// request the ones the atlas does not know. `buffers` are the span's
    /// shaped texts. Letters land where glyphon draws them: the same layout
    /// runs through the same `physical` call.
    pub(in crate::render::ui) fn gather_span(
        &mut self,
        index: usize,
        span: &TextSpan<'_>,
        buffers: &[TextBuffer],
        viewport: [u32; 2],
        font_generation: u64,
    ) {
        if self.gathered.len() <= index {
            self.gathered.resize(index + 1, None);
        }
        if self.gathered[index].is_some() {
            return;
        }
        #[cfg(test)]
        {
            self.spans_walked += 1;
        }
        let first = self.letters.len();
        for (((text, buffer), clip), &depth) in span
            .texts
            .iter()
            .zip(buffers)
            .zip(span.clips)
            .zip(span.depths)
        {
            let Some(shadow) = faded_shadow(text) else {
                continue;
            };
            let bounds = text_bounds(*clip, viewport);
            let origin = (text.position[0], text.position[1]);
            let lines = buffer
                .layout_runs()
                .filter(|run| line_shows(run, origin.1, &shadow, bounds));
            for run in lines {
                for glyph in run.glyphs {
                    let letter = glyph.physical(origin, 1.0);
                    let key = MaskKey::new(
                        letter.cache_key,
                        font_generation,
                        shadow.blur,
                        shadow.outline,
                    );
                    let (mask, new) = self.atlas.id(key);
                    if new {
                        self.new.push((mask, self.new_letters.request(key)));
                    }
                    self.letters.push(ShadowLetter {
                        mask,
                        pen: [
                            letter.x as f32 + letter.cache_key.x_bin.as_float(),
                            run.line_y.round() + letter.y as f32,
                        ],
                        shadow,
                        bounds,
                        depth,
                    });
                }
            }
        }
        self.gathered[index] = Some(first..self.letters.len());
    }
}

/// Whether any of a line's shadow can fall within `bounds`: a line scrolled
/// just out of view still casts into it.
fn line_shows(
    run: &LayoutRun<'_>,
    text_top: f32,
    shadow: &UiTextShadow,
    bounds: TextBounds,
) -> bool {
    let reach = shadow
        .outline
        .max(shadow.blur * 1.5 + shadow.offset[1].abs());
    let top = text_top + run.line_top;
    top - reach <= bounds.bottom as f32 && top + run.line_height + reach >= bounds.top as f32
}

/// The text's shadow at its current opacity, or `None` when no part of it could
/// show. Cubing the opacity keeps the shadow from showing through its own fading
/// letters. An authored alpha can pass 1, which would undo that.
fn faded_shadow(text: &UiText) -> Option<UiTextShadow> {
    let mut shadow = text.shadow?;
    let opacity = f32::from(text.color[3]) / 255.0;
    shadow.color[3] = shadow.color[3].min(1.0) * opacity.powi(3);
    let shows = shadow.color[3] > 0.0 && (shadow.outline > 0.0 || shadow.strength > 0.0);
    shows.then_some(shadow)
}

#[cfg(test)]
mod tests {
    use super::*;
    use postretro_ui::text::{FaceRequest, UI_FONT_FAMILY};

    /// AC 12.
    #[test]
    fn shadow_opacity_is_the_texts_opacity_cubed() {
        let shadow = UiTextShadow {
            color: [0.0, 0.0, 0.0, 0.9],
            outline: 1.0,
            blur: 4.0,
            offset: [0.0, 0.0],
            strength: 1.6,
        };
        let faded_from = |shadow, alpha| {
            let face = FaceRequest::regular(UI_FONT_FAMILY);
            let mut text = UiText::new("A", [0.0, 0.0], 24.0, [255, 255, 255, alpha], face);
            text.shadow = Some(shadow);
            faded_shadow(&text).map(|s| s.color[3])
        };
        let faded = |alpha| faded_from(shadow, alpha);
        assert_eq!(faded(255), Some(0.9));
        assert_eq!(faded(0), None);
        let third = faded(85).expect("a third of full opacity still shades");
        assert!((third - 0.9 / 27.0).abs() < 1e-6, "{third}");

        let overfull = UiTextShadow {
            color: [0.0, 0.0, 0.0, 27.0],
            ..shadow
        };
        let third = faded_from(overfull, 85).expect("a third of full opacity still shades");
        assert!((third - 1.0 / 27.0).abs() < 1e-6, "{third}");
    }
}
