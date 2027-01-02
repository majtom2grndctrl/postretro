// The widget vocabulary: the internally-tagged `Widget` enum (twelve kinds) and
// its per-kind field structs, plus the bind/tween value types those widgets carry.
// Pure serde data — no rendering, no taffy, no retained tree.
// See: context/lib/ui.md

use postretro_foundation::FontStyle;
use serde::{Deserialize, Deserializer, Serialize, de::Error as _};

use super::super::style_ranges::StyleRanges;
use super::accessibility::Role;
use super::controls::{ButtonWidget, SliderBind, SliderWidget};
use super::expression::UiExpression;
use super::focus::{FocusNeighbors, FocusPolicy};
use super::image::ImageWidget;
use super::text_shadow::TextShadowValue;
use super::values::{
    Align, BindSource, Border, ColorValue, Easing, FontWeightValue, LocalState, Predicate,
    ScalarValue, SpacingValue, TextTween,
};

/// One node in the UI widget tree. Internally tagged on `kind` (`"text"`,
/// `"panel"`, …) so the wire form is a flat object — `{ "kind": "text", ... }`.
///
/// Internally-tagged serde requires struct variants (not tuple variants): the
/// tag is read by buffering the object through `serde_json::Value`, which a
/// tuple variant cannot map onto. Container kinds (`vstack`/`hstack`/`grid`)
/// carry positional `children`; leaf kinds (`text`/`panel`/`image`/`spacer`/
/// `button`/`slider`/`bar`/`ring`/`glyph`/`announce`) carry no
/// `children` field. Compare `postretro_entities::ReactionDescriptor`,
/// which discriminates by manual key-presence instead — this enum deliberately
/// uses serde's tag mechanism.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Widget {
    Text(TextWidget),
    Panel(PanelWidget),
    Image(ImageWidget),
    // `rename_all = "camelCase"` would emit `"vStack"`/`"hStack"`; the wire form
    // is all-lowercase `"vstack"`/`"hstack"`, so pin those two explicitly.
    #[serde(rename = "vstack")]
    VStack(ContainerWidget),
    #[serde(rename = "hstack")]
    HStack(ContainerWidget),
    Grid(GridWidget),
    Spacer(SpacerWidget),
    // M13 Goal F, Task 4 — the first interactive widgets. `button`/`slider` are
    // focusable (their focusable marker is plugged into `tree::focus_meta` /
    // `tree::widget_interaction`); `bar` is a passive bound display widget.
    Button(Box<ButtonWidget>),
    Slider(SliderWidget),
    Bar(BarWidget),
    /// Passive anti-aliased annulus or clockwise arc. Its fixed `diameter`
    /// reserves layout space; radial geometry is a draw-only concern.
    Ring(RingWidget),
    // M13 G2 — a net-new non-visual widget. It lays out as nothing (no quad, no
    // glyph); its sole payload is an a11y live-region announcement a later task
    // routes to the platform a11y layer with the declared `priority`.
    Announce(AnnounceWidget),
    /// The current glyph for a command: the mod's art for the input bound to
    /// it on the player's device, else that input's label, else nothing. The
    /// engine resolves it each frame into an image or text before layout.
    Glyph(GlyphWidget),
}

