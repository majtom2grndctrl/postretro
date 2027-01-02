// The interactive widget descriptors, `button` and `slider`, with the value
// types only they carry.
// See: context/lib/ui.md

use postretro_foundation::asks::PressTarget;
use serde::{Deserialize, Serialize};

use super::super::style_ranges::StyleRanges;
use super::accessibility::Role;
use super::expression::Disabled;
use super::focus::{FocusNeighbors, RepeatPolicy};
use super::text_shadow::TextShadowValue;
use super::values::{BindSource, Predicate, TextTween};

/// Interactive button (M13 Goal F, Task 4). Focusable; activation — a focus-engine
/// `confirm` on the focused button, or a pointer click — fires the `on_press`
/// reserved UI action or named reaction through the same App seam. The button
/// renders its accessible name as a centered text run.
///
/// `id` is required (unlike the optional `id` on passive widgets): activation maps
/// the focused node id back to this button's `on_press`, so the id must be stable.
/// `focus_neighbors` carries directional overrides exactly like the passive widgets.
///
/// Accessible name (M13 G2): exactly one of `label` or `labelled_by` is required
/// (the bridge enforces it). `label` is the inline name; `labelled_by` names an
/// authored node id whose text supplies the name. Both are `Option` at the type
/// level — the exactly-one-of rule is a bridge precondition, not a serde constraint.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ButtonWidget {
    pub id: String,
    /// Inline accessible name (M13 G2 migration: was a required `String`, now
    /// `Option`). Skip-serialized when absent so a `labelledBy` button omits it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// Accessible name by reference (M13 G2): an authored node id whose text names
    /// this button. Skip-serialized when absent. Exactly-one-of with `label`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub labelled_by: Option<String>,
    /// Activation target. Reserved `ui.*` actions are intercepted by the App;
    /// other names resolve as reactions, and a handle asks the host.
    pub on_press: PressTarget,
    /// Directional focus-neighbor overrides (M13 Goal F, Task 3). See
    /// `TextWidget::focus_neighbors`.
    #[serde(default, skip_serializing_if = "FocusNeighbors::is_empty")]
    pub focus_neighbors: FocusNeighbors,
    /// Opt-in activation-repeat (M13 Text-Entry, Task 2). When set, a HELD confirm
    /// on this focused button re-fires `on_press` on the focus engine's existing
    /// hold-to-repeat clock — initial delay, then interval — reusing the exact wire
    /// shape (`{ initialDelayMs, intervalMs }`) of a container's nav `repeat`. This
    /// is the ONE activation-repeat exception (the on-screen keyboard's backspace);
    /// absent keeps F's single-fire rule (one `on_press` per press regardless of
    /// hold). Skip-serialized when absent so a flag-less button round-trips byte-
    /// identically with its pre-text-entry wire form.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repeat_on_hold: Option<RepeatPolicy>,
    /// Reactive selected state (M13 G2): the tab/segmented-control `aria-selected`
    /// predicate. There is NO static-bool form — selection is always reactive.
    /// Skip-serialized when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selected: Option<Predicate>,
    /// Reactive checked state (M13 G2): the checkbox/radio `aria-checked` predicate.
    /// No static-bool form. Skip-serialized when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checked: Option<Predicate>,
    /// Optional value-binding for `style_ranges` (M13 G2): a [`Predicate`] accepted
    /// as the styleRanges value source on a button (a later task wires
    /// `build_button` to feed its internal Text NodeContext). Passed through for
    /// round-trip here. Skip-serialized when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bind: Option<Predicate>,
    /// Optional continuous value→style map (M13 G2), reusing the Text `styleRanges`
    /// shape. Meaningful alongside `bind`; passed through for round-trip here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style_ranges: Option<StyleRanges>,
    /// Whether the button is non-interactive and a11y-disabled: a fixed flag or
    /// an expression. Skip-serialized when `false`.
    #[serde(default, skip_serializing_if = "Disabled::is_never")]
    pub disabled: Disabled,
    /// Optional reactive visibility predicate (M13 G2). See `TextWidget::visible_when`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visible_when: Option<Predicate>,
    /// Optional a11y role override (M13 G2). See `TextWidget::role`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<Role>,
    /// Visible text that follows state: the first case whose predicates all
    /// hold supplies the button's text, so a toggle's one control can show its
    /// current value ("ON", "SYSTEM (ON)") while `labelledBy` names the field.
    /// When no case holds, the button shows its inline `label` (empty for a
    /// `labelledBy` button). The node keeps its id as the text changes, so focus
    /// stays on it. Skip-serialized when empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub value_text: Vec<ValueTextCase>,
    /// The label's shadow. See `TextWidget::text_shadow`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_shadow: Option<TextShadowValue>,
}

/// One `valueText` case: `text` shows while every predicate in `when` holds.
/// An empty `when` always holds, so a final case can serve as the default.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ValueTextCase {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub when: Vec<Predicate>,
    pub text: String,
}

