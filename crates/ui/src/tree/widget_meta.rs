// Widget-accessor helpers, the taffy measure-seam callback, and reactive-
// visibility harvesting for the retained UI tree. These read the descriptor
// model that the focus walk and the layout build both consult.
// See: context/lib/ui.md §1 (retained tree), §4 (interaction / focus)

use std::collections::HashMap;

use taffy::prelude::{NodeId, Size, Style, TaffyTree};
use taffy::{LayoutInput, LayoutOutput};

use super::super::descriptor::{
    BindSource, FocusNeighbors as DescriptorFocusNeighbors, LocalState, Predicate, Widget,
};
use super::super::layout::device_scale;
use super::ImageSizes;
use super::draw::{FocusNeighbors, NodeInteraction};
use super::node_context::{BarExitFadeState, NodeContext, VisibilityState};
use crate::text::{FaceRequest, FontSystem, measure_run};

/// The single taffy measure-seam chokepoint: wrap `measure_node` in taffy's
/// `compute_leaf_layout` so style-driven sizing (explicit sizes, min/max,
/// padding, border) composes with the content measurement. Every
/// `compute_layout_with_measure` call site routes through here. `scale` is the
/// device scale the frame draws at: text measures at its device size.
pub fn layout_leaf(
    inputs: LayoutInput,
    style: &Style,
    node_context: Option<&mut NodeContext>,
    font_system: &mut FontSystem,
    image_sizes: &ImageSizes,
    scale: f32,
) -> LayoutOutput {
    taffy::compute_leaf_layout(
        inputs,
        style,
        // No `calc()` lengths are authored, so nothing to resolve.
        |_, _| 0.0,
        |known_dimensions, _available_space| {
            measure_node(
                known_dimensions,
                node_context,
                font_system,
                image_sizes,
                scale,
            )
        },
    )
}

/// Whether text laid out for `last_viewport` must be measured again to draw at
/// `scale`. Snapped text changes its logical width with the scale, while the
/// logical canvas stays the same at every size of one aspect ratio, so taffy's
/// cache cannot tell.
pub(super) fn text_is_stale(last_viewport: Option<[u32; 2]>, scale: f32) -> bool {
    last_viewport.is_some_and(|last| device_scale(last) != scale)
}

/// Dirty every text among `nodes`, so the next layout measures it again.
pub(super) fn mark_text_nodes_dirty(taffy: &mut TaffyTree<NodeContext>, nodes: &[NodeId]) {
    for &node in nodes {
        if matches!(taffy.get_node_context(node), Some(NodeContext::Text { .. })) {
            taffy.mark_dirty(node).expect("node exists in its own tree");
        }
    }
}

/// taffy measure callback: resolve a leaf's intrinsic size from its content.
/// Text nodes shape their `content` through `font_system` as it will draw and
/// report the real shaped-run extent; image nodes report their asset's natural
/// reference size from `image_sizes` (both content-driven — size from the real
/// asset/glyphs, not a wire-level number). Every other node has no intrinsic
/// content, so it reports the size taffy already knows (`known_dimensions`,
/// defaulting each unset axis to zero — the node sizes from its style/flex slot).
fn measure_node(
    known_dimensions: Size<Option<f32>>,
    node_context: Option<&mut NodeContext>,
    font_system: &mut FontSystem,
    image_sizes: &ImageSizes,
    scale: f32,
) -> Size<f32> {
    match node_context {
        Some(NodeContext::Text {
            content,
            font_size,
            family,
            weight,
            style,
            last_resolved,
            ..
        }) => {
            // Measure the live bound string when the retained diff has resolved
            // one (so a content change re-measures correctly); otherwise the
            // literal `content` — the fresh/splash path never resolves, so it
            // always measures the literal, unchanged from before.
            let measured = last_resolved.as_deref().unwrap_or(content);
            // Shape against the node's theme-resolved face so a node measures
            // against the same one it draws with (a monospace or strong run
            // sizes differently from the regular body face).
            let face = FaceRequest {
                family,
                weight: *weight,
                style: *style,
            };
            let (width, height) = measure_run(font_system, measured, *font_size, face, scale);
            // Honor any axis taffy has already pinned (e.g. an explicit/stretched
            // size); measure only the unconstrained axes.
            Size {
                width: known_dimensions.width.unwrap_or(width),
                height: known_dimensions.height.unwrap_or(height),
            }
        }
        Some(NodeContext::Image {
            asset,
            width,
            height,
        }) => {
            // Natural reference size keyed by asset. An unregistered key collapses
            // the image to zero (it simply does not contribute size/draw) — the
            // renderer pre-registers every key it references.
            let natural = image_sizes.get(asset).copied().unwrap_or([0.0, 0.0]);
            if width.is_none() && height.is_none() {
                return Size {
                    width: known_dimensions.width.unwrap_or(natural[0]),
                    height: known_dimensions.height.unwrap_or(natural[1]),
                };
            }
            // A sized image's style pins its authored axes, so taffy usually
            // already knows them; prefer the resolved size so a shrunk axis
            // still drives the aspect of the other.
            let [width, height] = authored_image_size(
                natural,
                known_dimensions.width.or(*width),
                known_dimensions.height.or(*height),
            );
            Size { width, height }
        }
        _ => Size {
            width: known_dimensions.width.unwrap_or(0.0),
            height: known_dimensions.height.unwrap_or(0.0),
        },
    }
}

