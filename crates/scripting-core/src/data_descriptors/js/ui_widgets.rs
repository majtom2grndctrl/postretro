// Data-context descriptors: JS UI widget-tree converters.
// See: context/lib/scripting.md

use super::super::*;
use crate::ui::descriptor::{
    BarExitFade, GlyphWidget, RingRadiusRange, ScrollProps, SliderValueDisplay,
    validate_scroll_max_height, validate_stack_width, warn_hstack_scroll_ignored,
};

// --- JS UI deserialization --------------------------------------------------

/// Convert a QuickJS descriptor value (the object returned by the `tree`
/// factory) into a typed [`AnchoredTree`]. Mirrors [`entity_descriptor_from_js`]:
/// a hand-written field reader that builds the typed tree directly, returning a
/// named [`DescriptorError`] on malformed input and never panicking. Only
/// `background` lowers through `serde_json::Value`, so both runtimes share its
/// serde validator ([`parse_tree_background`]).
pub fn anchored_tree_from_js_value<'js>(
    ctx: &Ctx<'js>,
    value: JsValue<'js>,
) -> Result<AnchoredTree, DescriptorError> {
    let obj = Object::from_value(value).map_err(|_| DescriptorError::InvalidShape {
        reason: "anchored tree must be an object".to_string(),
    })?;

    let anchor = parse_anchor(&get_required_string_js(&obj, "anchor")?)?;
    let offset = read_f32_pair_js(&obj, "offset")?;

    if !obj.contains_key("root").map_err(js_err)? {
        return Err(DescriptorError::MissingField { field: "root" });
    }
    let root_val: JsValue = obj.get("root").map_err(js_err)?;
    let root = widget_from_js(ctx, root_val)?;
    validate_retained_widget_sources(&root)
        .map_err(|reason| DescriptorError::InvalidShape { reason })?;

    let capture_mode = match get_optional_string_js(&obj, "captureMode")? {
        Some(s) => parse_capture_mode(&s)?,
        None => CaptureMode::Passthrough,
    };
    let initial_focus = get_optional_string_js(&obj, "initialFocus")?;
    let text_entry_target = get_optional_string_js(&obj, "textEntryTarget")?;
    let accessible_name = get_optional_string_js(&obj, "accessibleName")?;
    let role = role_opt_from_js(&obj)?;
    let restore_on_return = get_optional_bool_js(&obj, "restoreOnReturn")?;
    let background = match optional_value_js(&obj, "background")? {
        Some(raw) => Some(parse_tree_background(
            conv::js_to_json(ctx, raw).map_err(js_err)?,
        )?),
        None => None,
    };

    Ok(AnchoredTree {
        anchor,
        offset,
        root,
        capture_mode,
        initial_focus,
        text_entry_target,
        accessible_name,
        role,
        restore_on_return,
        background,
    })
}

pub fn widget_from_js<'js>(ctx: &Ctx<'js>, value: JsValue<'js>) -> Result<Widget, DescriptorError> {
    let obj = Object::from_value(value).map_err(|_| DescriptorError::InvalidShape {
        reason: "widget must be an object".to_string(),
    })?;
    let kind = get_required_string_js(&obj, "kind")?;
    Ok(match kind.as_str() {
        "text" => Widget::Text(text_widget_from_js(ctx, &obj)?),
        "panel" => Widget::Panel(panel_widget_from_js(ctx, &obj)?),
        "image" => Widget::Image(image_widget_from_js(&obj)?),
        "vstack" => Widget::VStack(container_widget_from_js(ctx, &obj, true)?),
        "hstack" => Widget::HStack(container_widget_from_js(ctx, &obj, false)?),
        "grid" => Widget::Grid(grid_widget_from_js(ctx, &obj)?),
        "spacer" => Widget::Spacer(spacer_widget_from_js(&obj)?),
        "glyph" => Widget::Glyph(glyph_widget_from_js(&obj)?),
        "button" => Widget::Button(button_widget_from_js(ctx, &obj)?),
        "slider" => Widget::Slider(slider_widget_from_js(ctx, &obj)?),
        "bar" => Widget::Bar(bar_widget_from_js(ctx, &obj)?),
        "ring" => Widget::Ring(ring_widget_from_js(ctx, &obj)?),
        "announce" => Widget::Announce(announce_widget_from_js(&obj)?),
        other => {
            return Err(DescriptorError::InvalidShape {
                reason: format!("unknown widget `kind` \"{other}\""),
            });
        }
    })
}

