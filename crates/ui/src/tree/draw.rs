// Device-pixel projection, draw-data assembly, value→string/fill resolution, and
// the exported hit-test / focus rect-list types for the retained UI tree.
// See: context/lib/ui.md §1 (retained tree), §4 (interaction / focus)

use std::collections::HashMap;

use taffy::prelude::Layout;
use unicode_segmentation::UnicodeSegmentation;

use super::super::descriptor::{
    BarMax, BindSource, Border, ColorValue, PanelBind, PressTarget, SliderBind, TextBind,
};
use super::super::layout::Anchor;
use super::super::{UiBorder, UiDrawList, UiInstance, UiRingInstance, UiText};
use postretro_entities::SlotValue;

use super::CellValues;
use super::predicate::lookup_bound;
use super::style::TweenState;

// --- Hit-test / focus rect-list export ---------------------------------------

/// Focus-traversal kind exported with a focus group. The descriptor twin
/// (`descriptor::FocusKind`) is converted into this at export so the app-side
/// focus engine carries no descriptor dependency on the wire enum's serde derive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FocusKind {
    Linear,
    Spatial,
}

/// Hold-to-repeat timing exported with a focus group (milliseconds). Mirrors
/// `descriptor::RepeatPolicy`; carried on the focus rect list so the app-side
/// focus engine's dt-clocked repeat timer reads the container's declared cadence.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RepeatPolicy {
    pub initial_delay_ms: f32,
    pub interval_ms: f32,
}

/// Per-direction id overrides exported with a focusable node. A set direction
/// wins over the container policy: nav that way jumps straight to the named node.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FocusNeighbors {
    pub up: Option<String>,
    pub down: Option<String>,
    pub left: Option<String>,
    pub right: Option<String>,
}

/// One focusable/interactive node in the exported hit-test/focus rect list: its
/// authored id (stable across structural rebuilds), device-pixel rect
/// `[x, y, w, h]`, painter z (tree order — later = higher), the index of the
/// focus group that governs its directional traversal (if any), and its neighbor
/// overrides. The app-side focus engine consumes this the FOLLOWING frame (the
/// reverse of the app→renderer snapshot's N→N+1 contract).
#[derive(Debug, Clone, PartialEq)]
pub struct FocusRect {
    pub id: String,
    pub rect: [f32; 4],
    pub z: u32,
    /// Index into `FocusRectList::groups` of the nearest ancestor container that
    /// declares a focus policy, or `None` when no ancestor governs this node.
    pub group: Option<usize>,
    pub neighbors: FocusNeighbors,
    /// Interaction metadata for an interactive widget: a
    /// `button`'s activation reaction or a `slider`'s value-step parameters. The
    /// export emits only interactive widgets, so an exported rect always carries
    /// `Some`; hand-built lists (engine tests) may leave it `None`. The app reads this
    /// off the focused node to fire activation (button `on_press`) or to apply a
    /// captured nav step (slider), keeping the focus engine widget-agnostic.
    pub interaction: Option<NodeInteraction>,
    /// Resolved a11y `aria-selected` state (M13 G2): a button's `selected`
    /// [`Predicate`] resolved against the frame snapshot to `1.0`/`0.0`. `None` when
    /// the widget declares no `selected`. This is a11y METADATA carried on the
    /// readback — the engine draws NO highlight from it (the author wires the visual
    /// highlight through `styleRanges`); the app surfaces it to the a11y layer.
    ///
    /// [`Predicate`]: super::super::descriptor::Predicate
    pub selected: Option<f32>,
    /// Resolved a11y `aria-checked` state (M13 G2): a button's `checked`
    /// [`Predicate`] resolved against the frame snapshot. `None` when undeclared.
    /// Like `selected`, a11y-only — no engine-drawn highlight.
    ///
    /// [`Predicate`]: super::super::descriptor::Predicate
    pub checked: Option<f32>,
    /// Disabled bit (M13 G2): a button/slider's `disabled` field. A disabled
    /// focusable is non-interactive and a11y-disabled. Populated here AND honored
    /// in nav/activation: `input/ui_focus.rs` skips disabled nodes during
    /// navigation and pointer focus, and the App activation gate blocks activation
    /// on a disabled focused node. Both sides are complete.
    pub disabled: bool,
    /// For a `role: "tab"` stop inside a `role: "tablist"` container: which
    /// tablist (numbered in tree order). The bumpers step through a tablist's
    /// tabs; `None` for every other stop.
    pub tablist: Option<usize>,
    /// The device-pixel `[x, y, w, h]` viewport that clips this stop when it
    /// sits inside a scroll container (the intersection of every scrolling
    /// ancestor's viewport); `None` when nothing clips it. Pointer hits test
    /// against `rect` within `clip`, so a click on a scroll container's clipped
    /// area reaches nothing hidden there. Nav still uses the full `rect`: a
    /// fully clipped stop stays focusable and scrolls into view.
    pub clip: Option<[f32; 4]>,
}