impl Widget {
    /// The wire tag, for diagnostics.
    pub fn kind(&self) -> &'static str {
        match self {
            Widget::Text(_) => "text",
            Widget::Panel(_) => "panel",
            Widget::Image(_) => "image",
            Widget::VStack(_) => "vstack",
            Widget::HStack(_) => "hstack",
            Widget::Grid(_) => "grid",
            Widget::Spacer(_) => "spacer",
            Widget::Button(_) => "button",
            Widget::Slider(_) => "slider",
            Widget::Bar(_) => "bar",
            Widget::Ring(_) => "ring",
            Widget::Announce(_) => "announce",
            Widget::Glyph(_) => "glyph",
        }
    }

    /// The authored id, or `None` for a passive widget without one. A button and
    /// a slider always carry one.
    pub fn id(&self) -> Option<&str> {
        match self {
            Widget::Text(w) => w.id.as_deref(),
            Widget::Panel(w) => w.id.as_deref(),
            Widget::Image(w) => w.id.as_deref(),
            Widget::Spacer(w) => w.id.as_deref(),
            Widget::VStack(w) | Widget::HStack(w) => w.id.as_deref(),
            Widget::Grid(w) => w.id.as_deref(),
            Widget::Button(w) => Some(&w.id),
            Widget::Slider(w) => Some(&w.id),
            Widget::Bar(w) => w.id.as_deref(),
            Widget::Ring(w) => w.id.as_deref(),
            Widget::Glyph(w) => w.id.as_deref(),
            Widget::Announce(_) => None,
        }
    }

    /// A container's children in order; empty for every leaf kind.
    pub fn children(&self) -> &[Widget] {
        match self {
            Widget::VStack(w) | Widget::HStack(w) => &w.children,
            Widget::Grid(w) => &w.children,
            _ => &[],
        }
    }

    /// The `visibleWhen` every kind can author; `None` is always visible.
    pub fn visible_when(&self) -> Option<&Predicate> {
        match self {
            Widget::Text(w) => w.visible_when.as_ref(),
            Widget::Panel(w) => w.visible_when.as_ref(),
            Widget::Image(w) => w.visible_when.as_ref(),
            Widget::Spacer(w) => w.visible_when.as_ref(),
            Widget::VStack(w) | Widget::HStack(w) => w.visible_when.as_ref(),
            Widget::Grid(w) => w.visible_when.as_ref(),
            Widget::Button(w) => w.visible_when.as_ref(),
            Widget::Slider(w) => w.visible_when.as_ref(),
            Widget::Bar(w) => w.visible_when.as_ref(),
            Widget::Ring(w) => w.visible_when.as_ref(),
            Widget::Glyph(w) => w.visible_when.as_ref(),
            Widget::Announce(w) => w.visible_when.as_ref(),
        }
    }
}

/// Leaf text run. `content` is the literal string; `font_size` is logical px;
/// `color` is linear RGBA. CPU `postretro-ui` measures the run with cosmic-text
/// and lays it out in its container's flow.
///
/// `bind` is the optional state-binding: when present, the rendered string is
/// resolved from a store slot at draw-data build time and `content` serves only
/// as the fallback for an absent slot (see `tree::resolve_text`).
/// Absent on every static widget, so unbound text round-trips unchanged.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TextWidget {
    pub content: String,
    pub font_size: f32,
    pub color: ColorValue,
    /// Authored stable id (M13 Goal F, Task 3). When present it carries across
    /// structural rebuilds for focus restore. Absent on every pre-F widget, so
    /// id-less text round-trips byte-identically (auto-gen ids are runtime-only,
    /// never serialized — see `tree`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// Directional focus-neighbor overrides (M13 Goal F, Task 3). When a direction
    /// is set, nav in that direction jumps straight to the named node, bypassing
    /// the container policy. Absent on every pre-F widget (skip-serialized empty).
    #[serde(default, skip_serializing_if = "FocusNeighbors::is_empty")]
    pub focus_neighbors: FocusNeighbors,
    /// Optional theme font name. Absent on every pre-theming widget, so fontless
    /// text keeps its old wire form exactly (the key is omitted, not `null`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font: Option<String>,
    /// Theme weight token or literal weight. Absent draws at the `regular` token.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font_weight: Option<FontWeightValue>,
    /// Absent draws upright.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font_style: Option<FontStyle>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bind: Option<TextBind>,
    /// Optional continuous value→style map (M13 Goal E). When present, the
    /// rendered value (the display value mid-tween) is mapped to a band color +
    /// pulse/flash effect, overriding `color`. Meaningful only alongside `bind`
    /// (the bound slot supplies the value); present without `bind` it warns once
    /// per tree build and never fires. Absent on every pre-E widget, so a
    /// styleRange-less widget keeps its old wire form (the key is omitted, not
    /// `null`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style_ranges: Option<StyleRanges>,
    /// Optional reactive visibility predicate (M13 G2). When present, the node is
    /// shown only while the predicate resolves true (resolution is Task 2b).
    /// Absent on every pre-G2 widget, so a predicate-less widget round-trips
    /// byte-identically (skip-serialized).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visible_when: Option<Predicate>,
    /// Optional a11y role override (M13 G2). Absent uses the kind's implicit role.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<Role>,
    /// Draw one `*` per grapheme of the resolved content in its place: a
    /// password field. A masked Text never exposes its content to a screen
    /// reader (`ui.md` §4.2). Absent (false) keeps the old wire form.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mask: bool,
    /// Absent lets the tree build decide: bare text takes the theme's `default`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_shadow: Option<TextShadowValue>,
}