/// Interactive slider (M13 Goal F, Task 4). Focusable. Nav it captures
/// (`captures_nav`, e.g. `["nav.left", "nav.right"]`) steps its value by `step`,
/// and a primary press or drag on its track sets it; both land on `min` plus whole
/// steps, or `max`, and write the bound slot on the N+1 frame. Input never changes
/// a local-cell bind. The slider renders a filled track, thumb, and current numeric value;
/// an inline `label`, when supplied, is rendered beside that value. A
/// `labelledBy` reference supplies the accessible name without duplicating it.
///
/// `bind` follows the `PanelBind`/`TextBind` shape (`BindSource` + optional tween).
/// `id` is required for the same reason as `ButtonWidget::id` — nav-capture and
/// value-step resolve through the focused node id.
///
/// Accessible name (M13 G2): exactly one of `label` or `labelled_by` is required
/// (the bridge enforces it), mirroring `ButtonWidget`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SliderWidget {
    pub id: String,
    /// Inline accessible name (M13 G2 migration: was a required `String`, now
    /// `Option`). Skip-serialized when absent. Exactly-one-of with `labelled_by`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// Accessible name by reference (M13 G2): an authored node id whose text names
    /// this slider. Skip-serialized when absent. Exactly-one-of with `label`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub labelled_by: Option<String>,
    pub bind: SliderBind,
    pub min: f32,
    pub max: f32,
    pub step: f32,
    /// Optional presentation-only mapping for the visible value. The slider
    /// continues to read and write the raw `[min, max]` range; only its text
    /// readout is linearly mapped into this range.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value_display: Option<SliderValueDisplay>,
    /// Nav wire names this slider consumes (e.g. `["nav.left", "nav.right"]`).
    /// An array, NOT a bool — a slider gives the named nav intents first refusal,
    /// stepping its value instead of moving focus. Absent/empty means the slider
    /// captures no nav (focus moves normally). Skip-serialized when empty so a
    /// capture-less slider omits the key.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub captures_nav: Vec<String>,
    /// Directional focus-neighbor overrides (M13 Goal F, Task 3).
    #[serde(default, skip_serializing_if = "FocusNeighbors::is_empty")]
    pub focus_neighbors: FocusNeighbors,
    /// Disabled state (M13 G2). See `ButtonWidget::disabled`. Skip-serialized when
    /// `false` so a pre-G2 slider is byte-identical.
    #[serde(default, skip_serializing_if = "Disabled::is_never")]
    pub disabled: Disabled,
    /// Optional reactive visibility predicate (M13 G2). See `TextWidget::visible_when`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visible_when: Option<Predicate>,
    /// Optional a11y role override (M13 G2). See `TextWidget::role`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<Role>,
    /// The shadow of the label and the value text. See `TextWidget::text_shadow`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_shadow: Option<TextShadowValue>,
}

/// Presentation-only numeric range for a [`SliderWidget`] readout. The source
/// range is the slider's authored `[min, max]`; these endpoints define the
/// displayed range without changing the bound slot or interaction step.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    rename_all = "camelCase",
    deny_unknown_fields,
    try_from = "SliderValueDisplayWire"
)]
pub struct SliderValueDisplay {
    pub min: f32,
    pub max: f32,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub suffix: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decimal_places: Option<u8>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SliderValueDisplayWire {
    min: f32,
    max: f32,
    #[serde(default)]
    suffix: String,
    #[serde(default)]
    decimal_places: Option<u8>,
}

impl TryFrom<SliderValueDisplayWire> for SliderValueDisplay {
    type Error = String;

    fn try_from(wire: SliderValueDisplayWire) -> Result<Self, Self::Error> {
        let display = Self {
            min: wire.min,
            max: wire.max,
            suffix: wire.suffix,
            decimal_places: wire.decimal_places,
        };
        display.validate()?;
        Ok(display)
    }
}

impl SliderValueDisplay {
    pub(crate) fn validate(&self) -> Result<(), String> {
        if !self.min.is_finite() || !self.max.is_finite() {
            return Err("`slider.valueDisplay.min` and `.max` must be finite numbers".to_string());
        }
        if self.decimal_places.is_some_and(|places| places > 6) {
            return Err(
                "`slider.valueDisplay.decimalPlaces` must be an integer between 0 and 6"
                    .to_string(),
            );
        }
        Ok(())
    }
}

/// Bind source for a `slider` widget: either a `{ slot }` dotted store name or a
/// `{ local }` cell name; mirrors `PanelBind`'s `BindSource`-based shape so the
/// bind vocabulary stays uniform across bound widgets. A slider binds a numeric
/// value, so its tween follows the `TextTween` (number) shape.
//
// `deny_unknown_fields` omitted — see `TextBind` (incompatible with the flattened
// `source` alternative).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SliderBind {
    #[serde(flatten)]
    pub source: BindSource,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tween: Option<TextTween>,
}