/// Per-node interaction metadata exported with an interactive focusable node.
/// The app resolves the focused node's interaction to route a button's reserved
/// UI action or named reaction on confirm/click, or to step a slider's bound
/// value on a captured nav intent and emit the `setState` write.
#[derive(Debug, Clone, PartialEq)]
pub enum NodeInteraction {
    /// A `button`: activation (confirm/click) routes `on_press` through the App's
    /// reserved-action, named-reaction or ask seam.
    /// `repeat_on_hold`, when present, opts the button into activation-repeat: a
    /// HELD confirm re-fires `on_press` on the focus engine's hold-to-repeat clock
    /// (on-screen keyboard backspace pattern). Absent keeps the single-fire rule
    /// (one activation per press).
    Button {
        on_press: PressTarget,
        repeat_on_hold: Option<RepeatPolicy>,
    },
    /// A `slider`: a captured nav wire in `captures_nav` steps the bound slot's
    /// value by `step` within `[min, max]` and emits a `setState` write on the N+1
    /// frame. `"nav.left"`/`"nav.down"` decrease the value, `"nav.right"`/`"nav.up"`
    /// increase it; any other captured name is swallowed (focus does not move) but
    /// leaves the value unchanged. A pointer press on `track` sets the value under
    /// the cursor.
    Slider {
        slot: String,
        min: f32,
        max: f32,
        step: f32,
        captures_nav: Vec<String>,
        /// Device-pixel `[x, y, w, h]` of the drawn track, whose left edge is `min`
        /// and right edge `max`. Narrower than the stop's `rect`, which also holds
        /// the readout.
        track: [f32; 4],
    },
}

/// A focus group exported from a container that declares a `focus` policy: its
/// traversal kind, wrap flag, optional repeat cadence, and the indices (into
/// `FocusRectList::rects`) of the interactive widgets whose nearest focus-policy
/// ancestor is this container (through any passive containers), in tree order.
/// The focus engine moves focus within a group by its policy.
#[derive(Debug, Clone, PartialEq)]
pub struct FocusGroup {
    pub kind: FocusKind,
    pub wrap: bool,
    pub repeat: Option<RepeatPolicy>,
    /// Indices into `FocusRectList::rects` of this group's members, tree order.
    pub members: Vec<usize>,
    /// The enclosing focus group, when this container sits inside another
    /// focus-policy container. A directional move this group cannot answer
    /// continues there, where this group is one candidate by its `bounds`.
    pub parent: Option<usize>,
    /// Device-pixel `[x, y, w, h]` of the declaring container.
    pub bounds: [f32; 4],
    /// The axis a linear group answers: a `VStack` is vertical, an `HStack`
    /// horizontal, a `Grid` both (`None`).
    pub axis: Option<FocusAxis>,
}

/// A linear focus group's layout axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FocusAxis {
    Vertical,
    Horizontal,
}

/// The flat hit-test / focus rect list exported once per draw-data build: every
/// focusable node's id+rect+z+group, plus the focus groups their containers
/// declared. The renderer publishes this back to the app (the reverse twin of the
/// app→renderer `UiReadSnapshot`); the focus engine reads it the next frame to
/// move focus, resolve pointer hits (topmost z), and drive the repeat timer.
///
/// "Focusable" means an interactive widget (`button`, `slider`). Passive nodes —
/// text, images, layout containers — never export, whether they carry an authored
/// `id` or sit inside a focus group.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct FocusRectList {
    pub rects: Vec<FocusRect>,
    pub groups: Vec<FocusGroup>,
    /// The tree's `initialFocus` (from the `AnchoredTree` envelope): the node id
    /// focus starts on when this tree becomes the active (top) stack tree. `None`
    /// selects the first focusable node in tree order.
    pub initial_focus: Option<String>,
    /// Whether a pop that reveals this tree restores its saved focus: the
    /// tree's `restoreOnReturn`, on unless the tree opts out. A fresh push
    /// always lands on initial focus.
    pub restore_on_return: bool,
    /// The registry name and scope tier of the tree this list was exported
    /// from. A press resolves against last frame's export, so the stack's top
    /// at activation cannot attribute it; this stamp can. `None` when no tree
    /// was drawn.
    pub owner: Option<FocusRectOwner>,
}