/// State binding for a `text` widget. The bind source is either a `{ slot }`
/// store binding (a dotted slot name like `"player.health"`) or a `{ local }`
/// presentation-cell binding, flattened into the bind object as a sibling of
/// `format`/`decimalPlaces`/`tween`. `format` is an optional template with a
/// single `{}` placeholder substituted by the resolved value's string form;
/// with `format` absent, the value's default string form is drawn. One `{}`
/// max. `decimalPlaces` applies only to numeric values and rounds the displayed
/// value without changing the bound state. One `{}` max.
//
// `deny_unknown_fields` is omitted: it is incompatible with `#[serde(flatten)]`,
// which the `source` alternative requires to keep `slot`/`local` flat siblings
// of `format`/`tween`. The bind shape is otherwise closed by `BindSource`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TextBind {
    #[serde(flatten)]
    pub source: BindSource,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<String>,
    /// Optional fixed decimal precision for numeric text. The renderer rounds
    /// only the display string; bars and the authoritative slot retain their
    /// original `f32` value.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decimal_places: Option<u8>,
    /// Optional value-tweening config (M13 UI Value-Tweening). When present, the
    /// tween runtime eases the resolved numeric value toward each new target
    /// over `duration_ms` using `easing` instead of snapping. Absent on every
    /// pre-tweening bind, so a tween-less bind keeps its old wire form (the key
    /// is omitted, not `null`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tween: Option<TextTween>,
}

/// Solid-fill panel with an optional 9-slice border. `fill` is linear RGBA. The
/// panel fills its flex/grid slot (it has no intrinsic size). Container-level
/// backdrops (the splash's framed panel) are expressed as a `ContainerWidget`
/// `fill`/`border` instead — a parent drawing its own backdrop beneath flowed
/// children — so an overlapping composition needs no standalone sized panel.
///
/// `bind` is the optional state-binding: when present, the panel `fill` is
/// resolved from a store slot holding a length-4 linear-RGBA array at draw-data
/// build time, with the literal `fill` serving as the fallback for an absent or
/// malformed slot (see `tree::resolve_panel_fill`). Absent on static panels, so
/// unbound panels round-trip unchanged.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PanelWidget {
    pub fill: ColorValue,
    // `default` (without `skip_serializing_if`) so an absent `border` key
    // deserializes to `None` — the SDK Luau factory cannot emit an explicit
    // `null` table value (the lua→json walker drops nil-valued keys), so a
    // border-less panel omits the key. Serialization is unchanged: `None` still
    // emits `border: null` (no skip), so every existing fixture round-trips
    // byte-identically; only the *absent-key* input is newly accepted.
    #[serde(default)]
    pub border: Option<Border>,
    /// Authored stable id (M13 Goal F, Task 3). See `TextWidget::id`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// Directional focus-neighbor overrides (M13 Goal F, Task 3). See
    /// `TextWidget::focus_neighbors`.
    #[serde(default, skip_serializing_if = "FocusNeighbors::is_empty")]
    pub focus_neighbors: FocusNeighbors,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bind: Option<PanelBind>,
    /// Optional continuous value→style map (M13 Goal E). When present, the
    /// rendered value (the display value mid-tween) is mapped to a band color +
    /// pulse/flash effect, overriding `fill`. Meaningful only alongside `bind`;
    /// present without `bind` it warns once per tree build and never fires.
    /// Absent on every pre-E panel, so a styleRange-less panel round-trips
    /// unchanged (the key is omitted, not `null`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style_ranges: Option<StyleRanges>,
    /// Optional reactive visibility predicate (M13 G2). See `TextWidget::visible_when`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visible_when: Option<Predicate>,
    /// Optional a11y role override (M13 G2). See `TextWidget::role`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<Role>,
}