pub fn text_widget_from_js<'js>(
    ctx: &Ctx<'js>,
    obj: &Object<'js>,
) -> Result<TextWidget, DescriptorError> {
    Ok(TextWidget {
        content: get_required_string_js(obj, "content")?,
        font_size: get_required_f32_js(obj, "fontSize")?,
        color: color_value_from_js(obj, "color")?,
        id: get_optional_string_js(obj, "id")?,
        focus_neighbors: focus_neighbors_from_js(obj)?,
        font: get_optional_string_js(obj, "font")?,
        font_weight: font_weight_from_js(obj)?,
        font_style: font_style_from_js(obj)?,
        bind: text_bind_from_js(ctx, obj)?,
        style_ranges: style_ranges_from_js(ctx, obj)?,
        visible_when: predicate_opt_from_js(obj, "visibleWhen")?,
        role: role_opt_from_js(obj)?,
        mask: get_optional_bool_js(obj, "mask")?.unwrap_or(false),
        text_shadow: text_shadow_from_js(ctx, obj)?,
    })
}

pub fn panel_widget_from_js<'js>(
    ctx: &Ctx<'js>,
    obj: &Object<'js>,
) -> Result<PanelWidget, DescriptorError> {
    Ok(PanelWidget {
        fill: color_value_from_js(obj, "fill")?,
        border: border_from_js(obj, "border")?,
        id: get_optional_string_js(obj, "id")?,
        focus_neighbors: focus_neighbors_from_js(obj)?,
        bind: panel_bind_from_js(ctx, obj)?,
        style_ranges: style_ranges_from_js(ctx, obj)?,
        visible_when: predicate_opt_from_js(obj, "visibleWhen")?,
        role: role_opt_from_js(obj)?,
    })
}

pub fn image_widget_from_js<'js>(obj: &Object<'js>) -> Result<ImageWidget, DescriptorError> {
    let label = get_optional_string_js(obj, "label")?;
    let decorative = get_optional_bool_js(obj, "decorative")?.unwrap_or(false);
    validate_image_name(label.is_some(), decorative)?;
    let image = ImageWidget {
        asset: get_required_string_js(obj, "asset")?,
        width: get_optional_f32_js(obj, "width")?,
        height: get_optional_f32_js(obj, "height")?,
        id: get_optional_string_js(obj, "id")?,
        focus_neighbors: focus_neighbors_from_js(obj)?,
        label,
        decorative,
        visible_when: predicate_opt_from_js(obj, "visibleWhen")?,
        role: role_opt_from_js(obj)?,
    };
    image
        .validate()
        .map_err(|reason| DescriptorError::InvalidShape { reason })?;
    Ok(image)
}

/// Read a `vstack` (`vertical`) or `hstack` container. An `hstack` never
/// scrolls: an authored `scroll` draws one registration-time warning and is
/// dropped unread (horizontal scrolling is a non-goal).
pub fn container_widget_from_js<'js>(
    ctx: &Ctx<'js>,
    obj: &Object<'js>,
    vertical: bool,
) -> Result<ContainerWidget, DescriptorError> {
    let scroll = if vertical {
        scroll_from_js(obj)?
    } else {
        if optional_value_js(obj, "scroll")?.is_some() {
            warn_hstack_scroll_ignored(get_optional_string_js(obj, "id")?.as_deref());
        }
        None
    };
    Ok(ContainerWidget {
        gap: spacing_value_from_js(obj, "gap")?,
        padding: spacing_value_from_js(obj, "padding")?,
        align: parse_align(&get_required_string_js(obj, "align")?)?,
        width: validate_stack_width(get_optional_f32_js(obj, "width")?)
            .map_err(|reason| DescriptorError::InvalidShape { reason })?,
        scroll,
        fill: color_value_opt_from_js(obj, "fill")?,
        border: border_from_js(obj, "border")?,
        id: get_optional_string_js(obj, "id")?,
        focus_neighbors: focus_neighbors_from_js(obj)?,
        focus: focus_policy_from_js(obj)?,
        local_state: local_state_from_js(obj)?,
        visible_when: predicate_opt_from_js(obj, "visibleWhen")?,
        role: role_opt_from_js(obj)?,
        children: children_from_js(ctx, obj)?,
    })
}