/// The tree a [`FocusRectList`] was exported from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FocusRectOwner {
    pub name: String,
    pub tier: crate::modal_stack::ScopeTier,
}

impl From<super::super::descriptor::FocusKind> for FocusKind {
    fn from(kind: super::super::descriptor::FocusKind) -> Self {
        match kind {
            super::super::descriptor::FocusKind::Linear => FocusKind::Linear,
            super::super::descriptor::FocusKind::Spatial => FocusKind::Spatial,
        }
    }
}

impl From<super::super::descriptor::RepeatPolicy> for RepeatPolicy {
    fn from(p: super::super::descriptor::RepeatPolicy) -> Self {
        Self {
            initial_delay_ms: p.initial_delay_ms,
            interval_ms: p.interval_ms,
        }
    }
}

impl From<&super::super::descriptor::FocusNeighbors> for FocusNeighbors {
    fn from(n: &super::super::descriptor::FocusNeighbors) -> Self {
        Self {
            up: n.up.clone(),
            down: n.down.clone(),
            left: n.left.clone(),
            right: n.right.clone(),
        }
    }
}

/// One draw item in a tree's painter-order stream. Payload data stays in the
/// grouped lists (`quads`, `images`, `borders`, `rings`, `texts`); this stream
/// records which payload was emitted at each point in the layout walk, so the
/// renderer can batch without collapsing A/B/A image order or moving focus rings
/// below content.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiPaintOp {
    Quad { index: usize },
    Image { batch: usize, index: usize },
    Border { batch: usize, index: usize },
    Ring { index: usize },
    Text { index: usize },
}

/// A run of consecutive paint ops (`start..end` into `UiDrawData::paint_order`)
/// clipped to one device-pixel `[x, y, w, h]` rect: a scroll container's
/// viewport intersected with any enclosing one. The renderer scissors shape
/// batches and bounds text to it. Ops outside every span are unclipped.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UiClipSpan {
    pub start: usize,
    pub end: usize,
    pub rect: [f32; 4],
}

/// Intersection of two device-pixel `[x, y, w, h]` rects; an empty overlap
/// yields a zero-size rect (never a negative extent).
pub fn intersect_rects(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    let x0 = a[0].max(b[0]);
    let y0 = a[1].max(b[1]);
    let x1 = (a[0] + a[2]).min(b[0] + b[2]);
    let y1 = (a[1] + a[3]).min(b[1] + b[3]);
    [x0, y0, (x1 - x0).max(0.0), (y1 - y0).max(0.0)]
}

/// Computed draw entries from one tree: a device-pixel panel quad `UiDrawList`,
/// per-asset image quad lists, device-positioned shaped-text lines, and the
/// painter-order stream tying them together. The grouped fields remain the
/// stable CPU readback surface; `paint_order` is the renderer's ordering
/// contract.
///
/// Image quads are split out from panels because each `asset` key binds a
/// distinct texture: the renderer resolves the key through its image registry to
/// a bind group, so the tree groups image quads by key rather than folding them
/// into the panel list. `images` preserves first-seen key order for readback;
/// `paint_order` preserves actual draw order, including repeated asset keys.
#[derive(Debug, Default, Clone)]
pub struct UiDrawData {
    pub quads: UiDrawList,
    /// Image quad batches keyed by `asset`, in first-seen order. Each entry is
    /// `(asset_key, quads)`; the renderer binds the key's texture for its quads.
    pub images: Vec<(String, UiDrawList)>,
    /// 9-slice borders keyed by `texture`, in first-seen order. They share the
    /// image key namespace; the renderer finishes each one from its texture's
    /// size.
    pub borders: Vec<(String, Vec<UiBorder>)>,
    /// SDF ring/arc instances in painter-stream order. Unlike image quads they
    /// need no asset-key batch; the renderer owns one dedicated ring pipeline.
    pub rings: Vec<UiRingInstance>,
    pub texts: Vec<UiText>,
    pub paint_order: Vec<UiPaintOp>,
    /// Clipped runs of `paint_order`, ascending and disjoint. Empty (and so
    /// allocation-free to clone) for a tree with no scroll container.
    pub clip_spans: Vec<UiClipSpan>,
    /// The clip the next pushed op records, set by the collector around a
    /// scroll container's children.
    current_clip: Option<[f32; 4]>,
    /// Cleared text records retained for translated presentation aggregation.
    /// Keeping their Strings alive makes repeated content/family copies reuse
    /// capacity instead of allocating at every world-anchor translation.
    spare_texts: Vec<UiText>,
}

