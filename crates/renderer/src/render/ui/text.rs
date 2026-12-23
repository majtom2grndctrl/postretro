// glyphon shaped-text half of the UI pass: the glyph atlas and one retained
// renderer per text span, with change-gated prepare and atlas reclaim.
// glyphon's pipeline records into the UI pass alongside `mod.rs`'s.
// See: context/lib/ui.md §5

use super::text_shadow::{ShadowFrame, SpanShadows, TextShadows};
use crate::render::uploads::UploadQueue;
use crate::render::{GpuBuffer, GpuDevice};
#[cfg(debug_assertions)]
use std::collections::HashSet;

use glyphon::{
    Buffer as TextBuffer, Cache as GlyphCache, Color as GlyphColor, Metrics, PrepareError,
    Resolution, Shaping, SwashCache, TextArea, TextAtlas, TextBounds, TextRenderer, Viewport,
};

use postretro_ui::text::{FontSystem, LINE_HEIGHT_FACTOR};
use postretro_ui::{UiText, UiTextShadow};

/// Encodes with text before a reclaim falls due: one CPU-timing window. With
/// prepare gated, trim is the only point where glyphs that no live span draws
/// leave glyphon's in-use set, so without a reclaim a span that changes every
/// frame would grow the atlas without bound. A due reclaim waits for an encode
/// that prepares a changed span, the only kind that can grow the in-use set.
pub(crate) const TEXT_RECLAIM_CADENCE: u32 = 120;

/// glyphon shaped-text state for the UI pass: glyph raster cache, glyphon's own
/// GPU atlas, and the retained span slots. Owned by `UiPass`, which drives it
/// from `encode`. The CPU `FontSystem` is session-owned and threaded in
/// explicitly. All wgpu here is glyphon's own — the quad pipeline in `mod.rs`
/// never touches it, but both record into one render pass.
pub(crate) struct UiTextRenderer {
    /// Per-glyph rasterization cache (CPU). First-glyph rasterization happens on
    /// the first shaped frame via `prepare`, not pre-warmed here.
    swash_cache: SwashCache,
    /// glyphon's shared GPU bind-group/pipeline cache; backs `Viewport`/`Atlas`.
    /// Held to keep the cache alive for the `Viewport`/`TextAtlas` built from it.
    #[allow(dead_code)]
    glyph_cache: GlyphCache,
    /// Device-resolution uniform glyphon maps glyph positions against. glyphon
    /// writes it only when the resolution changes.
    viewport: Viewport,
    /// Built by `TextAtlas::new`, which uses glyphon's default Accurate colour
    /// mode: glyph colours convert to
    /// linear in the shader, and the sRGB UI layer blends in linear space.
    text_atlas: TextAtlas,
    /// Retained span slots, indexed `[layer][span within layer]`. Each owns a
    /// distinct vertex buffer, so every span can be prepared before the render
    /// pass and then recorded at its painter-order position, and an unchanged
    /// span keeps its vertices across frames. Slots persist at their high-water
    /// mark: a reopened menu or a new damage number reuses its renderer and
    /// vertex buffer instead of allocating them again.
    slots: Vec<Vec<TextSlot>>,
    shadows: TextShadows,
    depth_stencil: wgpu::DepthStencilState,
    /// Encodes with text since the last trim, saturating.
    encodes_since_reclaim: u32,
    /// Debug-only guard: counts UI encodes since the last submitted UI command
    /// buffer. A second encode could prepare a span another encode drew from
    /// before either executes. Release builds carry no guard cost (the field and
    /// its uses are `cfg(debug_assertions)`).
    #[cfg(debug_assertions)]
    encode_count: u32,
}

/// One retained text span: its glyphon renderer, its shaped buffers, and the
/// key — everything `prepare` read — its vertices were prepared from.
struct TextSlot {
    renderer: TextRenderer,
    buffers: Vec<TextBuffer>,
    key: SpanKey,
    /// The retained vertices match `key` and may be drawn. False after a failed
    /// prepare, before the first one, and once an encode does not draw the slot.
    key_valid: bool,
    /// The current encode draws this slot.
    drawn: bool,
    /// `prepare` runs on this slot in the current encode: 2 when an atlas-full
    /// recovery prepared it again.
    prepares: u8,
    /// `key` holds inputs whose prepare failed even after a trim. While they
    /// hold, the span retries alone each frame, logs nothing more, and forces
    /// no recovery: trimming again would not make room it lacked after a trim.
    failed_after_trim: bool,
    /// Drawn beneath the letters, and like them only while `key_valid`.
    shadows: SpanShadows,
    /// The span shaped since `shadows` was placed. Glyph masks outlive a
    /// letter-atlas trim, so a forced prepare of unchanged text leaves it unset.
    shadows_stale: bool,
}

