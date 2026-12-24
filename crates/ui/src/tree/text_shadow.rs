// Decides which UI text draws a shadow, and in what style.
// See: context/lib/ui.md §5

use super::super::descriptor::TextShadow;
use super::super::theme::UiTheme;
use crate::output::UiTextShadow;

/// The one place that picks a text's shadow, in logical-reference px. A fill
/// already separates its text from the scene, so only bare text takes one.
pub(super) fn resolve_text_shadow(on_fill: bool, theme: &UiTheme) -> Option<UiTextShadow> {
    if on_fill {
        return None;
    }
    let TextShadow {
        color,
        outline,
        blur,
        offset,
        strength,
    } = theme.text_shadow("default")?;
    Some(UiTextShadow {
        color,
        outline,
        blur,
        offset,
        strength,
    })
}

pub(super) fn shadow_in_device_px(shadow: UiTextShadow, scale: f32) -> UiTextShadow {
    UiTextShadow {
        outline: shadow.outline * scale,
        blur: shadow.blur * scale,
        offset: shadow.offset.map(|axis| axis * scale),
        ..shadow
    }
}
