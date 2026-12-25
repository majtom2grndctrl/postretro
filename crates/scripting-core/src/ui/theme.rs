// UI theme-token table: named color/font/weight/spacing/shadow tokens widgets resolve against,
// the engine default theme, and the `ThemeDescriptor` wire form with per-token
// override merge. Pure data — no rendering, no taffy, no GPU.
// See: context/lib/ui.md

use std::collections::HashMap;

use postretro_foundation::{FontWeight, ModThemeTokens, TextShadow};
use serde::{Deserialize, Serialize};

/// Resolved theme: flat token tables keyed by token name. Widgets (in
/// later tasks) reference tokens by name (`color: "critical"`); resolution sites
/// own fallback-and-warn, so the lookups here just return `Option`.
///
/// The required token set (the durable contract) is a FLOOR, not a closed list —
/// each map accepts arbitrary additional keys so a mod can add e.g. `cyan.500`.
/// Names are flat strings: `panel.default` is one literal color key (the dot is
/// part of the name, not a category prefix).
///
/// `HashMap` (not `BTreeMap`): tokens are looked up by name, never iterated in
/// order on any contract path. Iteration order is unobservable to callers.
#[derive(Debug, Clone, PartialEq)]
pub struct UiTheme {
    /// Token name → linear RGBA.
    colors: HashMap<String, [f32; 4]>,
    /// Token name → registered font family string.
    fonts: HashMap<String, String>,
    /// Token name → font weight.
    font_weights: HashMap<String, FontWeight>,
    /// Token name → logical px.
    spacing: HashMap<String, f32>,
    /// Token name → text shadow.
    text_shadows: HashMap<String, TextShadow>,
}

impl From<ModThemeTokens> for ThemeDescriptor {
    fn from(tokens: ModThemeTokens) -> Self {
        // Destructured so a category added to the manifest cannot be dropped here.
        let ModThemeTokens {
            colors,
            fonts,
            font_weights,
            spacing,
            text_shadows,
        } = tokens;
        Self {
            colors,
            fonts,
            font_weights,
            spacing,
            text_shadows,
        }
    }
}

impl UiTheme {
    /// The engine default theme, carrying every required token with concrete
    /// cyberpunk-consistent values mirrored from the shipped splash constants
    /// (cyan accent, dark panel surface).
    ///
    /// The `primary`/`mono` font entries name plain font-family strings. `"Inter"`
    /// matches `text::UI_FONT_FAMILY` and `"JetBrains Mono"` matches
    /// `text::UI_MONO_FONT_FAMILY` — both embedded faces are registered together
    /// in `build_font_system`.
    pub fn engine_default() -> Self {
        let colors = HashMap::from([
            // Cyberpunk warning palette. `critical` is a hot red, `warning` amber,
            // `ok` a green — all linear RGBA.
            ("critical".to_string(), [0.71, 0.05, 0.09, 1.0]),
            ("warning".to_string(), [0.85, 0.52, 0.05, 1.0]),
            ("ok".to_string(), [0.10, 0.62, 0.30, 1.0]),
            // `panel.default` is a literal flat key — the dark panel surface from
            // the splash (`splash::PANEL_COLOR`).
            ("panel.default".to_string(), [0.018, 0.026, 0.039, 1.0]),
            // `focus.ring` (M13 Goal F, Task 3): the engine-drawn focus ring color,
            // a bright cyan accent consistent with the cyberpunk palette.
            ("focus.ring".to_string(), [0.10, 0.80, 0.90, 1.0]),
        ]);

        let fonts = HashMap::from([
            ("primary".to_string(), "Inter".to_string()),
            ("mono".to_string(), "JetBrains Mono".to_string()),
        ]);

        let font_weights = HashMap::from([
            ("regular".to_string(), FontWeight::REGULAR),
            ("strong".to_string(), FontWeight::STRONG),
        ]);

        let spacing = HashMap::from([
            ("xs".to_string(), 2.0),
            ("s".to_string(), 4.0),
            ("m".to_string(), 8.0),
            ("l".to_string(), 16.0),
        ]);

        let text_shadows = HashMap::from([("default".to_string(), TextShadow::ENGINE_DEFAULT)]);

        Self {
            colors,
            fonts,
            font_weights,
            spacing,
            text_shadows,
        }
    }