/// How a span's inputs compare with its slot this encode.
#[derive(Clone, Copy, PartialEq, Eq)]
enum SpanState {
    /// Drawable vertices prepared from these inputs: draw them.
    Unchanged,
    /// These inputs already failed after a trim: retry alone.
    KnownFailing,
    /// Shape and prepare.
    Changed,
}

/// Everything a span's `prepare` reads. Floats compare by bit pattern, so a
/// settled tween compares equal and any change, however small, does not.
#[derive(Default)]
struct SpanKey {
    texts: Vec<UiText>,
    depth_bits: Vec<u32>,
    /// Each text's scroll-viewport clip, by bit pattern: it sets the area's
    /// `TextBounds`, which `prepare` reads.
    clip_bits: Vec<Option<[u32; 4]>>,
    viewport: [u32; 2],
    font_generation: u64,
}

impl SpanKey {
    fn matches(&self, span: &TextSpan<'_>, viewport: [u32; 2], font_generation: u64) -> bool {
        self.viewport == viewport
            && self.font_generation == font_generation
            && self.texts.len() == span.texts.len()
            && self
                .texts
                .iter()
                .zip(span.texts)
                .all(|(a, b)| same_text(a, b))
            && self.depth_bits.len() == span.depths.len()
            && self
                .depth_bits
                .iter()
                .zip(span.depths)
                .all(|(&bits, depth)| bits == depth.to_bits())
            && self.clip_bits.len() == span.clips.len()
            && self
                .clip_bits
                .iter()
                .zip(span.clips)
                .all(|(&bits, clip)| bits == clip_bits(*clip))
    }

    fn store(&mut self, span: &TextSpan<'_>, viewport: [u32; 2], font_generation: u64) {
        self.texts.clear();
        self.texts.extend_from_slice(span.texts);
        self.depth_bits.clear();
        self.depth_bits
            .extend(span.depths.iter().map(|depth| depth.to_bits()));
        self.clip_bits.clear();
        self.clip_bits
            .extend(span.clips.iter().map(|clip| clip_bits(*clip)));
        self.viewport = viewport;
        self.font_generation = font_generation;
    }
}

fn clip_bits(clip: Option<[f32; 4]>) -> Option<[u32; 4]> {
    clip.map(|clip| clip.map(f32::to_bits))
}

/// Exhaustive by destructuring: a field added to `UiText` fails to compile
/// here until the key covers it.
fn same_text(a: &UiText, b: &UiText) -> bool {
    let UiText {
        content,
        position,
        font_size,
        color,
        family,
        weight,
        style,
        shadow,
    } = a;
    *content == b.content
        && *family == b.family
        && *weight == b.weight
        && *style == b.style
        && *color == b.color
        && font_size.to_bits() == b.font_size.to_bits()
        && position.map(f32::to_bits) == b.position.map(f32::to_bits)
        && shadow.map(shadow_bits) == b.shadow.map(shadow_bits)
}

fn shadow_bits(shadow: UiTextShadow) -> [u32; 9] {
    let UiTextShadow {
        color: [r, g, b, a],
        outline,
        blur,
        offset: [x, y],
        strength,
    } = shadow;
    [r, g, b, a, outline, blur, x, y, strength].map(f32::to_bits)
}

/// One span of the composition, as the gate reads it. Depths and clips are the
/// span's own, one per text; a text's glyph metadata is its index within the
/// span.
pub(crate) struct TextSpan<'a> {
    pub(crate) layer: usize,
    pub(crate) span: usize,
    pub(crate) texts: &'a [UiText],
    pub(crate) depths: &'a [f32],
    /// Per-text device-pixel clip (a scroll viewport); `None` bounds the run
    /// by the whole layer.
    pub(crate) clips: &'a [Option<[f32; 4]>],
}