/// Lay out an image with at least one pinned axis: both pinned give that exact
/// box; one pinned derives the other from the `natural` aspect (zero when the
/// asset's size is unknown).
fn authored_image_size(natural: [f32; 2], width: Option<f32>, height: Option<f32>) -> [f32; 2] {
    let [natural_width, natural_height] = natural;
    match (width, height) {
        (Some(width), Some(height)) => [width, height],
        (Some(width), None) if natural_width > 0.0 => {
            [width, width * natural_height / natural_width]
        }
        (None, Some(height)) if natural_height > 0.0 => {
            [height * natural_width / natural_height, height]
        }
        (width, height) => [width.unwrap_or(0.0), height.unwrap_or(0.0)],
    }
}

/// A widget's authored id (borrowed), or `None` for a passive kind with no
/// authored id. `button`/`slider` always carry one (required by the schema).
pub fn widget_id(widget: &Widget) -> Option<&String> {
    match widget {
        Widget::Text(w) => w.id.as_ref(),
        Widget::Panel(w) => w.id.as_ref(),
        Widget::Image(w) => w.id.as_ref(),
        Widget::Spacer(w) => w.id.as_ref(),
        Widget::VStack(w) | Widget::HStack(w) => w.id.as_ref(),
        Widget::Grid(w) => w.id.as_ref(),
        Widget::Button(w) => Some(&w.id),
        Widget::Slider(w) => Some(&w.id),
        Widget::Bar(w) => w.id.as_ref(),
        Widget::Ring(w) => w.id.as_ref(),
        Widget::Glyph(w) => w.id.as_ref(),
        Widget::Announce(_) => None,
    }
}

/// A widget's authored id and exported neighbor overrides, for the focus-rect
/// export. Whether a widget is a focus stop is decided by `widget_interaction`,
/// not by an id: an interactive kind carries a required id, a passive id is only
/// a reference target. `focus_neighbors` is honored only on interactive widgets.
pub fn focus_meta(widget: &Widget) -> (Option<&String>, FocusNeighbors) {
    let neighbors = authored_focus_neighbors(widget)
        .map(Into::into)
        .unwrap_or_default();
    (widget_id(widget), neighbors)
}

/// The `focusNeighbors` a widget kind can author, or `None` for kinds with no
/// such field (`spacer`, `bar`, `ring`, `announce`).
pub fn authored_focus_neighbors(widget: &Widget) -> Option<&DescriptorFocusNeighbors> {
    match widget {
        Widget::Text(w) => Some(&w.focus_neighbors),
        Widget::Panel(w) => Some(&w.focus_neighbors),
        Widget::Image(w) => Some(&w.focus_neighbors),
        Widget::VStack(w) | Widget::HStack(w) => Some(&w.focus_neighbors),
        Widget::Grid(w) => Some(&w.focus_neighbors),
        Widget::Button(w) => Some(&w.focus_neighbors),
        Widget::Slider(w) => Some(&w.focus_neighbors),
        Widget::Spacer(_)
        | Widget::Bar(_)
        | Widget::Ring(_)
        | Widget::Glyph(_)
        | Widget::Announce(_) => None,
    }
}

