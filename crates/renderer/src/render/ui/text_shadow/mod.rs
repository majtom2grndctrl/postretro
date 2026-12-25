// Drop shadows behind UI text: which letters need a mask this encode, and where
// each shadow lands. Masks and instances stay with the GPU, so a settled UI
// only draws.
// See: context/lib/ui.md §5

mod atlas;
mod build;
mod draw;
mod letters;
mod mask_plan;
mod new_letters;
#[cfg(test)]
mod outline_test;
#[cfg(test)]
mod pressure_test;
mod probe;
mod raster;
#[cfg(test)]
mod style_test;
mod worker;
#[cfg(test)]
mod worker_test;

use std::ops::Range;

use glyphon::SwashCache;

use postretro_ui::text::FontSystem;

#[cfg(test)]
use self::atlas::Effort;
use self::atlas::{Mask, MaskId, ShadowAtlas};
use self::build::{MaskBuilder, NewMask};
pub(super) use self::draw::SpanShadows;
use self::draw::{ShadowDraw, ShadowInstance};
use self::letters::ShadowLetter;
use self::new_letters::NewLetters;
#[cfg(test)]
use self::new_letters::Tally;
pub(super) use self::probe::{Probe, Stage};
use self::raster::LetterRaster;
#[cfg(test)]
use self::worker::RasterWorker;
use super::text::TextPrepareStats;
use crate::render::uploads::UploadQueue;
use crate::render::{GpuBuffer, GpuDevice};

/// Encodes without a shortage before a new one warns again. A screen that
/// hovers at the atlas's limit stays one shortage.
const SHORTAGE_COOLDOWN: u32 = 120;

/// Encodes since a shortage last held.
struct Shortage(u32);

impl Shortage {
    fn new() -> Self {
        Self(SHORTAGE_COOLDOWN)
    }

    /// Count one encode. Returns whether a new shortage starts with it.
    fn starts(&mut self, short: bool) -> bool {
        if !short {
            self.0 = self.0.saturating_add(1);
            return false;
        }
        std::mem::take(&mut self.0) >= SHORTAGE_COOLDOWN
    }
}

/// One encode runs, in order:
/// - `gather_span` for each span that shapes, `start_letters`, and glyphon's
///   prepare;
/// - `gather_span` for a span that failed before and now prepared unshaped,
///   then `finish_letters`;
/// - `release_span` and `hold_span` for each span that went, came or changed,
///   then `settle`;
/// - `place_span` for each of those, or for every span if `settle` says so,
///   which `gather_span` walks first unless this encode already has;
/// - `build_masks`.
pub(super) struct TextShadows {
    atlas: ShadowAtlas,
    new_letters: NewLetters,
    builder: MaskBuilder,
    draw: ShadowDraw,
    /// This encode's letters, and each span's share of them by its index in
    /// the encode.
    letters: Vec<ShadowLetter>,
    gathered: Vec<Option<Range<usize>>>,
    /// Letters the atlas first saw this encode, with their `NewLetters` indices.
    new: Vec<(MaskId, usize)>,
    /// What spans held until this encode.
    released: Vec<MaskId>,
    /// Masks to build this encode, with their `NewLetters` indices.
    builds: Vec<(usize, Mask)>,
    /// Reused while placing one span.
    instances: Vec<ShadowInstance>,
    /// Of room, for letters the atlas could hold.
    crowded: Shortage,
    /// Of an atlas large enough for a letter on screen. Apart from `crowded`,
    /// so that such a letter hides no later warning.
    oversized: Shortage,
    pub(super) probe: Probe,
    #[cfg(test)]
    spans_walked: usize,
    /// Where the last encode that changed text placed its shadows.
    #[cfg(test)]
    placed_pens: Vec<[f32; 2]>,
}