/// Bind source for a `panel` widget: either a `{ slot }` dotted store name whose
/// value must be a `SlotValue::Array` of exactly 4 f32 (linear `[r, g, b, a]`)
/// replacing the literal `fill`, or a `{ local }` presentation-cell name. A wrong
/// variant, wrong length, absent value, or undeclared cell falls back to the
/// literal `fill` (see `tree::resolve_panel_fill`).
//
// `deny_unknown_fields` omitted — see `TextBind` (incompatible with the flattened
// `source` alternative).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PanelBind {
    #[serde(flatten)]
    pub source: BindSource,
    /// Optional value-tweening config (M13). When present, the tween runtime
    /// eases the resolved RGBA fill toward each new target over `duration_ms`.
    /// Absent on every pre-tweening bind, so a tween-less bind keeps its old wire
    /// form (the key is omitted, not `null`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tween: Option<PanelTween>,
}

/// Value-tweening config for a `panel` bind (M13). When the bound RGBA slot's
/// value changes, the displayed fill eases toward the new target over
/// `duration_ms` (milliseconds) using `easing`. `from` is the optional explicit
/// starting color for the FIRST tween; when absent the runtime starts from the
/// first observed value. The wire shape differs from `TextTween` only in
/// `from`'s JSON type (a length-4 linear-RGBA array here).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PanelTween {
    pub duration_ms: f32,
    pub easing: Easing,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<[f32; 4]>,
}

/// Stack container (`vstack`/`hstack`). Lays its `children` out along one axis
/// with `gap` between them, `padding` inside its bounds, and cross-axis
/// `align`. `children` carries no `skip_serializing_if`: an empty container
/// must serialize `"children":[]` so round-trip identity holds.
///
/// A container may carry its own backdrop: an optional solid `fill` (linear
/// RGBA) and/or 9-slice `border`, drawn as a quad sized to the container's full
/// laid-out rect, BENEATH its flowed children (painter's order — see
/// `tree::collect_node`). This expresses "a backing panel wrapping content"
/// natively: the splash's framed panel is an outer container (border-colored
/// fill + padding) wrapping an inner container (panel-colored fill) that flows
/// the logo + version text, with no absolute overlap. Both skip-serialize when
/// absent, so a fill-less container round-trips byte-identically.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ContainerWidget {
    pub gap: SpacingValue,
    pub padding: SpacingValue,
    pub align: Align,
    /// Optional fixed width in logical-reference pixels. Omission preserves
    /// content-driven sizing; authored widths let composed layouts establish a
    /// stable horizontal canvas for grids, spacers, and stretched children.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_optional_stack_width"
    )]
    pub width: Option<f32>,
    /// Optional vertical scroll viewport. Honored on a `VStack`; an `HStack`
    /// ignores it with a registration-time diagnostic (horizontal scrolling is
    /// a non-goal). Creates no focus stop or group.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scroll: Option<ScrollProps>,
    /// Optional backdrop fill (linear RGBA), drawn beneath the children.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fill: Option<ColorValue>,
    /// Optional 9-slice border framing the backdrop (drawn with the fill).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub border: Option<Border>,
    /// Authored stable id (M13 Goal F, Task 3). See `TextWidget::id`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// Directional focus-neighbor overrides on the container node itself.
    #[serde(default, skip_serializing_if = "FocusNeighbors::is_empty")]
    pub focus_neighbors: FocusNeighbors,
    /// Focus-traversal policy for this container's children (M13 Goal F, Task 3).
    /// Absent leaves the container's children outside any focus group of its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub focus: Option<FocusPolicy>,
    /// Presentation-cell scope declared on this container (M13 G1b, Task 5). When
    /// present, descendant `{ local }` binds resolve against the named cells, the
    /// cells seed the app-side cell store, and the scope id keys the cell store +
    /// the reconcile/clear sweep. Absent on every pre-G1b container, so a
    /// localState-less container round-trips byte-identically (skip-serialized).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_state: Option<LocalState>,
    /// Optional reactive visibility predicate (M13 G2). See `TextWidget::visible_when`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visible_when: Option<Predicate>,
    /// Optional a11y role override (M13 G2). See `TextWidget::role`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<Role>,
    pub children: Vec<Widget>,
}