/// The interaction metadata for an interactive widget, or
/// `None` for passive nodes. `button` carries its activation reaction; `slider`
/// its bound-value step parameters. The focus-rect export attaches this so the
/// app can drive activation/value-step from the focused node id. `track` supplies a
/// slider's laid-out track rect; no other widget calls it.
pub fn widget_interaction(
    widget: &Widget,
    track: impl FnOnce() -> [f32; 4],
) -> Option<NodeInteraction> {
    match widget {
        Widget::Button(w) => Some(NodeInteraction::Button {
            on_press: w.on_press.clone(),
            repeat_on_hold: w.repeat_on_hold.map(Into::into),
        }),
        Widget::Slider(w) => Some(NodeInteraction::Slider {
            slot: w.bind.source.slot().unwrap_or_default().to_string(),
            min: w.min,
            max: w.max,
            step: w.step,
            captures_nav: w.captures_nav.clone(),
            track: track(),
        }),
        _ => None,
    }
}

/// Whether `widget` is an interactive focus stop (`button`/`slider`), per
/// `widget_interaction` — kept in sync with it. Takes no layout and clones none
/// of the widget's fields, for callers that need only the boolean.
pub fn is_interactive(widget: &Widget) -> bool {
    matches!(widget, Widget::Button(_) | Widget::Slider(_))
}

/// The `localState` scope a container opens for the focus walk's `{ local }`
/// predicate resolution, or `None`. Only `vstack`/`hstack` (`ContainerWidget`)
/// declare a scope; `grid` carries none. Mirrors `build_stack`'s `child_scope` so
/// the focus walk resolves a `selected`/`checked` `{ local }` predicate against the
/// same scope the draw build's bind resolution uses.
pub fn container_local_scope(widget: &Widget) -> Option<&str> {
    match widget {
        Widget::VStack(w) | Widget::HStack(w) => local_state_scope(w.local_state.as_ref()),
        _ => None,
    }
}

/// Resolve a widget's a11y state for the focus-rect readback (M13 G2):
/// `(selected, checked, disabled)`. `selected`/`checked` are a button's optional
/// `Predicate`s resolved against the frame snapshot to `1.0`/`0.0` (`None` when the
/// widget declares no predicate or is not a button). `disabled` is the button's or
/// slider's `disabled` bit (`false` for every other kind). The engine draws no
/// highlight from selected/checked — they are a11y metadata only.
pub fn widget_a11y_state(
    widget: &Widget,
    scope: Option<&str>,
    slot_values: &HashMap<String, postretro_entities::SlotValue>,
    cell_values: &super::CellValues,
) -> (Option<f32>, Option<f32>, bool) {
    let resolve = |p: &Predicate| {
        let predicate_scope = match &p.source {
            BindSource::Local { .. } => scope,
            BindSource::Slot { .. } | BindSource::Fact { .. } => None,
        };
        super::predicate::evaluate_predicate(p, predicate_scope, slot_values, cell_values)
    };
    match widget {
        Widget::Button(w) => (
            w.selected.as_ref().map(resolve),
            w.checked.as_ref().map(resolve),
            w.disabled,
        ),
        Widget::Slider(w) => (None, None, w.disabled),
        _ => (None, None, false),
    }
}

/// The role a widget authors, if any (not its implicit kind role).
pub fn authored_role(widget: &Widget) -> Option<super::super::descriptor::Role> {
    match widget {
        Widget::Text(w) => w.role,
        Widget::Panel(w) => w.role,
        Widget::Image(w) => w.role,
        Widget::VStack(w) | Widget::HStack(w) => w.role,
        Widget::Grid(w) => w.role,
        Widget::Spacer(w) => w.role,
        Widget::Button(w) => w.role,
        Widget::Slider(w) => w.role,
        Widget::Bar(w) => w.role,
        Widget::Ring(w) => w.role,
        Widget::Glyph(_) | Widget::Announce(_) => None,
    }
}

/// The focus policy a container declares, or `None` for leaves and policy-less
/// containers. A declaring container opens a focus group whose members are the
/// interactive descendants nested under it through any passive containers, up to
/// the next nested focus-policy container (which opens its own group).
pub fn container_focus_policy(widget: &Widget) -> Option<&super::super::descriptor::FocusPolicy> {
    match widget {
        Widget::VStack(w) | Widget::HStack(w) => w.focus.as_ref(),
        Widget::Grid(w) => w.focus.as_ref(),
        _ => None,
    }
}