/// What one encode's prepare phase did.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TextPrepareStats {
    /// Distinct spans whose `prepare` ran. glyphon writes vertices and atlas
    /// texels only inside `prepare`, so zero means no text write.
    pub(crate) spans_prepared: u32,
    /// The atlas in-use set was cleared: a reclaim or an atlas-full recovery.
    pub(crate) trimmed: bool,
    /// Trimmed before the first prepare: the cadence fell due after a change,
    /// or every live span was preparing anyway.
    pub(crate) reclaimed: bool,
    pub(crate) atlas_full_recovered: bool,
    pub(crate) shadow_masks_built: u32,
    /// Buffer writes for shadows; zero while no text changes.
    pub(crate) shadow_uploads: u32,
}

impl UiTextRenderer {
    pub fn new(
        device: &GpuDevice,
        queue: &wgpu::Queue,
        color_format: wgpu::TextureFormat,
        depth_stencil: wgpu::DepthStencilState,
        viewport_uniform: &GpuBuffer,
    ) -> Self {
        // Build glyphon's own GPU/cache state here so `TextAtlas` construction
        // happens in `Renderer::new` (not on the first shaped frame). We do NOT
        // pre-rasterize glyphs — the first-glyph rasterization lands on the first
        // `prepare` (first shaped frame).
        let swash_cache = SwashCache::new();
        let glyph_cache = GlyphCache::new(device);
        let viewport = Viewport::new(device, &glyph_cache);
        // Text draws into the UI target alongside its matching quad pipelines.
        let text_atlas = TextAtlas::new(device, queue, &glyph_cache, color_format);
        let shadows = TextShadows::new(
            device,
            color_format,
            depth_stencil.clone(),
            viewport_uniform,
        );

        Self {
            swash_cache,
            glyph_cache,
            viewport,
            text_atlas,
            slots: Vec::new(),
            shadows,
            depth_stencil,
            encodes_since_reclaim: 0,
            #[cfg(debug_assertions)]
            encode_count: 0,
        }
    }

    /// Count one UI encode against the once-per-submit guard. Called at encode
    /// entry, whether or not the encode prepares: a later encode could prepare a
    /// span this one draws from retained vertices, and the queue-timeline write
    /// would land before both draws.
    pub fn begin_encode(&mut self) {
        #[cfg(debug_assertions)]
        {
            self.encode_count += 1;
            debug_assert!(
                self.encode_count <= 1,
                "UI encoded {} times before submit — a second composition could \
                 overwrite retained text-span buffers another encode draws from \
                 (one UI encode per submit)",
                self.encode_count,
            );
        }
    }

    /// Reset the once-per-submit guard. Called after the command buffer
    /// containing the UI encode is submitted. No-op in release.
    pub fn reset_prepare_guard(&mut self) {
        #[cfg(debug_assertions)]
        {
            self.encode_count = 0;
        }
    }