impl UiDrawData {
    /// Pre-size the aggregate draw data for a bounded passive-presentation set.
    /// Templates remain author-defined, so these are warm-path estimates rather
    /// than hard limits; vectors still grow safely for a denser subtree.
    pub fn with_estimated_presentation_capacity(instance_count: usize) -> Self {
        let quad_count = instance_count.saturating_mul(4);
        let image_count = instance_count;
        let text_count = instance_count.saturating_mul(2);
        let paint_count = quad_count
            .saturating_add(image_count)
            .saturating_add(text_count);
        Self {
            quads: UiDrawList {
                instances: Vec::with_capacity(quad_count),
            },
            images: Vec::with_capacity(image_count),
            borders: Vec::new(),
            rings: Vec::with_capacity(instance_count),
            texts: Vec::with_capacity(text_count),
            paint_order: Vec::with_capacity(paint_count),
            clip_spans: Vec::new(),
            current_clip: None,
            spare_texts: Vec::with_capacity(text_count),
        }
    }

    /// Clear frame-local items while retaining every backing allocation. Image
    /// batch keys are template assets and remain as empty reusable buckets; a
    /// presentation-template registry replacement drops the whole scratch to
    /// bound keys across hot reloads.
    pub fn clear_preserving_capacity(&mut self) {
        self.quads.clear();
        for (_, list) in &mut self.images {
            list.clear();
        }
        for (_, borders) in &mut self.borders {
            borders.clear();
        }
        self.rings.clear();
        self.spare_texts.append(&mut self.texts);
        self.paint_order.clear();
        self.clip_spans.clear();
        self.current_clip = None;
    }

    /// The clip the next pushed op records (`None` = unclipped).
    pub fn clip(&self) -> Option<[f32; 4]> {
        self.current_clip
    }

    /// Set the clip later pushes record, until the next call. The collector
    /// sets a scroll viewport around its children and restores the enclosing
    /// clip after; the renderer clips a focus ring the same way.
    pub fn set_clip(&mut self, clip: Option<[f32; 4]>) {
        self.current_clip = clip;
    }

    /// The clip recorded for paint op `op` (an index into `paint_order`).
    pub fn paint_clip(&self, op: usize) -> Option<[f32; 4]> {
        let after = self.clip_spans.partition_point(|span| span.start <= op);
        let span = self.clip_spans[..after].last()?;
        (op < span.end).then_some(span.rect)
    }

    /// Record the current clip for the op just pushed at `op`, extending the
    /// last span when it is contiguous and carries the same rect.
    fn note_clip(&mut self, op: usize) {
        let Some(rect) = self.current_clip else {
            return;
        };
        if let Some(last) = self.clip_spans.last_mut()
            && last.end == op
            && last.rect == rect
        {
            last.end += 1;
            return;
        }
        self.clip_spans.push(UiClipSpan {
            start: op,
            end: op + 1,
            rect,
        });
    }