/// Read a container's optional `scroll: { maxHeight }` viewport. A present
/// `maxHeight` that is not a finite number greater than zero is a named error.
fn scroll_from_js<'js>(obj: &Object<'js>) -> Result<Option<ScrollProps>, DescriptorError> {
    let Some(scroll) = optional_object_js(obj, "scroll")? else {
        return Ok(None);
    };
    let max_height = validate_scroll_max_height(get_required_f32_js(&scroll, "maxHeight")?)
        .map_err(|reason| DescriptorError::InvalidShape { reason })?;
    Ok(Some(ScrollProps { max_height }))
}

/// Read a container's optional `localState` declaration (M13 G1b, Task 5): the
/// stable `scope` id plus the `cells` map of declared initial values. Absent
/// returns `None` (a localState-less container). The cell value shapes mirror the
/// `CellInit` wire form: a bare number/boolean/string or a length-4 RGBA array.
pub fn local_state_from_js<'js>(obj: &Object<'js>) -> Result<Option<LocalState>, DescriptorError> {
    let Some(ls) = optional_object_js(obj, "localState")? else {
        return Ok(None);
    };
    let scope = get_required_string_js(&ls, "scope")?;
    let cells_obj = optional_object_js(&ls, "cells")?.ok_or(DescriptorError::InvalidShape {
        reason: "`localState.cells` must be an object".to_string(),
    })?;
    let mut cells = std::collections::BTreeMap::new();
    for key in cells_obj.keys::<String>() {
        let key = key.map_err(js_err)?;
        let value: JsValue = cells_obj.get(&*key).map_err(js_err)?;
        cells.insert(key, cell_init_from_js(value)?);
    }
    Ok(Some(LocalState { scope, cells }))
}

/// Read one declared cell initial value (M13 G1b, Task 5) from a JS value: a
/// number, boolean, string, or length-4 numeric array. Any other shape is a hard
/// error (a cell must seed a usable value).
pub fn cell_init_from_js(value: JsValue) -> Result<CellInit, DescriptorError> {
    if let Some(b) = value.as_bool() {
        return Ok(CellInit::Boolean(b));
    }
    if let Some(n) = value.as_number() {
        return Ok(CellInit::Number(n));
    }
    if let Some(s) = value.as_string() {
        return Ok(CellInit::String(s.to_string().map_err(js_err)?));
    }
    if value.is_array() {
        let arr = read_f32_array_n_js::<4>(&value, "localState.cells[*]")?;
        return Ok(CellInit::Array(arr));
    }
    Err(DescriptorError::InvalidShape {
        reason: "a `localState` cell must be a number, boolean, string, or length-4 array"
            .to_string(),
    })
}

pub fn grid_widget_from_js<'js>(
    ctx: &Ctx<'js>,
    obj: &Object<'js>,
) -> Result<GridWidget, DescriptorError> {
    Ok(GridWidget {
        gap: spacing_value_from_js(obj, "gap")?,
        padding: spacing_value_from_js(obj, "padding")?,
        align: parse_align(&get_required_string_js(obj, "align")?)?,
        cols: get_required_u32_js(obj, "cols")?,
        scroll: scroll_from_js(obj)?,
        id: get_optional_string_js(obj, "id")?,
        focus_neighbors: focus_neighbors_from_js(obj)?,
        focus: focus_policy_from_js(obj)?,
        visible_when: predicate_opt_from_js(obj, "visibleWhen")?,
        role: role_opt_from_js(obj)?,
        children: children_from_js(ctx, obj)?,
    })
}