    /// Resolve a color token. `None` when the name is absent — the resolution
    /// site decides the fallback.
    pub fn color(&self, name: &str) -> Option<[f32; 4]> {
        self.colors.get(name).copied()
    }

    /// Resolve a font-family token, borrowed.
    pub fn font(&self, name: &str) -> Option<&str> {
        self.fonts.get(name).map(String::as_str)
    }

    /// Resolve a font-weight token.
    pub fn font_weight(&self, name: &str) -> Option<FontWeight> {
        self.font_weights.get(name).copied()
    }

    /// Resolve a spacing token (logical px).
    pub fn spacing(&self, name: &str) -> Option<f32> {
        self.spacing.get(name).copied()
    }

    /// Resolve a text-shadow token.
    pub fn text_shadow(&self, name: &str) -> Option<TextShadow> {
        self.text_shadows.get(name).copied()
    }

    /// Merge a `ThemeDescriptor` override over this theme, per TOKEN (not per
    /// category): start from a clone of `self`, then overwrite ONLY the tokens
    /// the override names. An override naming one color leaves every other color
    /// untouched, and a name not in the default is added (mods extend the table).
    ///
    /// The engine-side theme setter (`Renderer::set_ui_theme`) installs an
    /// already-merged `UiTheme`; the override-document → merge path is the wire
    /// contract overrides serialize through. Its production caller is the G1b
    /// mod-init drain (`main.rs`), which converts a mod's `theme` tokens into a
    /// `ThemeDescriptor`, merges here, and installs the result.
    pub fn with_override(&self, over: &ThemeDescriptor) -> Self {
        let mut merged = self.clone();
        for (name, value) in &over.colors {
            merged.colors.insert(name.clone(), *value);
        }
        for (name, value) in &over.fonts {
            merged.fonts.insert(name.clone(), value.clone());
        }
        for (name, value) in &over.font_weights {
            merged.font_weights.insert(name.clone(), *value);
        }
        for (name, value) in &over.spacing {
            merged.spacing.insert(name.clone(), *value);
        }
        for (name, value) in &over.text_shadows {
            merged.text_shadows.insert(name.clone(), *value);
        }
        merged
    }
}