pub(crate) fn validate_stack_width(width: Option<f32>) -> Result<Option<f32>, String> {
    match width {
        Some(value) if !value.is_finite() || value <= 0.0 => {
            Err("stack `width` must be a finite number greater than zero".to_string())
        }
        _ => Ok(width),
    }
}

fn deserialize_optional_stack_width<'de, D>(deserializer: D) -> Result<Option<f32>, D::Error>
where
    D: Deserializer<'de>,
{
    validate_stack_width(Option::<f32>::deserialize(deserializer)?).map_err(D::Error::custom)
}

/// A container's vertical scroll viewport (`scroll: { maxHeight }`). The
/// container sizes to its content up to `max_height` logical-reference pixels,
/// then clips its children and scrolls vertically. The offset is retained-UI
/// presentation state; nothing here is authoritative.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ScrollProps {
    #[serde(deserialize_with = "deserialize_scroll_max_height")]
    pub max_height: f32,
}

/// Validate an authored `scroll.maxHeight`: a finite number greater than zero.
/// Shared by the serde boundary and both script bridges.
pub(crate) fn validate_scroll_max_height(max_height: f32) -> Result<f32, String> {
    if !max_height.is_finite() || max_height <= 0.0 {
        return Err("`scroll.maxHeight` must be a finite number greater than zero".to_string());
    }
    Ok(max_height)
}

/// The one diagnostic for `scroll` authored on an `HStack`, which is ignored
/// (horizontal scrolling is a non-goal). Both script bridges and the retained
/// UI's registration check emit it, so the wording stays in one place.
pub fn warn_hstack_scroll_ignored(id: Option<&str>) {
    let id = id.unwrap_or("<no id>");
    log::warn!(
        "[UI] HStack '{id}' authors `scroll`; ignored (only VStack and Grid scroll, vertically)"
    );
}

fn deserialize_scroll_max_height<'de, D>(deserializer: D) -> Result<f32, D::Error>
where
    D: Deserializer<'de>,
{
    validate_scroll_max_height(f32::deserialize(deserializer)?).map_err(D::Error::custom)
}

/// Grid container. Like a stack but flows `children` across a fixed number of
/// columns. Shares the stack fields; adds `cols`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GridWidget {
    pub gap: SpacingValue,
    pub padding: SpacingValue,
    pub align: Align,
    pub cols: u32,
    /// Optional vertical scroll viewport. See `ContainerWidget::scroll`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scroll: Option<ScrollProps>,
    /// Authored stable id (M13 Goal F, Task 3). See `TextWidget::id`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// Directional focus-neighbor overrides on the grid node itself.
    #[serde(default, skip_serializing_if = "FocusNeighbors::is_empty")]
    pub focus_neighbors: FocusNeighbors,
    /// Focus-traversal policy for this grid's children. A grid typically authors
    /// `"spatial"` so nav moves nearest-neighbor by direction.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub focus: Option<FocusPolicy>,
    /// Optional reactive visibility predicate (M13 G2). See `TextWidget::visible_when`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visible_when: Option<Predicate>,
    /// Optional a11y role override (M13 G2). See `TextWidget::role`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<Role>,
    pub children: Vec<Widget>,
}

/// `skip_serializing_if` predicate for boolean flags that default to `false`
/// (`decorative`, `disabled`): omit when `false` so a
/// pre-feature widget round-trips byte-identically.
pub(super) fn is_false(b: &bool) -> bool {
    !*b
}

/// A command's glyph. `command` is a command ID (`nav_confirm`, `jump`); the
/// TypeScript types reject an unknown ID; one that reaches the engine draws
/// nothing and logs a warning once.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GlyphWidget {
    pub command: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visible_when: Option<Predicate>,
    /// See `TextWidget::text_shadow`. A glyph that draws as art ignores it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_shadow: Option<TextShadowValue>,
}

/// Flexible-space leaf. `flex_grow` is the proportional share of leftover space
/// it claims inside its parent container.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SpacerWidget {
    pub flex_grow: f32,
    /// Authored stable id (M13 Goal F, Task 3). See `TextWidget::id`. A spacer is
    /// not focusable, but it may still carry an id for neighbor references.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// Optional reactive visibility predicate (M13 G2). See `TextWidget::visible_when`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visible_when: Option<Predicate>,
    /// Optional a11y role override (M13 G2). See `TextWidget::role`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<Role>,
}

