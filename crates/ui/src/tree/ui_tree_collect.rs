// The retained `UiTree`'s draw-list collection walk (`collect_node`): emits the
// tree background, then reads each laid-out node's `NodeContext` into
// device-pixel quads / shaped-text runs, applying bound values, tweens, and
// styleRanges. A second `impl UiTree` block.
// See: context/lib/ui.md §1 (retained tree), §3 (display vs. authoritative value)

use std::collections::HashMap;
use std::sync::OnceLock;

use taffy::prelude::NodeId;

use super::super::style_ranges::evaluate;
use super::super::text::FaceRequest;
use super::super::theme::UiTheme;
use super::super::{UiInstance, UiRingInstance, UiText};
use postretro_entities::SlotValue;

use super::CellValues;
use super::bindings::{DrawWalkCtx, bound_scalar_value};
use super::draw::{
    UiDrawData, bar_max_value, bar_slot_value, intersect_rects, linear_rgba_to_srgb_u8,
    project_border, project_rect, resolve_panel_fill, resolve_text, style_text_value, style_value,
};
use super::node_context::{NodeContext, RingScalar, VisibilityState};
use super::predicate::evaluate_predicate;
use super::scroll::{ScrollState, scroll_offset};
use super::text_shadow::shadow_in_device_px;
use super::ui_tree::UiTree;

impl UiTree {
    /// Read the cached taffy layout back into a fresh `UiDrawData`, resolving any
    /// bound text/panel nodes against the live `slot_values`. Pure read-back — it
    /// assumes layout is already computed for `device_size` (the caller's gate
    /// ran the compute when needed). Shared by the fresh path (`build_draw_data`,
    /// which calls it every frame) and the retained path (which calls it only
    /// when the draw list needs rebuilding). `time_seconds` is the frame's
    /// dt-accumulated clock the styleRange pulse/flash effects advance against.
    pub(super) fn collect_draw_data(
        &self,
        device_size: [u32; 2],
        slot_values: &HashMap<String, SlotValue>,
        cell_values: &CellValues,
        time_seconds: f64,
    ) -> UiDrawData {
        // Place the root on the logical canvas: anchor it, then back
        // the root's top-left out by the anchor fraction of the root's size (the
        // anchor is both the canvas reference point and the root's pivot). This
        // mirrors `layout::project_element`'s pivot math, but applied ONCE to the
        // whole tree, with taffy-relative child positions added underneath.
        let placement = self.placement(device_size);
        let mut data = UiDrawData::default();
        // The background is paint op 0, beneath every root widget. It covers
        // the device backbuffer with cover fit, and an unknown image size
        // simply skips it.
        if let Some(background) = &self.background
            && let Some(instance) = background.instance(device_size)
        {
            data.push_image(background.image(), instance);
        }
        append_draw_data_from_layout(
            &self.taffy,
            self.root,
            placement.root_origin,
            placement.scale,
            slot_values,
            cell_values,
            time_seconds,
            &self.visibility,
            &self.scroll.states,
            &mut data,
        );
        data
    }
}

/// Read a pre-computed taffy subtree into device-pixel draw data, reusing
/// `data`'s storage: the presentation one-shot layout's entry to the lowering
/// the retained tree also uses ([`append_draw_data_from_layout`]). Presentation
/// passes a `[0.0, 0.0]` root origin so its list is relative to its
/// world-projected anchor rather than an anchored placement on the canvas, and
/// calls this every frame so its bounded quads/text/image batches stay at a warm
/// allocation high-water mark.
#[allow(clippy::too_many_arguments)]
pub(super) fn collect_draw_data_from_layout_into(
    taffy: &taffy::prelude::TaffyTree<NodeContext>,
    root: NodeId,
    root_origin: [f32; 2],
    scale: f32,
    slot_values: &HashMap<String, SlotValue>,
    cell_values: &CellValues,
    time_seconds: f64,
    visibility: &HashMap<NodeId, VisibilityState>,
    scroll: &[ScrollState],
    data: &mut UiDrawData,
) {
    data.clear_preserving_capacity();
    append_draw_data_from_layout(
        taffy,
        root,
        root_origin,
        scale,
        slot_values,
        cell_values,
        time_seconds,
        visibility,
        scroll,
        data,
    );
}

