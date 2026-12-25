// What a text span's prepare reads, kept beside its retained vertices so an
// unchanged span is recognised and skipped.
// See: context/lib/ui.md §5

use postretro_ui::{UiText, UiTextShadow};

use super::TextSpan;

/// Everything a span's `prepare` reads. Floats compare by bit pattern, so a
/// settled tween compares equal and any change, however small, does not.
#[derive(Default)]
pub(super) struct SpanKey {
    texts: Vec<UiText>,
    depth_bits: Vec<u32>,
    /// Each text's scroll-viewport clip, by bit pattern: it sets the area's
    /// `TextBounds`, which `prepare` reads.
    clip_bits: Vec<Option<[u32; 4]>>,
    viewport: [u32; 2],
    font_generation: u64,
}

impl SpanKey {
    pub(super) fn matches(
        &self,
        span: &TextSpan<'_>,
        viewport: [u32; 2],
        font_generation: u64,
    ) -> bool {
        self.viewport == viewport
            && self.font_generation == font_generation
            && self.texts.len() == span.texts.len()
            && self
                .texts
                .iter()
                .zip(span.texts)
                .all(|(a, b)| same_text(a, b))
            && self.depth_bits.len() == span.depths.len()
            && self
                .depth_bits
                .iter()
                .zip(span.depths)
                .all(|(&bits, depth)| bits == depth.to_bits())
            && self.clip_bits.len() == span.clips.len()
            && self
                .clip_bits
                .iter()
                .zip(span.clips)
                .all(|(&bits, clip)| bits == clip_bits(*clip))
    }

    pub(super) fn store(&mut self, span: &TextSpan<'_>, viewport: [u32; 2], font_generation: u64) {
        self.texts.clear();
        self.texts.extend_from_slice(span.texts);
        self.depth_bits.clear();
        self.depth_bits
            .extend(span.depths.iter().map(|depth| depth.to_bits()));
        self.clip_bits.clear();
        self.clip_bits
            .extend(span.clips.iter().map(|clip| clip_bits(*clip)));
        self.viewport = viewport;
        self.font_generation = font_generation;
    }
}

fn clip_bits(clip: Option<[f32; 4]>) -> Option<[u32; 4]> {
    clip.map(|clip| clip.map(f32::to_bits))
}

/// Exhaustive by destructuring: a field added to `UiText` fails to compile
/// here until the key covers it.
fn same_text(a: &UiText, b: &UiText) -> bool {
    let UiText {
        content,
        position,
        font_size,
        color,
        family,
        weight,
        style,
        shadow,
    } = a;
    *content == b.content
        && *family == b.family
        && *weight == b.weight
        && *style == b.style
        && *color == b.color
        && font_size.to_bits() == b.font_size.to_bits()
        && position.map(f32::to_bits) == b.position.map(f32::to_bits)
        && shadow.map(shadow_bits) == b.shadow.map(shadow_bits)
}

fn shadow_bits(shadow: UiTextShadow) -> [u32; 9] {
    let UiTextShadow {
        color: [r, g, b, a],
        outline,
        blur,
        offset: [x, y],
        strength,
    } = shadow;
    [r, g, b, a, outline, blur, x, y, strength].map(f32::to_bits)
}