/// Passive horizontal value bar (M13 Goal F, Task 4). Not focusable. Renders a
/// `background` quad with a `fill` quad whose width is `value/max` clamped to
/// `[0, 1]` of the bar's laid-out width. `bind` follows the `PanelBind`/`TextBind`
/// shape; the bar uses the eased display value like other bound widgets, and
/// `style_ranges` (M13 Goal E) recolors the fill when present.
///
/// `fill`/`background` are color slots (literal or theme token). `bar` is
/// horizontal-only in v1 (a vertical field is a later additive change).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    rename_all = "camelCase",
    deny_unknown_fields,
    try_from = "BarWidgetWire"
)]
pub struct BarWidget {
    pub bind: SliderBind,
    pub max: BarMax,
    pub fill: ColorValue,
    pub background: ColorValue,
    /// Optional authored width in logical-reference pixels. Absent preserves the
    /// original 120px bar width.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<f32>,
    /// Optional authored height in logical-reference pixels. Absent preserves
    /// the original 12px bar height.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<f32>,
    /// Authored stable id (M13 Goal F, Task 3). See `TextWidget::id`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// Optional continuous value→style map (M13 Goal E): recolors the `fill` band
    /// from the displayed fill fraction. Calls the widget-agnostic
    /// `style_ranges::evaluate`. Absent on a plain bar (skip-serialized), so a
    /// styleRange-less bar omits the key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style_ranges: Option<StyleRanges>,
    /// Optional reactive visibility predicate (M13 G2). See `TextWidget::visible_when`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visible_when: Option<Predicate>,
    /// Optional linear exit fade. This is meaningful only alongside
    /// `visible_when`; SDK and descriptor frontends reject orphaned fades.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_fade: Option<BarExitFade>,
    /// Optional a11y role override (M13 G2). See `TextWidget::role`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<Role>,
}

/// Serde-only input shape for [`BarWidget`]. Keeping validation in the
/// descriptor type means editable JSON assets uphold the same bar contract as
/// the JS and Luau bridges.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct BarWidgetWire {
    bind: SliderBind,
    max: BarMax,
    fill: ColorValue,
    background: ColorValue,
    #[serde(default)]
    width: Option<f32>,
    #[serde(default)]
    height: Option<f32>,
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    style_ranges: Option<StyleRanges>,
    #[serde(default)]
    visible_when: Option<Predicate>,
    #[serde(default)]
    exit_fade: Option<BarExitFade>,
    #[serde(default)]
    role: Option<Role>,
}

impl TryFrom<BarWidgetWire> for BarWidget {
    type Error = String;

    fn try_from(wire: BarWidgetWire) -> Result<Self, Self::Error> {
        let bar = Self {
            bind: wire.bind,
            max: wire.max,
            fill: wire.fill,
            background: wire.background,
            width: wire.width,
            height: wire.height,
            id: wire.id,
            style_ranges: wire.style_ranges,
            visible_when: wire.visible_when,
            exit_fade: wire.exit_fade,
            role: wire.role,
        };
        bar.validate()?;
        Ok(bar)
    }
}

impl BarWidget {
    /// Validate the authored contract shared by script bridges and raw serde
    /// descriptor loads.
    pub(crate) fn validate(&self) -> Result<(), String> {
        for (field, value) in [("width", self.width), ("height", self.height)] {
            if value.is_some_and(|value| !value.is_finite() || value <= 0.0) {
                return Err(format!(
                    "`bar.{field}` must be a finite number greater than zero"
                ));
            }
        }
        if let Some(exit_fade) = &self.exit_fade {
            if self.visible_when.is_none() {
                return Err("`bar.exitFade` requires `visibleWhen`".to_string());
            }
            if !exit_fade.duration_ms.is_finite() || exit_fade.duration_ms <= 0.0 {
                return Err(
                    "`bar.exitFade.durationMs` must be a finite number greater than zero"
                        .to_string(),
                );
            }
        }
        Ok(())
    }
}