    /// `true` when this tree produced no drawable output. The renderer
    /// early-outs at the composed `UiComposition` level; this per-layer
    /// predicate is test-only.
    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.quads.is_empty()
            && self.texts.is_empty()
            && self.rings.is_empty()
            && self.images.iter().all(|(_, list)| list.is_empty())
            && self.borders.iter().all(|(_, borders)| borders.is_empty())
    }

    pub fn push_quad(&mut self, instance: UiInstance) {
        let index = self.quads.len();
        self.quads.push(instance);
        self.push_op(UiPaintOp::Quad { index });
    }

    pub fn push_image(&mut self, asset: &str, instance: UiInstance) {
        let batch = self.image_batch_index(asset);
        let index = self.images[batch].1.len();
        self.images[batch].1.push(instance);
        self.push_op(UiPaintOp::Image { batch, index });
    }

    pub fn push_border(&mut self, texture: &str, border: UiBorder) {
        let batch = match self.borders.iter().position(|(key, _)| key == texture) {
            Some(batch) => batch,
            None => {
                self.borders.push((texture.to_string(), Vec::new()));
                self.borders.len() - 1
            }
        };
        let index = self.borders[batch].1.len();
        self.borders[batch].1.push(border);
        self.push_op(UiPaintOp::Border { batch, index });
    }

    pub fn push_ring(&mut self, instance: UiRingInstance) {
        let index = self.rings.len();
        self.rings.push(instance);
        self.push_op(UiPaintOp::Ring { index });
    }

    pub fn push_text(&mut self, text: UiText) {
        let index = self.texts.len();
        self.texts.push(text);
        self.push_op(UiPaintOp::Text { index });
    }

    fn push_op(&mut self, op: UiPaintOp) {
        let at = self.paint_order.len();
        self.paint_order.push(op);
        self.note_clip(at);
    }

    fn push_translated_text(&mut self, source: &UiText, offset: [f32; 2], opacity: f32) {
        let mut text = if let Some(mut text) = self.spare_texts.pop() {
            // Exhaustive by destructuring: a field added to `UiText` fails to
            // compile here until a reused record takes it.
            let UiText {
                content,
                position: _,
                font_size,
                color,
                family,
                weight,
                style,
                shadow,
            } = source;
            text.content.clone_from(content);
            text.family.clone_from(family);
            text.weight = *weight;
            text.style = *style;
            text.font_size = *font_size;
            text.color = *color;
            text.shadow = *shadow;
            text
        } else {
            source.clone()
        };
        text.position = [
            source.position[0] + offset[0],
            source.position[1] + offset[1],
        ];
        text.color[3] = (f32::from(source.color[3]) * opacity).round() as u8;
        self.push_text(text);
    }

    /// Append another draw list after translating it in device pixels and
    /// modulating its opacity. Presentation templates lower around `[0, 0]`;
    /// the renderer uses this to place the result at a projected world anchor
    /// without changing taffy's template-relative layout coordinates.
    pub fn append_translated(&mut self, source: &UiDrawData, offset: [f32; 2], opacity: f32) {
        let opacity = opacity.clamp(0.0, 1.0);
        let enclosing_clip = self.current_clip;
        for (at, op) in source.paint_order.iter().enumerate() {
            // A source clip translates with its content.
            self.current_clip = match source.paint_clip(at) {
                Some(clip) => Some([clip[0] + offset[0], clip[1] + offset[1], clip[2], clip[3]]),
                None => enclosing_clip,
            };
            match *op {
                UiPaintOp::Quad { index } => {
                    let mut instance = source.quads.instances[index];
                    instance.rect[0] += offset[0];
                    instance.rect[1] += offset[1];
                    instance.color[3] *= opacity;
                    self.push_quad(instance);
                }
                UiPaintOp::Image { batch, index } => {
                    let (asset, list) = &source.images[batch];
                    let mut instance = list.instances[index];
                    instance.rect[0] += offset[0];
                    instance.rect[1] += offset[1];
                    instance.color[3] *= opacity;
                    self.push_image(asset, instance);
                }
                UiPaintOp::Border { batch, index } => {
                    let (texture, borders) = &source.borders[batch];
                    let mut border = borders[index];
                    border.rect[0] += offset[0];
                    border.rect[1] += offset[1];
                    border.tint[3] *= opacity;
                    self.push_border(texture, border);
                }
                UiPaintOp::Ring { index } => {
                    let mut instance = source.rings[index];
                    instance.rect[0] += offset[0];
                    instance.rect[1] += offset[1];
                    instance.color[3] *= opacity;
                    self.push_ring(instance);
                }
                UiPaintOp::Text { index } => {
                    self.push_translated_text(&source.texts[index], offset, opacity);
                }
            }
        }
        self.current_clip = enclosing_clip;
    }

    /// Mutable handle to the quad list for `asset`, creating an empty list in
    /// first-seen order if the key is new. Kept for tests and readback helpers
    /// that only care about grouped image output. Production collection uses
    /// `push_image` so `paint_order` stays complete.
    pub fn image_quad_for(&mut self, asset: &str) -> &mut UiDrawList {
        let idx = self.image_batch_index(asset);
        &mut self.images[idx].1
    }

    fn image_batch_index(&mut self, asset: &str) -> usize {
        if let Some(idx) = self.images.iter().position(|(k, _)| k == asset) {
            return idx;
        }
        self.images.push((asset.to_string(), UiDrawList::new()));
        self.images.len() - 1
    }
}

