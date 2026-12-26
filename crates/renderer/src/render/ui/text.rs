// The text half of the UI pass: glyphon's letter atlas, one retained renderer
// per text span with change-gated prepare and atlas reclaim, and the shadows
// beneath. Letters and shadows record into the UI pass alongside `mod.rs`'s.
// See: context/lib/ui.md §5

mod key;
mod letter_atlas;
mod shape;

use self::key::SpanKey;
use self::shape::SpanChanges;
#[cfg(test)]
pub(super) use self::shape::shape_span;
pub(super) use self::shape::text_bounds;
use super::text_shadow::{SpanShadows, Stage, TextShadows};
use crate::render::uploads::UploadQueue;
use crate::render::{GpuBuffer, GpuDevice};
#[cfg(test)]
use glyphon::cosmic_text::PhysicalGlyph;
#[cfg(debug_assertions)]
use std::collections::HashSet;

use glyphon::{
    Buffer as TextBuffer, Cache as GlyphCache, Color as GlyphColor, PrepareError, Resolution,
    SwashCache, TextArea, TextAtlas, TextRenderer, Viewport,
};

use postretro_ui::UiText;
use postretro_ui::text::FontSystem;

/// Encodes with text before a reclaim falls due: one CPU-timing window. With
/// prepare gated, trim is the only point where glyphs that no live span draws
/// leave glyphon's in-use set, so without a reclaim a span that changes every
/// frame would grow the atlas without bound. A due reclaim waits for an encode
/// that prepares a changed span, the only kind that can grow the in-use set.
pub(crate) const TEXT_RECLAIM_CADENCE: u32 = 120;

/// The UI pass's text state: the letter raster cache, glyphon's own GPU atlas,
/// the retained span slots, and the letters' shadows. Owned by `UiPass`, which
/// drives it from `encode`. The CPU `FontSystem` is session-owned and threaded
/// in explicitly. glyphon owns the letters' pipeline and buffers and
/// `TextShadows` the shadows'; both record into one render pass with the quads.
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
    /// Uses glyphon's default Accurate colour mode: glyph colours convert to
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
    /// Empty the shaped-run cache before each text shapes.
    #[cfg(test)]
    shape_texts_alone: bool,
    #[cfg(test)]
    shape_unsnapped: bool,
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
    /// How the current encode's inputs compare with `key`.
    state: SpanState,
    /// The retained vertices match `key` and may be drawn. False after a failed
    /// prepare, before the first one, and once an encode does not draw the slot.
    key_valid: bool,
    /// The current encode draws this slot.
    drawn: bool,
    /// `prepare` runs on this slot in the current encode: 2 when an atlas-full
    /// recovery prepared it again.
    prepares: u8,
    /// Times the current encode shaped this slot.
    #[cfg(test)]
    shapes: u8,
    /// `key` holds inputs whose prepare failed even after a trim. While they
    /// hold, the span retries alone each frame, logs nothing more, and forces
    /// no recovery: trimming again would not make room it lacked after a trim.
    failed_after_trim: bool,
    /// Drawn beneath the letters, and like them only while `key_valid`.
    shadows: SpanShadows,
    /// `shadows` does not match the letters: the span shaped since it was
    /// placed, or stopped drawing and gave up its masks. A forced prepare of
    /// unchanged text leaves it unset.
    shadows_stale: bool,
}