/// Passive annulus/arc shape. `diameter` is the fixed logical-reference layout
/// box; all other geometry is drawn inside it. Angles are authored in degrees
/// with 0 at 12 o'clock and positive clockwise.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    rename_all = "camelCase",
    deny_unknown_fields,
    try_from = "RingWidgetWire"
)]
pub struct RingWidget {
    pub diameter: f32,
    pub radius: ScalarValue,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub radius_range: Option<RingRadiusRange>,
    pub thickness: ScalarValue,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_angle: Option<ScalarValue>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sweep: Option<ScalarValue>,
    pub fill: ColorValue,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub track: Option<ColorValue>,
    /// Passive rings may carry an id for focus-neighbor references but do not
    /// expose neighbor overrides or become interactive.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visible_when: Option<Predicate>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<Role>,
}

/// Serde-only input for [`RingWidget`], keeping raw JSON assets on the same
/// literal-validation path as script frontends.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RingWidgetWire {
    diameter: f32,
    radius: ScalarValue,
    #[serde(default)]
    radius_range: Option<RingRadiusRange>,
    thickness: ScalarValue,
    #[serde(default)]
    start_angle: Option<ScalarValue>,
    #[serde(default)]
    sweep: Option<ScalarValue>,
    fill: ColorValue,
    #[serde(default)]
    track: Option<ColorValue>,
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    visible_when: Option<Predicate>,
    #[serde(default)]
    role: Option<Role>,
}

impl TryFrom<RingWidgetWire> for RingWidget {
    type Error = String;

    fn try_from(wire: RingWidgetWire) -> Result<Self, Self::Error> {
        let ring = Self {
            diameter: wire.diameter,
            radius: wire.radius,
            radius_range: wire.radius_range,
            thickness: wire.thickness,
            start_angle: wire.start_angle,
            sweep: wire.sweep,
            fill: wire.fill,
            track: wire.track,
            id: wire.id,
            visible_when: wire.visible_when,
            role: wire.role,
        };
        ring.validate()?;
        Ok(ring)
    }
}

impl RingWidget {
    /// Reject invalid authored literal geometry. Bound values are deliberately
    /// accepted: their dynamic range is clamped at draw time by the retained UI
    /// runtime added after this static vertical slice.
    pub(crate) fn validate(&self) -> Result<(), String> {
        if !self.diameter.is_finite() || self.diameter <= 0.0 {
            return Err("`ring.diameter` must be a finite number greater than zero".to_string());
        }
        validate_ring_positive_literal("radius", &self.radius)?;
        validate_ring_positive_literal("thickness", &self.thickness)?;
        validate_ring_source("radius", &self.radius)?;
        if let Some(range) = &self.radius_range {
            if !matches!(self.radius, ScalarValue::Bound(_)) {
                return Err("`ring.radiusRange` requires a bound `ring.radius`".to_string());
            }
            range.validate(self.diameter)?;
        }
        validate_ring_source("thickness", &self.thickness)?;
        if let ScalarValue::Literal(radius) = &self.radius {
            if *radius > self.diameter / 2.0 {
                return Err("`ring.radius` must not exceed half of `ring.diameter`".to_string());
            }
            if let ScalarValue::Literal(thickness) = &self.thickness
                && *thickness > *radius
            {
                return Err("`ring.thickness` must not exceed `ring.radius`".to_string());
            }
        }
        if let Some(ScalarValue::Literal(start_angle)) = &self.start_angle
            && !start_angle.is_finite()
        {
            return Err("`ring.startAngle` must be finite".to_string());
        }
        if let Some(start_angle) = &self.start_angle {
            validate_ring_source("startAngle", start_angle)?;
        }
        if let Some(ScalarValue::Literal(sweep)) = &self.sweep
            && (!sweep.is_finite() || *sweep <= 0.0 || *sweep > 360.0)
        {
            return Err("`ring.sweep` must be finite and within (0, 360]".to_string());
        }
        if let Some(sweep) = &self.sweep {
            validate_ring_source("sweep", sweep)?;
        }
        validate_ring_color("fill", &self.fill)?;
        if let Some(track) = &self.track {
            validate_ring_color("track", track)?;
        }
        Ok(())
    }
}

/// Presentation-only linear remap for a bound ring radius. It leaves the
/// authoritative source untouched, which lets HUD authors turn a neutral value
/// such as weapon spread degrees into a visible logical-pixel indicator.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RingRadiusRange {
    pub input_max: f32,
    pub min: f32,
    pub max: f32,
}