/// Project a node's logical rect (origin + taffy size) to a device-pixel
/// `[x, y, w, h]`, snapping each edge to a whole device pixel. The logical
/// canvas starts at the backbuffer's top-left (`layout::logical_canvas_size`),
/// so `device = logical * scale`. Mirrors `layout::project_element`'s edge-snap
/// so abutting nodes stay gap-free.
pub fn project_rect(ref_origin: [f32; 2], layout: &Layout, scale: f32) -> [f32; 4] {
    let dev_left = ref_origin[0] * scale;
    let dev_top = ref_origin[1] * scale;
    let dev_right = dev_left + layout.size.width * scale;
    let dev_bottom = dev_top + layout.size.height * scale;

    let x = dev_left.round();
    let y = dev_top.round();
    [x, y, dev_right.round() - x, dev_bottom.round() - y]
}

/// Lay a node's border out on its device `rect`. The tint was resolved to a
/// literal at tree build.
pub fn project_border(rect: [f32; 4], border: &Border, scale: f32) -> UiBorder {
    let tint = match border.tint {
        ColorValue::Literal(tint) => tint,
        ColorValue::Token(_) => [1.0; 4],
    };
    UiBorder::new(
        rect,
        border.slice,
        border.scale.unwrap_or(1.0) * scale,
        tint,
        border.draw_center,
    )
}

/// Fractional anchor position in `[0,1]` per axis, x right / y down — the same
/// table `layout::Anchor::fractions` exposes (private there), reused here for the
/// whole-tree placement transform.
pub fn anchor_fractions(anchor: Anchor) -> (f32, f32) {
    match anchor {
        Anchor::TopLeft => (0.0, 0.0),
        Anchor::Top => (0.5, 0.0),
        Anchor::TopRight => (1.0, 0.0),
        Anchor::Left => (0.0, 0.5),
        Anchor::Center => (0.5, 0.5),
        Anchor::Right => (1.0, 0.5),
        Anchor::BottomLeft => (0.0, 1.0),
        Anchor::Bottom => (0.5, 1.0),
        Anchor::BottomRight => (1.0, 1.0),
    }
}

/// A masked Text's drawn form: one `*` per grapheme of `text`, empty for empty
/// text. ASCII renders in every bundled typeface.
pub fn mask_text(text: &str) -> String {
    "*".repeat(text.graphemes(true).count())
}

/// Resolve a bound text node's drawn string from the frame's slot snapshot.
/// Unbound (`bind == None`) returns the literal `fallback`. Bound: look up
/// `bind.slot`; if the slot is absent from the snapshot, fall back to the literal
/// `fallback` (no panic, no warn — absence is the normal "slot not written this
/// frame" case). Present: format the value to a string and, if `bind.format` is
/// `Some(template)`, substitute its single `{}` with that string; with no format,
/// the value's bare string is drawn.
/// When `presentation` is present and the source resolves to a number, map and
/// format that number for display only. Non-numeric values preserve the ordinary
/// Text fallback behavior.
pub fn resolve_text(
    bind: Option<&TextBind>,
    bind_scope: Option<&str>,
    fallback: &str,
    slot_values: &HashMap<String, SlotValue>,
    cell_values: &CellValues,
    presentation: Option<&super::node_context::NumberPresentation>,
) -> String {
    let Some(bind) = bind else {
        return fallback.to_string();
    };
    let Some(value) = lookup_bound(&bind.source, bind_scope, slot_values, cell_values) else {
        return fallback.to_string();
    };
    let rendered = presented_slot_value_string(value, bind.decimal_places, presentation);
    match &bind.format {
        // Single-placeholder substitution; multi-value templates are out of
        // scope, so only the first `{}` is replaced.
        Some(template) => template.replacen("{}", &rendered, 1),
        None => rendered,
    }
}