pub fn glyph_widget_from_js<'js>(obj: &Object<'js>) -> Result<GlyphWidget, DescriptorError> {
    Ok(GlyphWidget {
        command: get_required_string_js(obj, "command")?,
        id: get_optional_string_js(obj, "id")?,
        visible_when: predicate_opt_from_js(obj, "visibleWhen")?,
        text_shadow: text_shadow_from_js(obj.ctx(), obj)?,
    })
}

pub fn spacer_widget_from_js<'js>(obj: &Object<'js>) -> Result<SpacerWidget, DescriptorError> {
    Ok(SpacerWidget {
        flex_grow: get_required_f32_js(obj, "flexGrow")?,
        id: get_optional_string_js(obj, "id")?,
        visible_when: predicate_opt_from_js(obj, "visibleWhen")?,
        role: role_opt_from_js(obj)?,
    })
}

pub fn button_widget_from_js<'js>(
    ctx: &Ctx<'js>,
    obj: &Object<'js>,
) -> Result<ButtonWidget, DescriptorError> {
    let label = get_optional_string_js(obj, "label")?;
    let labelled_by = get_optional_string_js(obj, "labelledBy")?;
    validate_interactive_name("button", label.is_some(), labelled_by.is_some())?;
    Ok(ButtonWidget {
        id: get_required_string_js(obj, "id")?,
        label,
        labelled_by,
        on_press: get_required_string_js(obj, "onPress")?,
        focus_neighbors: focus_neighbors_from_js(obj)?,
        repeat_on_hold: repeat_policy_opt_from_js(obj, "repeatOnHold")?,
        selected: predicate_opt_from_js(obj, "selected")?,
        checked: predicate_opt_from_js(obj, "checked")?,
        bind: predicate_opt_from_js(obj, "bind")?,
        style_ranges: style_ranges_from_js(ctx, obj)?,
        disabled: get_optional_bool_js(obj, "disabled")?.unwrap_or(false),
        visible_when: predicate_opt_from_js(obj, "visibleWhen")?,
        role: role_opt_from_js(obj)?,
        value_text: value_text_from_js(obj)?,
        text_shadow: text_shadow_from_js(ctx, obj)?,
    })
}

/// A button's optional `valueText`: an array of `{ when?, text }` cases, each
/// `when` an array of predicates. Absent or null reads as no cases.
fn value_text_from_js<'js>(obj: &Object<'js>) -> Result<Vec<ValueTextCase>, DescriptorError> {
    if !obj.contains_key("valueText").map_err(js_err)? {
        return Ok(Vec::new());
    }
    let raw: JsValue = obj.get("valueText").map_err(js_err)?;
    if raw.is_null() || raw.is_undefined() {
        return Ok(Vec::new());
    }
    let cases: Array = obj
        .get("valueText")
        .map_err(|_| DescriptorError::InvalidShape {
            reason: "`valueText` must be an array".to_string(),
        })?;
    let mut out = Vec::with_capacity(cases.len());
    for i in 0..cases.len() {
        let item: JsValue = cases.get(i).map_err(js_err)?;
        let case = Object::from_value(item).map_err(|_| DescriptorError::InvalidShape {
            reason: format!("`valueText[{i}]` must be an object"),
        })?;
        let mut when = Vec::new();
        let raw_when: JsValue = case.get("when").map_err(js_err)?;
        if !raw_when.is_null() && !raw_when.is_undefined() {
            let conditions: Array =
                case.get("when")
                    .map_err(|_| DescriptorError::InvalidShape {
                        reason: format!("`valueText[{i}].when` must be an array of predicates"),
                    })?;
            for j in 0..conditions.len() {
                let item: JsValue = conditions.get(j).map_err(js_err)?;
                let condition =
                    Object::from_value(item).map_err(|_| DescriptorError::InvalidShape {
                        reason: format!("`valueText[{i}].when[{j}]` must be a predicate object"),
                    })?;
                when.push(predicate_from_js(&condition, "valueText.when")?);
            }
        }
        out.push(ValueTextCase {
            when,
            text: get_required_string_js(&case, "text")?,
        });
    }
    Ok(out)
}