impl TextSlot {
    /// The letters may be drawn and their shadows are not placed yet.
    fn shadows_due(&self) -> bool {
        self.key_valid && self.shadows_stale
    }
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

/// One span of the composition, as the gate reads it.
pub(crate) struct TextSpan<'a> {
    pub(crate) layer: usize,
    pub(crate) span: usize,
    pub(crate) texts: &'a [UiText],
    /// The whole span's: nothing paints between two of its texts.
    pub(crate) depth: f32,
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
        let text_atlas = letter_atlas::new(
            device,
            queue,
            &glyph_cache,
            &viewport,
            color_format,
            depth_stencil.clone(),
        );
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
            #[cfg(test)]
            shape_texts_alone: false,
            #[cfg(test)]
            shape_unsnapped: false,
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
            #[cfg(test)]
            {
                slot.shapes = 0;
            }
        }
        self.shadows.probe.restart();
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
        let SpanChanges {
            any_changed,
            none_unchanged,
        } = self.shape_changed_spans(font_system, device, viewport, spans);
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
        self.shadows.start_letters(font_system);
        self.shadows.probe.mark(Stage::Gather);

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
        self.shadows.probe.mark(Stage::Prepare);

        self.forget_undrawn_slots();
        stats.spans_prepared = self
            .slots
            .iter()
            .flatten()
            .filter(|slot| slot.prepares > 0)
            .count() as u32;
        stats
    }

    /// Place the shadows of every span whose letters changed and prepared, or
    /// whose masks moved, and record the masks they lack. Runs after
    /// `prepare_spans`, before the UI pass opens.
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
        let font_generation = font_system.generation();
        for (index, span) in spans.iter().enumerate() {
            let slot = &self.slots[span.layer][span.span];
            if slot.shadows_due() {
                // Only a span that failed on an earlier encode and fits again
                // was not gathered when it shaped.
                self.shadows
                    .gather_span(index, span, &slot.buffers, viewport, font_generation);
            }
        }
        self.shadows
            .finish_letters(font_system, &mut self.swash_cache);
        self.shadows.probe.mark(Stage::Join);

        for slot in self.slots.iter_mut().flatten() {
            if !slot.key_valid {
                self.shadows.release_span(&mut slot.shadows);
                slot.shadows_stale = true;
            }
        }
        for (index, span) in spans.iter().enumerate() {
            let slot = &mut self.slots[span.layer][span.span];
            if slot.shadows_due() {
                self.shadows.hold_span(index, &mut slot.shadows);
            }
        }
        let place_all = self.shadows.settle(font_system, &mut self.swash_cache);
        for (index, span) in spans.iter().enumerate() {
            let slot = &mut self.slots[span.layer][span.span];
            if slot.shadows_due() || (place_all && slot.key_valid) {
                slot.shadows_stale = false;
                self.shadows
                    .gather_span(index, span, &slot.buffers, viewport, font_generation);
                self.shadows
                    .place_span(index, device, uploads, &mut slot.shadows, stats);
            }
        }
        self.shadows.probe.mark(Stage::Place);
        self.shadows
            .build_masks(device, uploads, encoder, timestamps, stats);
    }

    /// Prepare each span whose key moved, or every span when `force`, from the
    /// buffers it last shaped into. Stops at the first atlas-full report unless
    /// this is the recovery pass, which leaves a failing span undrawable and
    /// continues.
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
            let slot = &mut self.slots[span.layer][span.span];
            if slot.state == SpanState::Unchanged && !pass.force {
                continue;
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
            match slot.renderer.prepare_with_depth_and_custom(
                device,
                queue,
                font_system.cosmic_mut(),
                &mut self.text_atlas,
                &self.viewport,
                areas,
                &mut self.swash_cache,
                |_| span.depth,
                letter_atlas::rasterize_placeholder,
            ) {
                Ok(()) => {
                    slot.key.store(span, pass.viewport, font_generation);
                    slot.key_valid = true;
                    slot.failed_after_trim = false;
                    slot.state = SpanState::Unchanged;
                }
                Err(e) if pass.last_chance || slot.state == SpanState::KnownFailing => {
                    // Warn once per failing inputs; the span retries alone
                    // every frame they hold.
                    if slot.state != SpanState::KnownFailing {
                        log::warn!("[Renderer] UI text prepare failed after atlas recovery: {e}");
                    }
                    slot.key.store(span, pass.viewport, font_generation);
                    slot.failed_after_trim = true;
                    slot.state = SpanState::KnownFailing;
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
                state: SpanState::Changed,
                key_valid: false,
                drawn: false,
                prepares: 0,
                #[cfg(test)]
                shapes: 0,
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

    /// Times the last encode shaped slot `(layer, span)`.
    pub(crate) fn shapes_for_test(&self, layer: usize, span: usize) -> u8 {
        self.slots[layer][span].shapes
    }

    /// From here on no text reuses a word another text, frame or layout shaped.
    pub(super) fn shape_texts_alone_for_test(&mut self) {
        self.shape_texts_alone = true;
    }

    /// From here on no text is snapped, whatever its size.
    pub(super) fn shape_unsnapped_for_test(&mut self) {
        self.shape_unsnapped = true;
    }

    /// Start over with the letter atlas as glyphon makes it. For a pass that
    /// has drawn nothing.
    pub(super) fn start_letter_atlas_small_for_test(
        &mut self,
        device: &GpuDevice,
        queue: &wgpu::Queue,
        color_format: wgpu::TextureFormat,
    ) {
        assert!(self.slots.is_empty(), "spans hold glyphs of the old atlas");
        self.text_atlas = TextAtlas::new(device, queue, &self.glyph_cache, color_format);
    }

    /// Put a placeholder in use. The atlas must have room for it.
    pub(super) fn hold_atlas_placeholder_for_test(
        &mut self,
        device: &GpuDevice,
        queue: &wgpu::Queue,
        size: u32,
    ) {
        let (atlas, depth) = (&mut self.text_atlas, Some(self.depth_stencil.clone()));
        let mut renderer = TextRenderer::new(atlas, device, Default::default(), depth);
        letter_atlas::fill(device, queue, atlas, &mut renderer, &self.viewport, size)
            .expect("the placeholder fits");
    }

    /// The letters the last encode drew, where glyphon drew them and by the
    /// keys it stores their images under: the same layout runs through the same
    /// `physical` call.
    pub(super) fn drawn_letters_for_test(&self) -> Vec<PhysicalGlyph> {
        let drawn = self.slots.iter().flatten().filter(|slot| slot.drawn);
        drawn
            .flat_map(|slot| slot.key.texts().iter().zip(&slot.buffers))
            .flat_map(|(text, buffer)| {
                let origin = (text.position[0], text.position[1]);
                let glyphs = buffer.layout_runs().flat_map(|run| run.glyphs);
                glyphs.map(move |glyph| glyph.physical(origin, 1.0))
            })
            .collect()
    }

    /// Whether slot `(layer, span)` draws its letters and shadows.
    pub(super) fn drawable_for_test(&self, layer: usize, span: usize) -> bool {
        self.slots[layer][span].key_valid
    }

    /// Where each of the slot's letters has its shadow mask.
    pub(super) fn shadow_origins_for_test(
        &self,
        layer: usize,
        span: usize,
    ) -> Vec<Option<[u32; 2]>> {
        self.shadows
            .origins_for_test(&self.slots[layer][span].shadows)
    }

    pub(super) fn shadows_for_test(&mut self) -> &mut TextShadows {
        &mut self.shadows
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

#[cfg(test)]
mod tests {
    /// The gate works around glyphon's direct writes, and the UI's font system
    /// tends cosmic-text's run cache, without owning either: no fork, patch or
    /// vendored copy of them or of wgpu stands in for the registry crates. A
    /// path, git or patched dependency locks without the registry source.
    #[test]
    fn the_text_stack_and_wgpu_come_from_the_registry_unpatched() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let lock = std::fs::read_to_string(root.join("Cargo.lock")).expect("Cargo.lock");
        for name in ["glyphon", "cosmic-text", "wgpu", "wgpu-core", "wgpu-hal"] {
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
            // Each bullet is one line. Planned work may sit beside these.
            let bullet = section
                .lines()
                .find(|line| line.contains(statement))
                .unwrap_or_else(|| panic!("ui.md §5 lacks: {statement}"));
            assert!(
                !bullet.contains("decided, not yet built"),
                "ui.md §5 still marks built behaviour as not yet built: {statement}"
            );
        }
    }
}