pub(crate) fn presented_slot_value_string(
    value: &SlotValue,
    decimal_places: Option<u8>,
    presentation: Option<&super::node_context::NumberPresentation>,
) -> String {
    match (value, presentation) {
        (SlotValue::Number(value), Some(presentation)) => {
            let mapped = presentation.map(*value);
            let mut rendered = slot_value_string(
                &SlotValue::Number(mapped),
                presentation.decimal_places.or(decimal_places),
            );
            rendered.push_str(&presentation.suffix);
            rendered
        }
        _ => slot_value_string(value, decimal_places),
    }
}

/// A `SlotValue`'s text form. A numeric `decimal_places` setting takes precedence
/// and renders fixed precision; otherwise an integral value prints with no
/// decimals (`42`, not `42.0`) and a fractional value keeps its default float
/// form (`12.5`). `Boolean`/`String`/`Enum` print their natural representation.
/// `Array` has no text rendering (it is the panel-color shape), so it formats to
/// an empty string — a text widget should not bind an array slot.
pub(crate) fn slot_value_string(value: &SlotValue, decimal_places: Option<u8>) -> String {
    match value {
        SlotValue::Number(n) => {
            if let Some(decimal_places) = decimal_places {
                return format!("{n:.precision$}", precision = usize::from(decimal_places));
            }
            if n.fract() == 0.0 && n.is_finite() {
                format!("{}", *n as i64)
            } else {
                n.to_string()
            }
        }
        SlotValue::Boolean(b) => b.to_string(),
        SlotValue::String(s) => s.clone(),
        SlotValue::Enum(e) => e.clone(),
        SlotValue::Array(_) => String::new(),
    }
}

/// Resolve a bound panel's fill from the frame's slot snapshot. Unbound returns
/// the literal `fallback`. Bound: look up `bind.slot`; a `SlotValue::Array` of
/// exactly 4 f32 is used as the linear `[r, g, b, a]` fill. An absent slot falls
/// back silently (the normal "not written this frame" case). A present-but-
/// malformed value (wrong variant, or an array whose length is not 4) falls back
/// to the literal `fallback` with a single `log::warn!` per call. The warn fires
/// once per frame for a genuinely mis-typed slot on BOTH paths: the fresh path
/// (one build per frame) and the retained tweened path (`drive_panel_binding`
/// snaps through here every frame the slot keeps the wrong shape). There is no
/// cross-frame dedup — an authoring error, not per-frame spam.
pub fn resolve_panel_fill(
    bind: Option<&PanelBind>,
    bind_scope: Option<&str>,
    fallback: [f32; 4],
    slot_values: &HashMap<String, SlotValue>,
    cell_values: &CellValues,
) -> [f32; 4] {
    let Some(bind) = bind else {
        return fallback;
    };
    match lookup_bound(&bind.source, bind_scope, slot_values, cell_values) {
        Some(SlotValue::Array(rgba)) if rgba.len() == 4 => [rgba[0], rgba[1], rgba[2], rgba[3]],
        // Absent slot/cell: silent fallback — the value simply was not written
        // this frame, which is expected for an optional binding.
        None => fallback,
        // Present but the wrong shape: an authoring error worth one warn.
        Some(_) => {
            log::warn!(
                "[Renderer] panel bind '{}' is not a length-4 array; using literal fill",
                bind_target_name(&bind.source),
            );
            fallback
        }
    }
}

/// A bind source's display name for diagnostics: the slot's dotted name or the
/// local cell name. Used in warn/skip messages where the bind kind is irrelevant.
pub fn bind_target_name(source: &BindSource) -> &str {
    match source {
        BindSource::Slot { slot } => slot,
        BindSource::Local { local } => local,
        BindSource::Fact { fact } => fact,
        BindSource::Expression(_) => "an expression",
    }
}

/// The scalar value a `text` node's styleRanges maps: the eased tween *display*
/// value when a tween is active on the bind (the styleRanges contract — it
/// evaluates the value the widget renders, which mid-tween is the display value),
/// else the bound slot's `Number`. `None` when there is no bind, the slot is
/// absent, or it is not a `Number` (no value to map — the node keeps its base
/// color). The tween's display is the same eased value the rendered string shows,
/// so the color tracks the displayed number.
pub fn style_text_value(
    bind: Option<&TextBind>,
    bind_scope: Option<&str>,
    tween: Option<&TweenState<f32>>,
    slot_values: &HashMap<String, SlotValue>,
    cell_values: &CellValues,
) -> Option<f32> {
    if let Some(state) = tween {
        return Some(state.display);
    }
    let bind = bind?;
    match lookup_bound(&bind.source, bind_scope, slot_values, cell_values) {
        Some(SlotValue::Number(n)) => Some(*n),
        _ => None,
    }
}