/// Serde wire form for a theme override document. Each category map is optional
/// and defaults to empty, so an override may name only the tokens it changes
/// (the merge is per-token). The G1b mod-init drain builds one of these from a
/// mod's `theme` tokens before merging over `engine_default`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemeDescriptor {
    #[serde(default)]
    pub colors: HashMap<String, [f32; 4]>,
    #[serde(default)]
    pub fonts: HashMap<String, String>,
    #[serde(default)]
    pub font_weights: HashMap<String, FontWeight>,
    #[serde(default)]
    pub spacing: HashMap<String, f32>,
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub text_shadows: HashMap<String, TextShadow>,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Linear-RGBA approximate equality — colors are floating-point, so never
    /// compare exact (testing guide §3 Floating-point comparison).
    fn colors_close(a: [f32; 4], b: [f32; 4]) -> bool {
        const EPS: f32 = 1e-6;
        a.iter().zip(b.iter()).all(|(x, y)| (x - y).abs() < EPS)
    }

    #[test]
    fn engine_default_contains_all_required_token_names() {
        let theme = UiTheme::engine_default();
        for name in ["critical", "warning", "ok", "panel.default", "focus.ring"] {
            assert!(theme.color(name).is_some(), "missing color token {name:?}");
        }
        for name in ["primary", "mono"] {
            assert!(theme.font(name).is_some(), "missing font token {name:?}");
        }
        assert_eq!(
            theme.font("body"),
            None,
            "the old body font token must not remain in the engine default",
        );
        for name in ["xs", "s", "m", "l"] {
            assert!(
                theme.spacing(name).is_some(),
                "missing spacing token {name:?}"
            );
        }
        assert_eq!(
            theme.text_shadow("default"),
            Some(TextShadow::ENGINE_DEFAULT)
        );
    }

    #[test]
    fn a_theme_overrides_or_inherits_the_default_text_shadow() {
        let theme = |shadows: &str| {
            let descriptor: ThemeDescriptor =
                serde_json::from_str(&format!(r#"{{ "textShadows": {shadows} }}"#))
                    .expect("must deserialize");
            UiTheme::engine_default().with_override(&descriptor)
        };
        let inherited = theme(r#"{ "hud.alert": { "color": [1, 0, 0, 1] } }"#);
        assert_eq!(
            inherited.text_shadow("default"),
            Some(TextShadow::ENGINE_DEFAULT)
        );
        let alert = inherited.text_shadow("hud.alert").expect("the added token");
        assert!(colors_close(alert.color, [1.0, 0.0, 0.0, 1.0]));

        let replaced = theme(r#"{ "default": { "color": [0, 0, 0, 1], "outline": 3 } }"#);
        let default = replaced.text_shadow("default").expect("a required token");
        assert_eq!(
            (default.outline, default.blur, default.strength),
            (3.0, 0.0, 1.0)
        );
    }

    #[test]
    fn default_font_tokens_name_the_coordinated_families() {
        // The embedded Inter and JetBrains Mono faces register these exact family names; the contract pins them.
        let theme = UiTheme::engine_default();
        assert_eq!(theme.font("primary"), Some("Inter"));
        assert_eq!(theme.font("mono"), Some("JetBrains Mono"));
    }

    #[test]
    fn theme_descriptor_round_trips_through_serde_json() {
        let json = r#"{"colors":{"critical":[1.0,0.0,0.0,1.0]},"fonts":{"primary":"Inter"},"spacing":{"m":8.0}}"#;
        let desc: ThemeDescriptor = serde_json::from_str(json).expect("must deserialize");
        // Re-deserialize the re-serialized form rather than comparing JSON text:
        // HashMap iteration order is unspecified, so a byte-identical round-trip
        // is not a contract here — value identity is.
        let reserialized = serde_json::to_string(&desc).expect("must serialize");
        let roundtripped: ThemeDescriptor =
            serde_json::from_str(&reserialized).expect("must re-deserialize");
        assert_eq!(desc, roundtripped);
        assert!(colors_close(desc.colors["critical"], [1.0, 0.0, 0.0, 1.0]));
        assert_eq!(desc.fonts["primary"], "Inter");
        assert_eq!(desc.spacing["m"], 8.0);
    }

    #[test]
    fn empty_theme_descriptor_deserializes_with_all_categories_defaulted() {
        // An override that names nothing is a valid document: every category map
        // defaults to empty, so merging it changes no tokens.
        let desc: ThemeDescriptor = serde_json::from_str("{}").expect("must deserialize");
        assert!(desc.colors.is_empty());
        assert!(desc.fonts.is_empty());
        assert!(desc.spacing.is_empty());
    }

    #[test]
    fn override_replaces_named_token_and_leaves_siblings_at_default() {
        // Per-token, NOT per-category: overriding ONLY `critical` must leave the
        // other default colors (and all fonts/spacing) intact.
        let default = UiTheme::engine_default();
        let over = ThemeDescriptor {
            colors: HashMap::from([("critical".to_string(), [0.0, 1.0, 1.0, 1.0])]),
            ..Default::default()
        };
        let merged = default.with_override(&over);

        // The named token took the override value.
        assert!(colors_close(
            merged.color("critical").unwrap(),
            [0.0, 1.0, 1.0, 1.0]
        ));
        // Sibling colors survive from the default — not wiped by the category.
        assert!(colors_close(
            merged.color("warning").unwrap(),
            default.color("warning").unwrap()
        ));
        assert!(colors_close(
            merged.color("panel.default").unwrap(),
            default.color("panel.default").unwrap()
        ));
        // Untouched categories survive entirely.
        assert_eq!(merged.font("primary"), default.font("primary"));
        assert_eq!(merged.spacing("l"), default.spacing("l"));
    }

    #[test]
    fn override_adds_extra_token_beyond_required_set() {
        // The required set is a floor: a mod's `cyan.500` round-trips through the
        // wire form, merges into the resolved theme, and is retrievable.
        let json = r#"{"colors":{"cyan.500":[0.1,0.55,0.62,1.0]}}"#;
        let desc: ThemeDescriptor = serde_json::from_str(json).expect("must deserialize");
        assert!(colors_close(
            desc.colors["cyan.500"],
            [0.1, 0.55, 0.62, 1.0]
        ));

        let merged = UiTheme::engine_default().with_override(&desc);
        // The extra token is retrievable...
        assert!(colors_close(
            merged.color("cyan.500").unwrap(),
            [0.1, 0.55, 0.62, 1.0]
        ));
        // ...and the required tokens still resolve alongside it.
        assert!(merged.color("critical").is_some());
    }

    #[test]
    fn mod_token_merge_overrides_default_and_keeps_unknown_token_degradable() {
        // The G1b Task 4 install shape: a mod's `theme` tokens (here a known
        // semantic override + a mod primitive) become a `ThemeDescriptor`, merge
        // over `engine_default`, and the merged theme is what `set_ui_theme`
        // installs. The known token takes the mod value; the mod primitive is
        // added; an unregistered token stays absent so the widget resolution site
        // (not the table) owns the magenta/`primary`/zero warn-once degradation.
        let descriptor = ThemeDescriptor {
            colors: HashMap::from([
                ("warning".to_string(), [0.0, 0.0, 1.0, 1.0]),
                ("cyan.500".to_string(), [0.1, 0.55, 0.62, 1.0]),
            ]),
            fonts: HashMap::from([("primary".to_string(), "ModSans".to_string())]),
            ..Default::default()
        };
        let merged = UiTheme::engine_default().with_override(&descriptor);

        // Known semantic token took the mod value; a sibling default survives.
        assert!(colors_close(
            merged.color("warning").unwrap(),
            [0.0, 0.0, 1.0, 1.0]
        ));
        assert!(colors_close(
            merged.color("critical").unwrap(),
            UiTheme::engine_default().color("critical").unwrap(),
        ));
        // Mod primitive added; mod font override applied.
        assert!(colors_close(
            merged.color("cyan.500").unwrap(),
            [0.1, 0.55, 0.62, 1.0]
        ));
        assert_eq!(merged.font("primary"), Some("ModSans"));
        // An unregistered token is absent — the resolution site degrades it.
        assert_eq!(merged.color("unregistered.token"), None);
    }

    #[test]
    fn fresh_override_snapshot_omits_token_and_reverts_to_engine_default() {
        let default = UiTheme::engine_default();
        let first = ThemeDescriptor {
            colors: HashMap::from([
                ("critical".to_string(), [1.0, 0.0, 0.0, 1.0]),
                ("hud.extra".to_string(), [0.0, 1.0, 0.0, 1.0]),
            ]),
            spacing: HashMap::from([("m".to_string(), 24.0)]),
            ..Default::default()
        };
        let first_merged = default.with_override(&first);
        assert!(colors_close(
            first_merged.color("critical").unwrap(),
            [1.0, 0.0, 0.0, 1.0],
        ));
        assert_eq!(first_merged.spacing("m"), Some(24.0));
        assert!(first_merged.color("hud.extra").is_some());

        let second = ThemeDescriptor {
            colors: HashMap::from([("warning".to_string(), [0.0, 0.0, 1.0, 1.0])]),
            ..Default::default()
        };
        let second_merged = UiTheme::engine_default().with_override(&second);
        assert!(colors_close(
            second_merged.color("critical").unwrap(),
            default.color("critical").unwrap(),
        ));
        assert_eq!(second_merged.spacing("m"), default.spacing("m"));
        assert_eq!(
            second_merged.color("hud.extra"),
            None,
            "tokens omitted from the replacement override do not survive",
        );
        assert!(colors_close(
            second_merged.color("warning").unwrap(),
            [0.0, 0.0, 1.0, 1.0],
        ));
    }

    #[test]
    fn unknown_token_resolves_to_none() {
        // A name not in any map resolves to None — resolution sites own the
        // fallback-and-warn, so the table itself never invents a value.
        let theme = UiTheme::engine_default();
        assert_eq!(theme.color("nonexistent"), None);
        assert_eq!(theme.font("nonexistent"), None);
        assert_eq!(theme.spacing("nonexistent"), None);
    }
}