impl RingRadiusRange {
    fn validate(&self, diameter: f32) -> Result<(), String> {
        if !self.input_max.is_finite() || self.input_max <= 0.0 {
            return Err(
                "`ring.radiusRange.inputMax` must be finite and greater than zero".to_string(),
            );
        }
        if !self.min.is_finite() || self.min <= 0.0 {
            return Err("`ring.radiusRange.min` must be finite and greater than zero".to_string());
        }
        if !self.max.is_finite() || self.max < self.min || self.max > diameter / 2.0 {
            return Err("`ring.radiusRange.max` must be finite, at least `min`, and no greater than half of `ring.diameter`".to_string());
        }
        Ok(())
    }
}

fn validate_ring_color(field: &str, value: &ColorValue) -> Result<(), String> {
    match value {
        ColorValue::Literal(color) if color.iter().any(|channel| !channel.is_finite()) => {
            Err(format!("`ring.{field}` components must be finite numbers"))
        }
        ColorValue::Literal(_) | ColorValue::Token(_) => Ok(()),
    }
}

fn validate_ring_source(field: &str, value: &ScalarValue) -> Result<(), String> {
    if let ScalarValue::Bound(bound) = value {
        if matches!(
            bound.source,
            BindSource::Fact { .. } | BindSource::Expression(_)
        ) {
            return Err(format!(
                "`ring.{field}` supports only `slot` or `local` bindings"
            ));
        }
        if let Some(tween) = &bound.tween {
            if !tween.duration_ms.is_finite() || tween.duration_ms < 0.0 {
                return Err(format!(
                    "`ring.{field}.tween.durationMs` must be a finite non-negative number"
                ));
            }
            if tween.from.is_some_and(|from| !from.is_finite()) {
                return Err(format!("`ring.{field}.tween.from` must be a finite number"));
            }
        }
    }
    Ok(())
}

fn validate_ring_positive_literal(field: &str, value: &ScalarValue) -> Result<(), String> {
    if let ScalarValue::Literal(value) = value
        && (!value.is_finite() || *value <= 0.0)
    {
        return Err(format!(
            "`ring.{field}` must be a finite number greater than zero"
        ));
    }
    Ok(())
}

/// Authored linear exit-fade policy for a passive [`BarWidget`]. The retained UI
/// owns the timer and capture; gameplay only publishes `visibleWhen`'s source.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BarExitFade {
    pub duration_ms: f32,
}

/// Denominator for a `bar` fill fraction. A literal number keeps the original
/// wire shape; a state reference uses the same dotted slot object shape as
/// widget binds (`{ "slot": "player.maxHealth" }`); an expression is its bare
/// IR node.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum BarMax {
    Literal(f32),
    State(BarMaxStateRef),
    Expression(UiExpression),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BarMaxStateRef {
    pub slot: String,
}

/// Non-visual a11y announcement (M13 G2). Lays out as nothing; its `text` is a
/// live-region message a later task routes to the platform a11y layer at the
/// declared `priority`. `text` is required; `priority` defaults to `polite` and
/// skip-serializes when polite (the `CaptureMode::is_passthrough` pattern), so an
/// `{ kind: "announce", text }` widget round-trips byte-identically.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AnnounceWidget {
    pub text: String,
    /// Live-region urgency. Defaults to `polite`; skip-serialized when polite.
    #[serde(default, skip_serializing_if = "Priority::is_polite")]
    pub priority: Priority,
    /// Optional reactive visibility predicate (M13 G2). See `TextWidget::visible_when`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visible_when: Option<Predicate>,
}

/// Live-region announcement urgency (M13 G2). `polite` waits for a pause in the
/// a11y output queue; `assertive` interrupts. `Default` + `is_polite` skip mirror
/// `CaptureMode`'s passthrough handling so a default-priority announce omits the key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Priority {
    #[default]
    Polite,
    Assertive,
}

impl Priority {
    /// True for the default `Polite`. Used by `skip_serializing_if` so a polite
    /// announce omits the `priority` key (round-trip byte-identity).
    fn is_polite(&self) -> bool {
        matches!(self, Priority::Polite)
    }
}
