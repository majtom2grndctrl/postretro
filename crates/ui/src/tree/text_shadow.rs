// Decides which UI text draws a shadow, and in what style.
// See: context/lib/ui.md §5

use std::cell::RefCell;
use std::collections::HashSet;

use super::super::descriptor::{TextShadow, TextShadowValue};
use super::super::theme::UiTheme;
use super::style::resolve_color;
use crate::output::UiTextShadow;

/// The shadow tokens a tree build has already warned about. One set per build,
/// so a bad name on many widgets logs once.
pub type UnknownShadowTokens = RefCell<HashSet<String>>;

/// What the containers above a node decide about its text's shadow.
#[derive(Clone, Copy)]
pub struct ShadowScope<'a> {
    on_fill: bool,
    unknown_tokens: &'a UnknownShadowTokens,
}

impl<'a> ShadowScope<'a> {
    /// The scope of a tree's root, with nothing above it.
    pub fn root(unknown_tokens: &'a UnknownShadowTokens) -> Self {
        Self {
            on_fill: false,
            unknown_tokens,
        }
    }

    /// The scope inside a container that paints `fill`.
    pub fn inside(self, fill: Option<[f32; 4]>) -> Self {
        Self {
            on_fill: self.on_fill || fill.is_some_and(|[.., alpha]| alpha > 0.0),
            ..self
        }
    }
}

/// The one place that picks a text's shadow, in logical-reference px. A fill
/// already separates its text from the scene, so only bare text takes the
/// default; a shadow the author asked for draws on either.
pub fn resolve_text_shadow(
    authored: Option<&TextShadowValue>,
    scope: ShadowScope,
    theme: &UiTheme,
) -> Option<UiTextShadow> {
    let default = || theme.text_shadow("default");
    let shadow = match authored {
        None if scope.on_fill => None,
        None => default(),
        Some(TextShadowValue::Off) => None,
        Some(TextShadowValue::Token(name)) => theme.text_shadow(name).or_else(|| {
            if scope.unknown_tokens.borrow_mut().insert(name.clone()) {
                log::warn!("[UI] unknown textShadow token '{name}' — using the default shadow");
            }
            default()
        }),
        Some(TextShadowValue::Literal(shadow)) => Some(TextShadow {
            color: resolve_color(&shadow.color, theme),
            outline: shadow.outline,
            blur: shadow.blur,
            offset: shadow.offset,
            strength: shadow.strength,
        }),
    };
    shadow.map(|shadow| UiTextShadow {
        color: shadow.color,
        outline: shadow.outline,
        blur: shadow.blur,
        offset: shadow.offset,
        strength: shadow.strength,
    })
}

pub fn shadow_in_device_px(shadow: UiTextShadow, scale: f32) -> UiTextShadow {
    UiTextShadow {
        outline: shadow.outline * scale,
        blur: shadow.blur * scale,
        offset: shadow.offset.map(|axis| axis * scale),
        ..shadow
    }
}
