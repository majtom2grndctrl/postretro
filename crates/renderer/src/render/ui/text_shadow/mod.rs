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
mod probe;
mod raster;
mod worker;
#[cfg(test)]
mod worker_test;

use std::ops::Range;

use glyphon::SwashCache;

use postretro_ui::text::FontSystem;

use self::atlas::{Mask, ShadowAtlas};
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

/// One encode runs, in order: `gather_span` for each changed span,
/// `start_letters`, glyphon's prepare, `finish_letters`, `place_span` for each
/// span that prepared, and `build_masks`.
pub(super) struct TextShadows {
    atlas: ShadowAtlas,
    new_letters: NewLetters,
    builder: MaskBuilder,
    draw: ShadowDraw,
    /// This encode's letters, and each span's share of them by its index in
    /// the encode.
    letters: Vec<ShadowLetter>,
    gathered: Vec<Option<Range<usize>>>,
    /// Masks placed this encode, with their `NewLetters` indices.
    placed: Vec<(usize, Mask)>,
    /// Reused while placing one span.
    instances: Vec<ShadowInstance>,
    pub(super) probe: Probe,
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
            placed: Vec::new(),
            instances: Vec::new(),
            probe: Probe::default(),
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

    /// Place the shadows of gathered span `index`, whose letters just prepared.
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
        for at in letters {
            let Some(mask) = self.mask(at) else {
                continue;
            };
            let letter = &self.letters[at];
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

    /// The mask of the encode's letter `at`, placed in the atlas if it is new.
    /// `None` for a letter with no ink, or one the atlas has no room for.
    fn mask(&mut self, at: usize) -> Option<Mask> {
        let ShadowLetter { key, new, .. } = self.letters[at];
        if let Some(known) = self.atlas.get(&key) {
            return known;
        }
        let new = new?;
        match self.new_letters.get(new) {
            LetterRaster::Inkless => {
                self.atlas.insert_inkless(key);
                None
            }
            LetterRaster::Inked(coverage) => {
                let mask = self.atlas.insert(key, coverage.letter)?;
                self.placed.push((new, mask));
                Some(mask)
            }
        }
    }

    /// Record the passes that build every mask placed this encode, and forget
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
            .placed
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
        self.placed.clear();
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