pub fn slider_widget_from_js<'js>(
    ctx: &Ctx<'js>,
    obj: &Object<'js>,
) -> Result<SliderWidget, DescriptorError> {
    let label = get_optional_string_js(obj, "label")?;
    let labelled_by = get_optional_string_js(obj, "labelledBy")?;
    validate_interactive_name("slider", label.is_some(), labelled_by.is_some())?;
    Ok(SliderWidget {
        id: get_required_string_js(obj, "id")?,
        label,
        labelled_by,
        bind: slider_bind_from_js(ctx, obj, "bind")?
            .ok_or(DescriptorError::MissingField { field: "bind" })?,
        min: get_required_f32_js(obj, "min")?,
        max: get_required_f32_js(obj, "max")?,
        step: get_required_f32_js(obj, "step")?,
        value_display: slider_value_display_from_js(obj)?,
        captures_nav: string_array_from_js(obj, "capturesNav")?,
        focus_neighbors: focus_neighbors_from_js(obj)?,
        disabled: get_optional_bool_js(obj, "disabled")?.unwrap_or(false),
        visible_when: predicate_opt_from_js(obj, "visibleWhen")?,
        role: role_opt_from_js(obj)?,
        text_shadow: text_shadow_from_js(ctx, obj)?,
    })
}

fn slider_value_display_from_js<'js>(
    obj: &Object<'js>,
) -> Result<Option<SliderValueDisplay>, DescriptorError> {
    let Some(display) = optional_object_js(obj, "valueDisplay")? else {
        return Ok(None);
    };
    let decimal_places = get_optional_f32_js(&display, "decimalPlaces")?;
    let decimal_places = match decimal_places {
        Some(value)
            if value.is_finite() && value.fract() == 0.0 && (0.0..=6.0).contains(&value) =>
        {
            Some(value as u8)
        }
        Some(_) => {
            return Err(DescriptorError::InvalidShape {
                reason: "`slider.valueDisplay.decimalPlaces` must be an integer between 0 and 6"
                    .to_string(),
            });
        }
        None => None,
    };
    let display = SliderValueDisplay {
        min: get_required_f32_js(&display, "min")?,
        max: get_required_f32_js(&display, "max")?,
        suffix: get_optional_string_js(&display, "suffix")?.unwrap_or_default(),
        decimal_places,
    };
    display
        .validate()
        .map_err(|reason| DescriptorError::InvalidShape { reason })?;
    Ok(Some(display))
}

pub fn bar_widget_from_js<'js>(
    ctx: &Ctx<'js>,
    obj: &Object<'js>,
) -> Result<BarWidget, DescriptorError> {
    let visible_when = predicate_opt_from_js(obj, "visibleWhen")?;
    let exit_fade = bar_exit_fade_from_js(obj)?;
    let bar = BarWidget {
        bind: slider_bind_from_js(ctx, obj, "bind")?
            .ok_or(DescriptorError::MissingField { field: "bind" })?,
        max: bar_max_from_js(obj)?,
        fill: color_value_from_js(obj, "fill")?,
        background: color_value_from_js(obj, "background")?,
        width: optional_bar_dimension_js(obj, "width")?,
        height: optional_bar_dimension_js(obj, "height")?,
        id: get_optional_string_js(obj, "id")?,
        style_ranges: style_ranges_from_js(ctx, obj)?,
        visible_when,
        exit_fade,
        role: role_opt_from_js(obj)?,
    };
    bar.validate()
        .map_err(|reason| DescriptorError::InvalidShape { reason })?;
    Ok(bar)
}