/// A container's `children` for the lockstep focus walk, or `None` for leaves.
pub fn widget_children(widget: &Widget) -> Option<&[Widget]> {
    match widget {
        Widget::VStack(w) | Widget::HStack(w) => Some(&w.children),
        Widget::Grid(w) => Some(&w.children),
        _ => None,
    }
}

/// A widget's optional `visibleWhen` reactive-visibility predicate.
/// Lives on every widget variant; `None` means the node is always visible.
/// Harvested in lockstep with the taffy tree (`harvest_visibility`) so the diff
/// can toggle the matching node's taffy `Display`.
fn widget_visible_when(widget: &Widget) -> Option<&Predicate> {
    match widget {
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

/// Harvest reactive-visibility state in lockstep with the just-built taffy tree
/// (M13 G2, Task 2b). `build_node` maps each descriptor widget to one outer taffy
/// node, with descriptor children kept in order; a widget may privately compose
/// draw-only descendants beneath that outer node. Records a `VisibilityState` for
/// every descriptor node carrying a `visibleWhen` predicate. Each predicate carries
/// its nearest enclosing `localState` scope so a `{ local }` predicate resolves
/// against the same scope the draw/focus walks use; a `{ slot }` predicate carries
/// `None`. Nodes with no `visibleWhen` never enter the map and stay visible.
pub fn harvest_visibility(
    taffy: &TaffyTree<NodeContext>,
    widget: &Widget,
    node: NodeId,
    scope: Option<&str>,
    out: &mut HashMap<NodeId, VisibilityState>,
) {
    if let Some(predicate) = widget_visible_when(widget) {
        // A `{ local }` predicate resolves against the nearest enclosing scope; a
        // `{ slot }` predicate reads the store and needs no scope.
        // Own-scope caveat: a container's own `visibleWhen` referencing its OWN
        // `localState` cell resolves against the PARENT scope here (the child scope
        // is opened after this block). It silently resolves 0.0 (cell not found).
        // The intended pattern places the cell on a parent container, or uses
        // Switch which injects `visibleWhen` on children — neither hits this case.
        let pred_scope = match &predicate.source {
            BindSource::Local { .. } => scope.map(str::to_string),
            BindSource::Slot { .. } | BindSource::Fact { .. } => None,
        };
        // Capture the authored `Display` (`Grid` for a grid, `Flex`/default
        // otherwise) so a hide→show flip restores the right one.
        let visible_display = taffy.style(node).expect("node has a style").display;
        out.insert(
            node,
            VisibilityState {
                predicate: predicate.clone(),
                scope: pred_scope,
                visible_display,
                prev: None,
                // The build step carries this narrow draw policy on the Bar's
                // node context; harvest it into mutable visibility state where
                // the retained clock/capture belongs.
                bar_exit_fade: match taffy.get_node_context(node) {
                    Some(NodeContext::Bar {
                        exit_fade: Some(fade),
                        ..
                    }) => Some(BarExitFadeState::new(fade.duration_ms)),
                    _ => None,
                },
            },
        );
    }

    // A container declaring its own `localState` opens a scope for its subtree
    // (mirrors `build_stack`); children inherit otherwise.
    let child_scope = container_local_scope(widget).or(scope);

    if let Some(children) = widget_children(widget) {
        let taffy_children = taffy.children(node).expect("node children resolve");
        for (child_widget, child_node) in children.iter().zip(taffy_children) {
            harvest_visibility(taffy, child_widget, child_node, child_scope, out);
        }
    }
}

/// Harvest image nodes in descriptor/taffy lockstep so retained layout can
/// re-measure them when renderer-owned image-size availability changes after a
/// tree has already cached a zero-size missing lookup.
pub fn harvest_image_nodes(
    taffy: &TaffyTree<NodeContext>,
    widget: &Widget,
    node: NodeId,
    out: &mut Vec<NodeId>,
) {
    if matches!(widget, Widget::Image(_)) {
        out.push(node);
    }

    if let Some(children) = widget_children(widget) {
        let taffy_children = taffy.children(node).expect("node children resolve");
        for (child_widget, child_node) in children.iter().zip(taffy_children) {
            harvest_image_nodes(taffy, child_widget, child_node, out);
        }
    }
}

/// The scope id a container's `localState` declaration opens, if any. `None`
/// when the container declares no `localState`, so its subtree
/// inherits the enclosing scope.
pub(super) fn local_state_scope(local_state: Option<&LocalState>) -> Option<&str> {
    local_state.map(|ls| ls.scope.as_str())
}