impl TextShadows {
    /// `viewport` is the UI pass's `UiUniform` buffer.
    pub(super) fn new(
        device: &GpuDevice,
        color_format: wgpu::TextureFormat,
        depth_stencil: wgpu::DepthStencilState,
        viewport: &GpuBuffer,
    ) -> Self {
        let atlas = ShadowAtlas::new(device.limits().max_texture_dimension_2d);
        Self {
            builder: MaskBuilder::new(device, atlas.size()),
            draw: ShadowDraw::new(device, color_format, depth_stencil, viewport, atlas.size()),
            atlas,
            new_letters: NewLetters::new(),
            letters: Vec::new(),
            gathered: Vec::new(),
            new: Vec::new(),
            released: Vec::new(),
            builds: Vec::new(),
            instances: Vec::new(),
            crowded: Shortage::new(),
            oversized: Shortage::new(),
            probe: Probe::default(),
            #[cfg(test)]
            spans_walked: 0,
            #[cfg(test)]
            placed_pens: Vec::new(),
        }
    }

    /// Let the raster worker begin on the gathered spans' new letters.
    pub(super) fn start_letters(&mut self, font_system: &mut FontSystem) {
        self.new_letters.send(font_system);
    }

    /// Draw whatever new letters the raster worker has not. Never waits for it.
    pub(super) fn finish_letters(
        &mut self,
        font_system: &mut FontSystem,
        swash_cache: &mut SwashCache,
    ) {
        self.new_letters.finish(font_system, swash_cache);
    }

    /// Gathered span `index` draws its letters from now on, in place of what
    /// `shadows` held.
    pub(super) fn hold_span(&mut self, index: usize, shadows: &mut SpanShadows) {
        self.release_span(shadows);
        let letters = self.gathered[index].clone().unwrap_or_default();
        for letter in &self.letters[letters] {
            self.atlas.hold(letter.mask);
            shadows.held.push(letter.mask);
        }
    }

    /// The span no longer draws. The atlas hears of it in `settle`, after every
    /// hold, so a letter that passes from one text to another stays live.
    pub(super) fn release_span(&mut self, shadows: &mut SpanShadows) {
        self.released.append(&mut shadows.held);
    }

    /// Settle which letters have masks, now that the encode's holds are known.
    /// Returns whether spans whose text did not change must place their shadows
    /// again.
    pub(super) fn settle(
        &mut self,
        font_system: &mut FontSystem,
        swash_cache: &mut SwashCache,
    ) -> bool {
        let new_letters = &self.new_letters;
        let new = self.new.iter().map(|&(id, index)| {
            let letter = match new_letters.get(index) {
                LetterRaster::Inkless => None,
                LetterRaster::Inked(coverage) => Some(coverage.letter),
            };
            (id, letter)
        });
        let settled = self.atlas.settle(&self.released, new);
        #[cfg(test)]
        self.placed_pens.clear();
        self.released.clear();
        self.warn_of_shortage();
        if !settled.builds.is_empty() {
            for (key, mask) in settled.builds {
                self.builds.push((self.new_letters.request(key), mask));
            }
            // A mask that moved, or was denied until now, needs its letter
            // drawn again.
            self.new_letters.send(font_system);
            self.new_letters.finish(font_system, swash_cache);
        }
        settled.disturbs_unchanged_spans
    }

    fn warn_of_shortage(&mut self) {
        let denied = self.atlas.denied();
        let oversized = self.atlas.oversized();
        let crowded_starts = self.crowded.starts(denied > oversized);
        if self.oversized.starts(oversized > 0) || crowded_starts {
            let size = self.atlas.size();
            log::warn!(
                "[Renderer] text shadows on screen outgrow their {size}x{size} atlas; \
                 {denied} distinct letters draw without one"
            );
        }
    }

    /// Place the shadows of gathered span `index`, whose masks are settled.
    pub(super) fn place_span(
        &mut self,
        index: usize,
        device: &GpuDevice,
        uploads: &UploadQueue,
        shadows: &mut SpanShadows,
        stats: &mut TextPrepareStats,
    ) {
        self.instances.clear();
        let letters = self.gathered[index].clone().unwrap_or_default();
        for letter in &self.letters[letters] {
            let Some(mask) = self.atlas.mask(letter.mask) else {
                continue;
            };
            #[cfg(test)]
            self.placed_pens.push(letter.pen);
            self.instances.extend(ShadowInstance::new(
                &mask,
                letter.pen,
                &letter.shadow,
                letter.depth,
                letter.bounds,
            ));
        }
        if shadows.store(device, uploads, &self.instances) {
            stats.shadow_uploads += 1;
        }
    }