pub fn ring_widget_from_js<'js>(
    ctx: &Ctx<'js>,
    obj: &Object<'js>,
) -> Result<RingWidget, DescriptorError> {
    let ring = RingWidget {
        diameter: get_required_f32_js(obj, "diameter")?,
        radius: scalar_value_from_js(ctx, obj, "radius")?,
        radius_range: ring_radius_range_from_js(obj)?,
        thickness: scalar_value_from_js(ctx, obj, "thickness")?,
        start_angle: scalar_value_opt_from_js(ctx, obj, "startAngle")?,
        sweep: scalar_value_opt_from_js(ctx, obj, "sweep")?,
        fill: color_value_from_js(obj, "fill")?,
        track: color_value_opt_from_js(obj, "track")?,
        id: get_optional_string_js(obj, "id")?,
        visible_when: predicate_opt_from_js(obj, "visibleWhen")?,
        role: role_opt_from_js(obj)?,
    };
    ring.validate()
        .map_err(|reason| DescriptorError::InvalidShape { reason })?;
    Ok(ring)
}

fn ring_radius_range_from_js<'js>(
    obj: &Object<'js>,
) -> Result<Option<RingRadiusRange>, DescriptorError> {
    let Some(range) = optional_object_js(obj, "radiusRange")? else {
        return Ok(None);
    };
    Ok(Some(RingRadiusRange {
        input_max: get_required_f32_js(&range, "inputMax")?,
        min: get_required_f32_js(&range, "min")?,
        max: get_required_f32_js(&range, "max")?,
    }))
}

fn optional_bar_dimension_js<'js>(
    obj: &Object<'js>,
    field: &'static str,
) -> Result<Option<f32>, DescriptorError> {
    get_optional_f32_js(obj, field)
}

fn bar_exit_fade_from_js<'js>(obj: &Object<'js>) -> Result<Option<BarExitFade>, DescriptorError> {
    let Some(fade) = optional_object_js(obj, "exitFade")? else {
        return Ok(None);
    };
    let duration_ms = get_required_f32_js(&fade, "durationMs")?;
    Ok(Some(BarExitFade { duration_ms }))
}

/// Read an `announce` widget (M13 G2): a required `text` and an optional
/// `priority` (`"polite"`|`"assertive"`, default polite). A garbled shape — a
/// non-string `text`, a missing `text`, an empty `text`, or an unknown
/// `priority` — is a named load-time error.
pub fn announce_widget_from_js<'js>(obj: &Object<'js>) -> Result<AnnounceWidget, DescriptorError> {
    let text = get_required_string_js(obj, "text")?;
    if text.is_empty() {
        return Err(DescriptorError::InvalidShape {
            reason: "`announce.text` must be a non-empty string".to_string(),
        });
    }
    Ok(AnnounceWidget {
        text,
        priority: match get_optional_string_js(obj, "priority")? {
            Some(s) => parse_priority(&s)?,
            None => Priority::Polite,
        },
        visible_when: predicate_opt_from_js(obj, "visibleWhen")?,
    })
}

// --- JS leaf-field readers --------------------------------------------------

/// Read `children` straight into a `Vec<Widget>`. An absent or null array yields
/// the empty vec — the container's `children: []` form — so an empty container
/// parses cleanly without depending on the JSON empty-table/array convention.
pub fn children_from_js<'js>(
    ctx: &Ctx<'js>,
    obj: &Object<'js>,
) -> Result<Vec<Widget>, DescriptorError> {
    if !obj.contains_key("children").map_err(js_err)? {
        return Ok(Vec::new());
    }
    let raw: JsValue = obj.get("children").map_err(js_err)?;
    if raw.is_null() || raw.is_undefined() {
        return Ok(Vec::new());
    }
    let arr: Array = obj
        .get("children")
        .map_err(|_| DescriptorError::InvalidShape {
            reason: "`children` must be an array of widgets".to_string(),
        })?;
    let mut out = Vec::with_capacity(arr.len());
    for i in 0..arr.len() {
        let item: JsValue = arr.get(i).map_err(js_err)?;
        out.push(widget_from_js(ctx, item)?);
    }
    Ok(out)
}
