// Decides which UI text draws a shadow, and in what style.
// See: context/lib/ui.md §5

use crate::output::UiTextShadow;

/// The shadow bare text takes, in logical-reference px.
const DEFAULT_TEXT_SHADOW: UiTextShadow = UiTextShadow {
    color: [0.0, 0.0, 0.0, 0.9],
    outline: 1.0,
    blur: 4.0,
    offset: [0.0, 0.0],
    strength: 1.6,
};

/// The one place that picks a text's shadow. A fill already separates its text
/// from the scene, so only bare text takes one.
pub(super) fn resolve_text_shadow(on_fill: bool) -> Option<UiTextShadow> {
    (!on_fill).then_some(DEFAULT_TEXT_SHADOW)
}

pub(super) fn shadow_in_device_px(shadow: UiTextShadow, scale: f32) -> UiTextShadow {
    UiTextShadow {
        outline: shadow.outline * scale,
        blur: shadow.blur * scale,
        offset: shadow.offset.map(|axis| axis * scale),
        ..shadow
    }
}