/// Append a laid-out subtree's paint ops after whatever `data` already holds
/// (the retained tree's background, or nothing).
#[allow(clippy::too_many_arguments)]
fn append_draw_data_from_layout(
    taffy: &taffy::prelude::TaffyTree<NodeContext>,
    root: NodeId,
    root_origin: [f32; 2],
    scale: f32,
    slot_values: &HashMap<String, SlotValue>,
    cell_values: &CellValues,
    time_seconds: f64,
    visibility: &HashMap<NodeId, VisibilityState>,
    scroll: &[ScrollState],
    data: &mut UiDrawData,
) {
    // Style-range colors are literal by this point. Keep the evaluator's inert
    // theme process-static so collection never rebuilds token maps.
    static INERT_THEME: OnceLock<UiTheme> = OnceLock::new();
    let inert_theme = INERT_THEME.get_or_init(UiTheme::engine_default);
    let walk = DrawWalkCtx {
        scale,
        slot_values,
        cell_values,
        time_seconds,
        inert_theme,
        scroll,
    };
    collect_node(taffy, root, root_origin, &walk, visibility, data);
}

fn collect_node(
    taffy: &taffy::prelude::TaffyTree<NodeContext>,
    node: NodeId,
    ref_origin: [f32; 2],
    walk: &DrawWalkCtx<'_>,
    visibility: &HashMap<NodeId, VisibilityState>,
    data: &mut UiDrawData,
) {
    // Reactive visibility (M13 G2, Task 2b): a `Display::None` node (normally
    // a false `visibleWhen`) and its entire subtree draw nothing — skip the
    // whole subtree so zero quads/glyphs are emitted. An exit-fading Bar stays
    // drawable while its predicate is false; otherwise the node remains in the
    // taffy tree but is hidden, so this only affects the draw, not structure.
    if taffy.style(node).expect("node has a style").display == taffy::prelude::Display::None {
        return;
    }
    let DrawWalkCtx {
        scale,
        slot_values,
        cell_values,
        time_seconds,
        inert_theme,
        scroll,
    } = *walk;
    let layout = taffy.layout(node).expect("node has computed layout");
    let context = taffy.get_node_context(node);

    match context {
        Some(NodeContext::Panel {
            fill,
            border,
            bind_scope,
            bind,
            last_resolved,
            tween,
            style_ranges,
            style_state,
        }) => {
            // A bound panel resolves its fill from the slot snapshot; an
            // absent/malformed slot falls back to the literal `fill`. For a
            // TWEENED bind whose driver has produced an eased display fill
            // (`tween` is `Some` and `last_resolved` holds it), render that
            // eased fill instead of re-resolving the raw slot — so the
            // per-channel easing reaches the draw. The fresh/splash path never
            // populates `tween`, so it resolves the target directly (inert).
            let mut fill = match (tween, last_resolved) {
                (Some(_), Some(eased)) => *eased,
                _ => resolve_panel_fill(
                    bind.as_ref(),
                    bind_scope.as_deref(),
                    *fill,
                    slot_values,
                    cell_values,
                ),
            };
            // styleRanges overrides the fill: the bound numeric
            // value maps to a band color + pulse/flash. Its band colors were
            // pre-resolved to literals at build, so the evaluator's theme arg
            // is inert here. The base color is the resolved `fill` above (a
            // band with no color keeps it).
            if let Some(ranges) = style_ranges
                && let Some(value) = style_value(
                    bind.as_ref(),
                    bind_scope.as_deref(),
                    slot_values,
                    cell_values,
                )
            {
                fill = evaluate(
                    ranges,
                    value,
                    fill,
                    inert_theme,
                    &mut style_state.borrow_mut(),
                    time_seconds,
                );
            }
            let rect = project_rect(ref_origin, layout, scale);
            data.push_quad(UiInstance::panel(rect, fill, [0.0; 4]));
            if let Some(border) = border {
                data.push_border(&border.texture, project_border(rect, border, scale));
            }
        }
        Some(NodeContext::Image { asset, .. }) => {
            // White-tinted image quad grouped by its `asset` key so the
            // renderer can bind the matching texture for that group. UV/full-
            // texture defaults apply. Quads for the same key concatenate into
            // one batch; the renderer resolves the key→bind-group at encode.
            let rect = project_rect(ref_origin, layout, scale);
            data.push_image(asset, UiInstance::image(rect));
        }
        Some(NodeContext::Bar {
            bind_scope,
            bind,
            min,
            max,
            fill,
            background,
            thumb,
            exit_fade: _,
            last_resolved,
            last_max_resolved: _,
            tween,
            style_ranges,
            style_state,
        }) => {
            let exit = visibility
                .get(&node)
                .and_then(|state| state.bar_exit_fade.as_ref())
                .and_then(|fade| {
                    fade.alpha_at(time_seconds).map(|alpha| {
                        (
                            alpha,
                            fade.captured_value
                                .expect("active exit fade captures its bar value"),
                            fade.captured_max
                                .expect("active exit fade captures its bar denominator"),
                        )
                    })
                });
            // Background quad fills the whole laid-out rect.
            let rect = project_rect(ref_origin, layout, scale);
            let mut background_color = *background;
            if let Some((alpha, _, _)) = exit {
                background_color[3] *= alpha;
            }
            data.push_quad(UiInstance::panel(rect, background_color, [0.0; 4]));

            // The displayed value: the eased tween display when active (the
            // styleRanges/fill-fraction contract reads the value the widget
            // RENDERS, which mid-tween is the display value), else the raw slot
            // `Number`. The fresh/splash path never tweens, so it reads the slot.
            let (value, max_value) = match exit {
                Some((_, value, max)) => (value, max),
                None => (
                    match (tween, last_resolved) {
                        (Some(_), Some(displayed)) => *displayed,
                        _ => bar_slot_value(bind, bind_scope.as_deref(), slot_values, cell_values),
                    },
                    bar_max_value(max, slot_values),
                ),
            };
            let range = max_value - *min;
            let fraction = if range > 0.0 {
                ((value - *min) / range).clamp(0.0, 1.0)
            } else {
                0.0
            };

            // styleRanges recolors the fill from the normalized displayed
            // fraction. Text/panel pass their displayed scalar directly; a
            // bar's rendered scalar is its fill fraction.
            let mut fill_color = *fill;
            if let Some(ranges) = style_ranges {
                fill_color = evaluate(
                    ranges,
                    fraction,
                    fill_color,
                    inert_theme,
                    &mut style_state.borrow_mut(),
                    time_seconds,
                );
            }
            if let Some((alpha, _, _)) = exit {
                fill_color[3] *= alpha;
            }

            // Fill quad: same top-left/height, width scaled by the fraction.
            // Snap to whole device pixels like the background rect.
            let fill_width = (rect[2] * fraction).round();
            if fill_width > 0.0 {
                let fill_rect = [rect[0], rect[1], fill_width, rect[3]];
                data.push_quad(UiInstance::panel(fill_rect, fill_color, [0.0; 4]));
            }
            if let Some(mut thumb_color) = *thumb {
                if let Some((alpha, _, _)) = exit {
                    thumb_color[3] *= alpha;
                }
                let thumb_width = (4.0 * scale).max(2.0).min(rect[2]);
                let center = rect[0] + rect[2] * fraction;
                let thumb_x =
                    (center - thumb_width * 0.5).clamp(rect[0], rect[0] + rect[2] - thumb_width);
                data.push_quad(UiInstance::panel(
                    [thumb_x.round(), rect[1], thumb_width.round(), rect[3]],
                    thumb_color,
                    [0.0; 4],
                ));
            }
        }
        Some(NodeContext::Ring {
            diameter,
            radius,
            radius_range,
            thickness,
            start_angle,
            sweep,
            fill,
            track,
        }) => {
            let radius = ring_scalar_value(radius, slot_values, cell_values);
            let radius = radius_range.as_ref().map_or(radius, |range| {
                let fraction = (radius / range.input_max).clamp(0.0, 1.0);
                range.min + (range.max - range.min) * fraction
            });
            let thickness = ring_scalar_value(thickness, slot_values, cell_values);
            let start_angle = ring_scalar_value(start_angle, slot_values, cell_values);
            let sweep = ring_scalar_value(sweep, slot_values, cell_values);

            // Dynamic values are allowed outside descriptor-time literal limits,
            // but non-finite values cannot cross the CPU→renderer boundary.
            if !diameter.is_finite()
                || *diameter <= 0.0
                || !radius.is_finite()
                || !thickness.is_finite()
            {
                return;
            }
            // Clamp only while lowering to SDF geometry. Retained state holds the
            // raw eased source, so a radius that briefly exceeds the layout box
            // returns naturally once its source/ease comes back in range.
            let radius = radius.clamp(0.0, *diameter / 2.0);
            let thickness = thickness.clamp(0.0, radius);
            if radius <= 0.0 || thickness <= 0.0 {
                return;
            }

            // Collector-side snap guarantees that a nearly-full resolved sweep
            // reaches the shader's seamless full-circle path exactly.
            const FULL_CIRCLE_EPSILON_DEGREES: f32 = 1.0e-3;
            let rect = project_rect(ref_origin, layout, scale);
            let radius = radius * scale;
            let thickness = thickness * scale;
            // A track is a full annulus behind the shape, sharing the resolved
            // radius and thickness regardless of the arc's start/sweep.
            if let Some(track) = track {
                data.push_ring(UiRingInstance {
                    rect,
                    color: *track,
                    radius,
                    thickness,
                    start_angle: 0.0,
                    sweep: std::f32::consts::TAU,
                });
            }
            // Track geometry deliberately ignores arc angles. A non-finite
            // start/sweep or a non-positive sweep suppresses only the shape.
            if !start_angle.is_finite() || !sweep.is_finite() {
                return;
            }
            let mut sweep = sweep.min(360.0);
            if sweep <= 0.0 {
                return;
            }
            if (sweep - 360.0).abs() <= FULL_CIRCLE_EPSILON_DEGREES {
                sweep = 360.0;
            }
            data.push_ring(UiRingInstance {
                rect,
                color: *fill,
                radius,
                thickness,
                start_angle: start_angle.to_radians(),
                sweep: sweep.to_radians(),
            });
        }
        Some(NodeContext::Text {
            content,
            font_size,
            color,
            family,
            weight,
            style,
            bind_scope,
            bind,
            number_presentation,
            last_resolved,
            tween,
            style_ranges,
            style_state,
            predicate_bind,
            predicate_scope,
            value_text,
            mask,
            shadow,
            ..
        }) => {
            // A bound text node resolves its drawn string from the slot
            // snapshot (through the optional `{}` format template); an absent
            // slot falls back to the literal `content`. Layout already used
            // the literal `content` (or the resolved/displayed string in
            // `last_resolved`) for measurement (see `layout_leaf`), so
            // resolution only swaps the rendered string, never the geometry.
            //
            // For a TWEENED bind whose driver has produced a displayed value
            // (`tween` is `Some`, with the rounded/formatted display string in
            // `last_resolved`), render that string so the eased value reaches
            // the draw and matches what the measure seam shaped. The
            // fresh/splash path never populates `tween`, so it resolves the
            // target directly (inert).
            //
            // A button's `valueText` was resolved into `last_resolved` before
            // layout on both build paths, so the draw shows the string the
            // measure seam shaped.
            let resolved = match (tween, last_resolved, value_text) {
                (Some(_), Some(displayed), _) | (_, Some(displayed), Some(_)) => displayed.clone(),
                (_, None, Some(_)) => content.clone(),
                _ => {
                    let resolved = resolve_text(
                        bind.as_ref(),
                        bind_scope.as_deref(),
                        content,
                        slot_values,
                        cell_values,
                        number_presentation.as_ref(),
                    );
                    if *mask {
                        super::draw::mask_text(&resolved)
                    } else {
                        resolved
                    }
                }
            };
            // styleRanges overrides the run's color: the bound
            // value (the eased tween display when a tween is active, else the
            // raw slot number) maps to a band color + pulse/flash. Band colors
            // were pre-resolved to literals at build, so the theme arg is inert.
            let color = match style_ranges {
                Some(ranges) => {
                    // A button's `bind` Predicate (M13 G2) is the styleRanges
                    // value source when present: resolve it to 0.0/1.0 (the
                    // author-wired self-highlight). An ordinary text node has no
                    // predicate, so it reads the bound numeric slot via
                    // `style_text_value` (the eased tween display when active).
                    let value = match predicate_bind {
                        Some(p) => Some(evaluate_predicate(
                            p,
                            predicate_scope.as_deref(),
                            slot_values,
                            cell_values,
                        )),
                        None => style_text_value(
                            bind.as_ref(),
                            bind_scope.as_deref(),
                            tween.as_ref(),
                            slot_values,
                            cell_values,
                        ),
                    };
                    match value {
                        Some(value) => evaluate(
                            ranges,
                            value,
                            *color,
                            inert_theme,
                            &mut style_state.borrow_mut(),
                            time_seconds,
                        ),
                        None => *color,
                    }
                }
                None => *color,
            };
            // Device-pixel top-left + device-scaled font size; color converts
            // linear RGBA -> sRGB [u8; 4] at draw-list build time. The run is
            // laid out in flow (its container's `align` centers it on the
            // measured run width), so no per-node centering shift is applied.
            let rect = project_rect(ref_origin, layout, scale);
            let mut text = UiText::new(
                resolved,
                [rect[0], rect[1]],
                font_size * scale,
                linear_rgba_to_srgb_u8(color),
                // The theme-resolved face carried on the node, so the drawn
                // line shapes against the one the measure seam sized it with.
                FaceRequest {
                    family,
                    weight: *weight,
                    style: *style,
                },
            );
            text.shadow = shadow.map(|shadow| shadow_in_device_px(shadow, scale));
            data.push_text(text);
        }
        None => {}
    }

    // Recurse into children: each child's reference origin is this node's
    // reference origin plus the child's taffy-relative location. A scroll
    // container shifts its children up by its offset and clips them to its
    // viewport (within any enclosing viewport); its own backdrop, drawn
    // above, stays under the enclosing clip only.
    let scroll_offset = scroll_offset(scroll, node);
    let enclosing_clip = data.clip();
    if scroll_offset.is_some() {
        let viewport = project_rect(ref_origin, layout, scale);
        data.set_clip(Some(match enclosing_clip {
            Some(clip) => intersect_rects(clip, viewport),
            None => viewport,
        }));
    }
    let dy = scroll_offset.unwrap_or(0.0);
    for child in taffy.children(node).expect("node children resolve") {
        let child_layout = taffy.layout(child).expect("child has layout");
        let child_origin = [
            ref_origin[0] + child_layout.location.x,
            ref_origin[1] + child_layout.location.y - dy,
        ];
        collect_node(taffy, child, child_origin, walk, visibility, data);
    }
    if scroll_offset.is_some() {
        data.set_clip(enclosing_clip);
    }
}

fn ring_scalar_value(
    value: &RingScalar,
    slot_values: &HashMap<String, SlotValue>,
    cell_values: &CellValues,
) -> f32 {
    match value {
        RingScalar::Literal(value) => *value,
        RingScalar::Bound {
            source,
            bind_scope,
            last_resolved,
            tween,
        } => match (tween, last_resolved) {
            (Some(_), Some(displayed)) => *displayed,
            _ => bound_scalar_value(source, bind_scope.as_deref(), slot_values, cell_values),
        },
    }
}