    /// Run the composition's prepare phase. A span whose key matches its slot's
    /// skips shaping and `prepare` and draws its retained vertices. A reclaim
    /// trims the atlas and then prepares every live span, all before the pass
    /// opens. It runs when every live span is preparing anyway (a viewport or
    /// font change, or every slot returning), on the first encode with a changed
    /// span once `TEXT_RECLAIM_CADENCE` has fallen due, and at once when glyphon
    /// reports the atlas full. Trimming first keeps every live span's glyphs in
    /// glyphon's in-use set, which is all that protects a skipped span's atlas
    /// texels from eviction until the next trim.
    pub fn prepare_spans(
        &mut self,
        font_system: &mut FontSystem,
        device: &GpuDevice,
        queue: &wgpu::Queue,
        viewport: [u32; 2],
        spans: &[TextSpan<'_>],
    ) -> TextPrepareStats {
        #[cfg(debug_assertions)]
        debug_assert_unique_slots(spans);
        for slot in self.slots.iter_mut().flatten() {
            slot.drawn = false;
            slot.prepares = 0;
        }
        let mut stats = TextPrepareStats::default();
        if spans.is_empty() {
            // No reclaim on a zero-text frame: the cadence counts encodes with
            // text, so a reclaim that falls due moves to the next one.
            self.forget_undrawn_slots();
            return stats;
        }

        self.viewport.update(
            queue,
            Resolution {
                width: viewport[0],
                height: viewport[1],
            },
        );

        self.encodes_since_reclaim = self.encodes_since_reclaim.saturating_add(1);
        let font_generation = font_system.generation();
        let mut any_changed = false;
        let mut none_unchanged = true;
        for span in spans {
            match self.span_state(span, viewport, font_generation) {
                SpanState::Unchanged => none_unchanged = false,
                SpanState::Changed => any_changed = true,
                SpanState::KnownFailing => {}
            }
        }
        // The in-use set grows only on frames that prepare a change, so a due
        // cadence waits for one and trims ahead of it; a settled UI never
        // reclaims. A frame where no span can keep its vertices trims for free,
        // and keeps a resize drag — every font size new each frame — from
        // growing the atlas with sizes no span draws any more.
        let reclaim =
            any_changed && (none_unchanged || self.encodes_since_reclaim >= TEXT_RECLAIM_CADENCE);
        if reclaim {
            self.trim();
            stats.trimmed = true;
            stats.reclaimed = true;
        }

        let pass = PreparePass {
            viewport,
            force: reclaim,
            last_chance: false,
        };
        if self
            .prepare_pass(font_system, device, queue, spans, pass)
            .is_err()
        {
            // Atlas-full recovery, once per encode: trim, then every live span
            // prepares again — those already prepared this encode included — in
            // this same prepare phase.
            self.trim();
            stats.trimmed = true;
            stats.atlas_full_recovered = true;
            let pass = PreparePass {
                viewport,
                force: true,
                last_chance: true,
            };
            let _ = self.prepare_pass(font_system, device, queue, spans, pass);
        }

        self.forget_undrawn_slots();
        stats.spans_prepared = self
            .slots
            .iter()
            .flatten()
            .filter(|slot| slot.prepares > 0)
            .count() as u32;
        stats
    }

    /// Place the shadows of every span whose letters changed and prepared, and
    /// record the masks they lack. Runs after `prepare_spans`, before the UI
    /// pass opens.
    #[allow(clippy::too_many_arguments)]
    pub fn prepare_shadows(
        &mut self,
        font_system: &mut FontSystem,
        device: &GpuDevice,
        uploads: &UploadQueue,
        encoder: &mut wgpu::CommandEncoder,
        viewport: [u32; 2],
        spans: &[TextSpan<'_>],
        timestamps: Option<wgpu::RenderPassTimestampWrites<'_>>,
        stats: &mut TextPrepareStats,
    ) {
        let mut frame = ShadowFrame {
            font_system,
            swash_cache: &mut self.swash_cache,
            device,
            uploads,
            viewport,
        };
        for span in spans {
            let slot = &mut self.slots[span.layer][span.span];
            if slot.key_valid && std::mem::take(&mut slot.shadows_stale) {
                self.shadows
                    .place_span(&mut frame, span, &slot.buffers, &mut slot.shadows, stats);
            }
        }
        self.shadows
            .build_masks(device, uploads, encoder, timestamps, stats);
    }

    fn span_state(
        &self,
        span: &TextSpan<'_>,
        viewport: [u32; 2],
        font_generation: u64,
    ) -> SpanState {
        let Some(slot) = self
            .slots
            .get(span.layer)
            .and_then(|layer| layer.get(span.span))
        else {
            return SpanState::Changed;
        };
        slot_state(slot, span, viewport, font_generation)
    }

    /// Prepare each span whose key moved, or every span when `force`. Stops at
    /// the first atlas-full report unless this is the recovery pass, which
    /// leaves a failing span undrawable and continues.
    fn prepare_pass(
        &mut self,
        font_system: &mut FontSystem,
        device: &GpuDevice,
        queue: &wgpu::Queue,
        spans: &[TextSpan<'_>],
        pass: PreparePass,
    ) -> Result<(), PrepareError> {
        let font_generation = font_system.generation();
        for span in spans {
            debug_assert_eq!(
                span.texts.len(),
                span.depths.len(),
                "each shaped UI text run needs one painter depth",
            );
            debug_assert_eq!(
                span.texts.len(),
                span.clips.len(),
                "each shaped UI text run needs one clip entry",
            );
            self.ensure_slot(device, span.layer, span.span);
            let slot = &mut self.slots[span.layer][span.span];
            slot.drawn = true;

            let state = slot_state(slot, span, pass.viewport, font_generation);
            if state == SpanState::Unchanged && !pass.force {
                continue;
            }
            if state == SpanState::Changed {
                shape_span(font_system, &mut slot.buffers, span.texts, pass.viewport);
                slot.shadows_stale = true;
            }

            // Invalid until this prepare succeeds: a failed prepare clears and
            // partly refills glyphon's vertex list without writing the buffer, so
            // drawing it would read stale vertices under a partial count.
            slot.key_valid = false;
            slot.prepares = slot.prepares.saturating_add(1);
            let areas =
                span.texts
                    .iter()
                    .zip(&slot.buffers)
                    .zip(span.clips)
                    .map(|((t, buffer), clip)| TextArea {
                        buffer,
                        left: t.position[0],
                        top: t.position[1],
                        scale: 1.0,
                        bounds: text_bounds(*clip, pass.viewport),
                        default_color: GlyphColor::rgba(
                            t.color[0], t.color[1], t.color[2], t.color[3],
                        ),
                        custom_glyphs: &[],
                    });
            let depths = span.depths;
            match slot.renderer.prepare_with_depth(
                device,
                queue,
                font_system.cosmic_mut(),
                &mut self.text_atlas,
                &self.viewport,
                areas,
                &mut self.swash_cache,
                |metadata| depths.get(metadata).copied().unwrap_or(0.0),
            ) {
                Ok(()) => {
                    slot.key.store(span, pass.viewport, font_generation);
                    slot.key_valid = true;
                    slot.failed_after_trim = false;
                }
                Err(e) if pass.last_chance || state == SpanState::KnownFailing => {
                    // Warn once per failing inputs; the span retries alone
                    // every frame they hold.
                    if state != SpanState::KnownFailing {
                        log::warn!("[Renderer] UI text prepare failed after atlas recovery: {e}");
                    }
                    slot.key.store(span, pass.viewport, font_generation);
                    slot.failed_after_trim = true;
                }
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }

    fn ensure_slot(&mut self, device: &GpuDevice, layer: usize, span: usize) {
        if self.slots.len() <= layer {
            self.slots.resize_with(layer + 1, Vec::new);
        }
        let layer_slots = &mut self.slots[layer];
        while layer_slots.len() <= span {
            layer_slots.push(TextSlot {
                renderer: TextRenderer::new(
                    &mut self.text_atlas,
                    device,
                    wgpu::MultisampleState::default(),
                    Some(self.depth_stencil.clone()),
                ),
                buffers: Vec::new(),
                key: SpanKey::default(),
                key_valid: false,
                drawn: false,
                prepares: 0,
                failed_after_trim: false,
                shadows: SpanShadows::default(),
                shadows_stale: true,
            });
        }
    }

    /// A slot the encode does not draw forgets its key, so when it returns it
    /// prepares again even with identical text: the atlas may have reclaimed
    /// its glyphs while it was away. Its glyphs stay in the in-use set until
    /// the next trim, which only adds protection.
    fn forget_undrawn_slots(&mut self) {
        for slot in self.slots.iter_mut().flatten() {
            if !slot.drawn {
                slot.key_valid = false;
            }
        }
    }

    fn trim(&mut self) {
        self.text_atlas.trim();
        self.encodes_since_reclaim = 0;
    }

    /// Record one span, its shadows first, into an already-open render pass at
    /// its retained paint-stream position. A span this encode does not draw, or
    /// whose prepare failed, records nothing. A failed draw is logged, not
    /// propagated — `render` only fails if the atlas grew after prepare, so a
    /// panic here would needlessly crash the frame.
    pub fn render_span<'pass>(
        &'pass self,
        layer: usize,
        span: usize,
        pass: &mut wgpu::RenderPass<'pass>,
    ) {
        let Some(slot) = self.slots.get(layer).and_then(|layer| layer.get(span)) else {
            return;
        };
        if !(slot.drawn && slot.key_valid) {
            return;
        }
        self.shadows.draw(&slot.shadows, pass);
        if let Err(e) = slot.renderer.render(&self.text_atlas, &self.viewport, pass) {
            log::warn!("UI text render failed: {e}");
        }
    }
}

fn slot_state(
    slot: &TextSlot,
    span: &TextSpan<'_>,
    viewport: [u32; 2],
    font_generation: u64,
) -> SpanState {
    if !slot.key.matches(span, viewport, font_generation) {
        SpanState::Changed
    } else if slot.key_valid {
        SpanState::Unchanged
    } else if slot.failed_after_trim {
        SpanState::KnownFailing
    } else {
        SpanState::Changed
    }
}

/// Two spans naming one slot would share one vertex buffer: the second prepare
/// would overwrite the first's vertices and both draws would show it.
#[cfg(debug_assertions)]
fn debug_assert_unique_slots(spans: &[TextSpan<'_>]) {
    let mut seen = HashSet::with_capacity(spans.len());
    for span in spans {
        debug_assert!(
            seen.insert((span.layer, span.span)),
            "two text spans share slot ({}, {})",
            span.layer,
            span.span,
        );
    }
}

#[cfg(test)]
impl UiTextRenderer {
    /// `(layer, span)` of every slot the last encode prepared, in slot order.
    pub(crate) fn prepared_spans_for_test(&self) -> Vec<(usize, usize)> {
        self.prepare_counts_for_test()
            .into_iter()
            .map(|(slot, _)| slot)
            .collect()
    }

    /// `((layer, span), prepares)` for every slot the last encode prepared.
    pub(crate) fn prepare_counts_for_test(&self) -> Vec<((usize, usize), u8)> {
        self.slots
            .iter()
            .enumerate()
            .flat_map(|(layer, slots)| {
                slots
                    .iter()
                    .enumerate()
                    .filter(|(_, slot)| slot.prepares > 0)
                    .map(move |(span, slot)| ((layer, span), slot.prepares))
            })
            .collect()
    }
}

#[derive(Clone, Copy)]
struct PreparePass {
    viewport: [u32; 2],
    force: bool,
    last_chance: bool,
}

/// Shape each `UiText` of one span into a glyphon `Buffer`, selecting the line's
/// own face at its device-pixel font size. Glyph metadata is the text's
/// index within the span, which the depth lookup reads, so a span's prepare
/// never depends on texts outside it.
pub(super) fn shape_span(
    font_system: &mut FontSystem,
    buffers: &mut Vec<TextBuffer>,
    texts: &[UiText],
    viewport: [u32; 2],
) {
    buffers.clear();
    for (i, t) in texts.iter().enumerate() {
        let metrics = Metrics::new(t.font_size, t.font_size * LINE_HEIGHT_FACTOR);
        let mut buffer = TextBuffer::new(font_system.cosmic_mut(), metrics);
        // Bound the layout box to the UI layer (surface extent): glyphon needs a finite
        // layout size to resolve the run (an unbounded box has nothing to lay
        // glyphs against).
        buffer.set_size(Some(viewport[0] as f32), Some(viewport[1] as f32));
        buffer.set_text(
            &t.content,
            &font_system.attrs(t.face()).metadata(i),
            Shaping::Advanced,
            None,
        );
        buffer.shape_until_scroll(font_system.cosmic_mut(), false);
        buffers.push(buffer);
    }
}

/// glyphon bounds for one text run: its scroll viewport cut to the layer, or
/// the whole layer when nothing clips it. A clip outside the layer collapses
/// to an empty box, which draws no glyph.
pub(super) fn text_bounds(clip: Option<[f32; 4]>, viewport: [u32; 2]) -> TextBounds {
    let (right, bottom) = (viewport[0] as i32, viewport[1] as i32);
    let Some(clip) = clip else {
        return TextBounds {
            left: 0,
            top: 0,
            right,
            bottom,
        };
    };
    let left = (clip[0].floor() as i32).clamp(0, right);
    let top = (clip[1].floor() as i32).clamp(0, bottom);
    TextBounds {
        left,
        top,
        right: ((clip[0] + clip[2]).ceil() as i32).clamp(left, right),
        bottom: ((clip[1] + clip[3]).ceil() as i32).clamp(top, bottom),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use postretro_ui::descriptor::{FontStyle, FontWeight};
    use postretro_ui::text::FaceRequest;

    /// Layout reserves what the renderer shapes, across the engine's variable
    /// families and one file standing in for every weight and style.
    #[test]
    fn a_shaped_line_is_as_wide_as_the_layout_measured_it() {
        let mut fonts = postretro_ui::text::build_embedded_font_system();
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../content/dev/fonts/chakra-petch");
        let files = postretro_scripting_core::data_descriptors::FontFamilyFiles::single(
            "ChakraPetch-Regular.ttf",
        );
        assert!(fonts.register_mod_family(&root, "Titles", &files));
        let mut buffers = Vec::new();
        for family in ["Inter", "JetBrains Mono", "Titles"] {
            for value in [1.0, 100.0, 400.0, 650.0, 700.0, 900.0, 1000.0] {
                for style in [FontStyle::Normal, FontStyle::Italic] {
                    let weight = FontWeight::try_from(value).expect("a valid weight");
                    let face = FaceRequest {
                        family,
                        weight,
                        style,
                    };
                    let text = UiText::new("Reactor core", [0.0; 2], 24.0, [255; 4], face);
                    let measured =
                        postretro_ui::text::measure_run(&mut fonts, &text.content, 24.0, face).0;
                    shape_span(&mut fonts, &mut buffers, &[text], [1280, 720]);
                    let shaped = buffers[0].layout_runs().next().expect("one line").line_w;
                    assert_eq!(shaped, measured, "{family} {value} {style:?}");
                }
            }
        }
    }

    #[test]
    fn a_clipped_text_run_is_bounded_by_its_scroll_viewport_within_the_layer() {
        let unclipped = text_bounds(None, [1280, 720]);
        assert_eq!(
            (
                unclipped.left,
                unclipped.top,
                unclipped.right,
                unclipped.bottom
            ),
            (0, 0, 1280, 720),
        );
        let clipped = text_bounds(Some([100.5, 50.0, 200.0, 80.25]), [1280, 720]);
        assert_eq!(
            (clipped.left, clipped.top, clipped.right, clipped.bottom),
            (100, 50, 301, 131),
        );
        let outside = text_bounds(Some([1400.0, 800.0, 50.0, 50.0]), [1280, 720]);
        assert_eq!(
            outside.left, outside.right,
            "an off-layer clip draws no glyph"
        );
    }

    /// The gate works around glyphon's direct writes without owning them: no
    /// fork, patch or vendored copy of glyphon or wgpu stands in for the
    /// registry crates. A path, git or patched dependency locks without the
    /// registry source.
    #[test]
    fn glyphon_and_wgpu_come_from_the_registry_unpatched() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let lock = std::fs::read_to_string(root.join("Cargo.lock")).expect("Cargo.lock");
        for name in ["glyphon", "wgpu", "wgpu-core", "wgpu-hal"] {
            let entries: Vec<&str> = lock
                .split("[[package]]")
                .filter(|entry| entry.contains(&format!("\nname = \"{name}\"\n")))
                .collect();
            assert_eq!(entries.len(), 1, "{name} locks at exactly one version");
            assert!(
                entries[0]
                    .contains("source = \"registry+https://github.com/rust-lang/crates.io-index\""),
                "{name} does not lock from the crates.io registry:{}",
                entries[0]
            );
        }
        let manifest =
            std::fs::read_to_string(root.join("Cargo.toml")).expect("workspace Cargo.toml");
        assert!(
            !manifest.contains("[patch"),
            "the workspace patches a dependency"
        );
        // Source replacement vendors crates while the lock keeps the registry
        // source, so the lock check alone would miss it.
        let config = std::fs::read_to_string(root.join(".cargo/config.toml")).unwrap_or_default();
        assert!(
            !config.contains("replace-with") && !config.contains("[source"),
            "the workspace replaces the crates.io source"
        );
    }

    #[test]
    fn ui_md_states_the_change_gated_text_contract() {
        let ui_md = include_str!("../../../../../context/lib/ui.md");
        let section = ui_md
            .split("## 5. Render Path & Asset Loading")
            .nth(1)
            .and_then(|rest| rest.split("\n## ").next())
            .expect("ui.md §5");
        for statement in [
            "draws from its retained vertices",
            "a layer boundary also ends a span",
            "Glyphon's vertex writes are the exception: they go direct to the queue",
        ] {
            assert!(section.contains(statement), "ui.md §5 lacks: {statement}");
        }
        assert!(
            !section.contains("decided, not yet built"),
            "ui.md §5 still marks built behaviour as not yet built"
        );
    }
}
