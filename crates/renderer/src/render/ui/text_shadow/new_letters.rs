// One encode's letters whose coverage a mask needs: each distinct letter once,
// drawn by the raster worker and the frame thread between them.
// See: context/lib/ui.md §5

use std::collections::HashMap;
use std::sync::Arc;

use glyphon::SwashCache;

use postretro_ui::text::FontSystem;

use super::atlas::MaskKey;
use super::raster::{LetterRaster, rasterize};
use super::worker::{Batch, RasterWorker};

/// The most new letters the frame thread draws alone: under 0.1 ms of work, not
/// worth waking a thread for each time a number on screen changes.
const MAX_INLINE_LETTERS: usize = 4;

pub(super) struct NewLetters {
    keys: Vec<MaskKey>,
    indices: HashMap<MaskKey, usize>,
    /// `None` where the frame thread draws every letter.
    worker: Option<RasterWorker>,
    /// The letters from `drawn.len()` on, once the worker has them.
    sent: Option<Arc<Batch>>,
    /// The first of `keys`, up to the last `finish`.
    drawn: Vec<Drawn>,
    #[cfg(test)]
    tally: Tally,
}

enum Drawn {
    ByFrame(LetterRaster),
    /// By the worker, at this index of the batch.
    ByWorker(Arc<Batch>, usize),
}

impl NewLetters {
    pub(super) fn new() -> Self {
        Self {
            keys: Vec::new(),
            indices: HashMap::new(),
            worker: RasterWorker::spawn_if_useful(),
            sent: None,
            drawn: Vec::new(),
            #[cfg(test)]
            tally: Tally::default(),
        }
    }

    /// Ask for a letter and get its index, the same one for the same letter.
    pub(super) fn request(&mut self, key: MaskKey) -> usize {
        *self.indices.entry(key).or_insert_with(|| {
            self.keys.push(key);
            self.keys.len() - 1
        })
    }

    /// Start the worker on what was requested since the last `finish`. A later
    /// request falls to the frame thread.
    pub(super) fn send(&mut self, fonts: &mut FontSystem) {
        let undrawn = &self.keys[self.drawn.len()..];
        if undrawn.len() <= MAX_INLINE_LETTERS {
            return;
        }
        let Some(worker) = &mut self.worker else {
            return;
        };
        match worker.send(fonts, undrawn.to_vec()) {
            Ok(batch) => self.sent = Some(batch),
            Err(_) => {
                log::warn!(
                    "[Renderer] text shadow raster thread ended; \
                     the frame thread draws every letter from here on"
                );
                self.worker = None;
            }
        }
    }

    /// Draw every requested letter the worker has not finished, without waiting
    /// for it: first the ones it has not claimed, then any still in its hands.
    pub(super) fn finish(&mut self, fonts: &mut FontSystem, swash_cache: &mut SwashCache) {
        let mut draw =
            |key| rasterize(fonts.cosmic_mut(), swash_cache, key).unwrap_or(LetterRaster::Inkless);
        let undrawn = &self.keys[self.drawn.len()..];
        let sent = self.sent.take();
        let mut by_frame: Vec<Option<LetterRaster>> = Vec::new();
        by_frame.resize_with(undrawn.len(), || None);
        while let Some(index) = sent.as_ref().and_then(|batch| batch.claim()) {
            by_frame[index] = Some(draw(&undrawn[index]));
        }
        for (index, (key, raster)) in undrawn.iter().zip(by_frame).enumerate() {
            let finished = sent
                .as_ref()
                .filter(|batch| batch.finished(index).is_some());
            self.drawn.push(match (raster, finished) {
                (Some(raster), _) => Drawn::ByFrame(raster),
                (None, Some(batch)) => Drawn::ByWorker(Arc::clone(batch), index),
                (None, None) => Drawn::ByFrame(draw(key)),
            });
        }
        #[cfg(test)]
        self.tally.count(&self.drawn, sent);
    }

    /// The drawn letter behind a `request`, after `finish`.
    pub(super) fn get(&self, index: usize) -> &LetterRaster {
        match &self.drawn[index] {
            Drawn::ByFrame(raster) => raster,
            Drawn::ByWorker(batch, index) => batch
                .finished(*index)
                .expect("the worker had finished this letter"),
        }
    }

    /// Forget this encode's letters. The worker drops any it still holds.
    pub(super) fn clear(&mut self) {
        self.keys.clear();
        self.indices.clear();
        self.sent = None;
        self.drawn.clear();
    }
}

/// Who drew the last encode's new letters.
#[cfg(test)]
#[derive(Default, Clone)]
pub(in crate::render::ui) struct Tally {
    /// Batches sent since the pass was made.
    pub(in crate::render::ui) batches: usize,
    pub(in crate::render::ui) by_frame: usize,
    pub(in crate::render::ui) by_worker: usize,
    last_batch: Option<Arc<Batch>>,
}

#[cfg(test)]
impl Tally {
    /// `drawn` holds the encode's letters so far, `sent` the batch that just
    /// finished, if this round had one.
    fn count(&mut self, drawn: &[Drawn], sent: Option<Arc<Batch>>) {
        let by_frame = |drawn: &&Drawn| matches!(drawn, Drawn::ByFrame(_));
        self.by_frame = drawn.iter().filter(by_frame).count();
        self.by_worker = drawn.len() - self.by_frame;
        if sent.is_some() {
            self.batches += 1;
            self.last_batch = sent;
        }
    }

    pub(in crate::render::ui) fn drawn(&self) -> usize {
        self.by_frame + self.by_worker
    }

    /// What the worker spent on the last batch, once it is idle.
    pub(in crate::render::ui) fn worker_busy(&self) -> std::time::Duration {
        self.last_batch
            .as_ref()
            .map_or(std::time::Duration::ZERO, |batch| batch.busy())
    }
}

#[cfg(test)]
impl NewLetters {
    pub(super) fn tally(&self) -> &Tally {
        &self.tally
    }

    /// Replace the worker, whatever the machine's core count chose.
    pub(super) fn set_worker(&mut self, worker: Option<RasterWorker>) {
        self.worker = worker;
    }

    pub(super) fn take_worker(&mut self) -> RasterWorker {
        self.worker.take().expect("a worker was set")
    }

    pub(super) fn worker_mut(&mut self) -> &mut RasterWorker {
        self.worker.as_mut().expect("a worker was set")
    }
}