/// The scalar value a `panel` node's styleRanges maps: the bound slot's `Number`.
/// `None` when there is no bind, the slot is absent, or it is not a `Number`. A
/// panel's RGBA fill-tween carries no scalar, so styleRanges on a panel reads the
/// raw numeric slot (a styleRanges panel binds a numeric slot, not the length-4
/// fill array) — the two bind uses are distinct.
/// Seam: unlike `style_text_value` (which returns the eased display value when a
/// tween is active), this path reads the raw slot. A panel's value-tween carries an
/// RGBA fill; a panel styleRanges bind carries a scalar — the two never coexist on
/// one panel, so there is no display value to prefer here.
pub fn style_value(
    bind: Option<&PanelBind>,
    bind_scope: Option<&str>,
    slot_values: &HashMap<String, SlotValue>,
    cell_values: &CellValues,
) -> Option<f32> {
    let bind = bind?;
    match lookup_bound(&bind.source, bind_scope, slot_values, cell_values) {
        Some(SlotValue::Number(n)) => Some(*n),
        _ => None,
    }
}

/// Resolve a `bar`'s bound numeric value from the frame's slot snapshot, or `0.0`
/// when the slot is absent or not a `Number` (a bar with no value reads empty).
/// The bar always binds, so there is no unbound fallback.
pub fn bar_slot_value(
    bind: &SliderBind,
    bind_scope: Option<&str>,
    slot_values: &HashMap<String, SlotValue>,
    cell_values: &CellValues,
) -> f32 {
    match lookup_bound(&bind.source, bind_scope, slot_values, cell_values) {
        Some(SlotValue::Number(n)) => *n,
        _ => 0.0,
    }
}

fn slot_number(slot_values: &HashMap<String, SlotValue>, slot: &str) -> f32 {
    match slot_values.get(slot) {
        Some(SlotValue::Number(value)) => *value,
        _ => 0.0,
    }
}

pub fn bar_max_value(max: &BarMax, slot_values: &HashMap<String, SlotValue>) -> f32 {
    match max {
        BarMax::Literal(value) => *value,
        BarMax::State(reference) => slot_number(slot_values, &reference.slot),
        BarMax::Expression(expression) => slot_number(slot_values, expression.result_key()),
    }
}

/// Convert a linear-RGBA `[f32; 4]` color to sRGB-encoded `[u8; 4]`.
/// RGB channels go through the sRGB transfer function; alpha is linear (stays a
/// straight 0..1 → 0..255 scale). Matches the `UiText` color contract.
pub fn linear_rgba_to_srgb_u8(color: [f32; 4]) -> [u8; 4] {
    let encode = |c: f32| -> u8 {
        let c = c.clamp(0.0, 1.0);
        let srgb = if c <= 0.003_130_8 {
            c * 12.92
        } else {
            1.055 * c.powf(1.0 / 2.4) - 0.055
        };
        (srgb * 255.0).round() as u8
    };
    [
        encode(color[0]),
        encode(color[1]),
        encode(color[2]),
        (color[3].clamp(0.0, 1.0) * 255.0).round() as u8,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paint_order_preserves_repeated_image_assets() {
        let mut data = UiDrawData::default();

        data.push_image("ui/a", UiInstance::image([0.0, 0.0, 8.0, 8.0]));
        data.push_image("ui/b", UiInstance::image([8.0, 0.0, 8.0, 8.0]));
        data.push_image("ui/a", UiInstance::image([16.0, 0.0, 8.0, 8.0]));

        assert_eq!(data.images.len(), 2, "storage stays grouped by asset");
        assert_eq!(data.images[0].0, "ui/a");
        assert_eq!(data.images[0].1.len(), 2);
        assert_eq!(data.images[1].0, "ui/b");
        assert_eq!(
            data.paint_order,
            [
                UiPaintOp::Image { batch: 0, index: 0 },
                UiPaintOp::Image { batch: 1, index: 0 },
                UiPaintOp::Image { batch: 0, index: 1 },
            ],
            "painter stream keeps A/B/A order even though storage batches A together",
        );
    }
}