    /// Record the passes that build every mask settled this encode, and forget
    /// its letters.
    pub(super) fn build_masks(
        &mut self,
        device: &GpuDevice,
        uploads: &UploadQueue,
        encoder: &mut wgpu::CommandEncoder,
        timestamps: Option<wgpu::RenderPassTimestampWrites<'_>>,
        stats: &mut TextPrepareStats,
    ) {
        let new: Vec<NewMask<'_>> = self
            .builds
            .iter()
            .filter_map(|&(index, mask)| match self.new_letters.get(index) {
                LetterRaster::Inked(coverage) => Some(NewMask {
                    mask,
                    texels: &coverage.texels,
                }),
                LetterRaster::Inkless => None,
            })
            .collect();
        self.builder.record(
            &new,
            device,
            uploads,
            encoder,
            &self.draw.atlas_view,
            timestamps,
            stats,
            &mut self.probe,
        );
        self.builds.clear();
        self.new.clear();
        self.letters.clear();
        self.gathered.clear();
        self.new_letters.clear();
        self.probe.mark(Stage::Record);
    }

    pub(super) fn draw(&self, shadows: &SpanShadows, pass: &mut wgpu::RenderPass<'_>) {
        self.draw.draw(shadows, pass);
    }
}

#[cfg(test)]
impl TextShadows {
    /// Draw letters on a worker thread or on the frame thread alone, whatever
    /// the machine's core count chose.
    pub(super) fn use_worker_for_test(&mut self, on: bool) {
        let worker = on.then(|| RasterWorker::spawn().expect("a raster worker starts"));
        self.new_letters.set_worker(worker);
    }

    pub(super) fn wait_until_worker_idle_for_test(&mut self) {
        self.new_letters.worker_mut().wait_until_idle();
    }

    pub(super) fn tally_for_test(&self) -> &Tally {
        self.new_letters.tally()
    }

    /// Scratch pages the last build took.
    pub(super) fn pages_for_test(&self) -> usize {
        self.builder.last_pages()
    }

    pub(super) fn effort_for_test(&self) -> Effort {
        self.atlas.effort
    }

    /// Where each letter of a span has its mask.
    pub(super) fn origins_for_test(&self, shadows: &SpanShadows) -> Vec<Option<[u32; 2]>> {
        let origin = |&id| self.atlas.mask(id).map(|mask| mask.origin);
        shadows.held.iter().map(origin).collect()
    }

    pub(super) fn placed_pens_for_test(&self) -> &[[f32; 2]] {
        &self.placed_pens
    }

    /// Spans whose letters were walked since the pass was made.
    pub(super) fn spans_walked_for_test(&self) -> usize {
        self.spans_walked
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_valid(name: &str, source: &str, entry_points: &[&str]) {
        let module = naga::front::wgsl::parse_str(source)
            .unwrap_or_else(|e| panic!("{name} should parse as WGSL: {e}"));
        for wanted in entry_points {
            assert!(
                module.entry_points.iter().any(|ep| ep.name == *wanted),
                "{name} must export {wanted}"
            );
        }
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::all(),
        )
        .validate(&module)
        .unwrap_or_else(|e| panic!("{name} must pass naga validation: {e:?}"));
    }

    #[test]
    fn shadow_wgsl_parses_and_validates() {
        assert_valid(
            "ui_text_shadow.wgsl",
            draw::SHADOW_WGSL,
            &["vs_main", "fs_main"],
        );
        assert_valid(
            "ui_text_shadow_mask.wgsl",
            build::MASK_WGSL,
            &[
                "vs_horizontal",
                "fs_horizontal",
                "vs_vertical",
                "fs_vertical",
            ],
        );
    }
}
