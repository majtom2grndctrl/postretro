// One encode's letters that no mask covers yet: each distinct letter once,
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
    /// The first of `keys`, once the worker has them.
    sent: Option<Arc<Batch>>,
    /// Letters the frame thread drew, by index into `keys`.
    drawn: Vec<Option<LetterRaster>>,
    #[cfg(test)]
    tally: Tally,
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

    /// Start the worker on what was requested so far. A later request falls to
    /// the frame thread.
    pub(super) fn send(&mut self, fonts: &mut FontSystem) {
        if self.keys.len() <= MAX_INLINE_LETTERS {
            return;
        }
        let Some(worker) = &mut self.worker else {
            return;
        };
        match worker.send(fonts, self.keys.clone()) {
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

    /// Draw every letter the worker has not finished, without waiting for it:
    /// first the ones it has not claimed, then any still in its hands.
    pub(super) fn finish(&mut self, fonts: &mut FontSystem, swash_cache: &mut SwashCache) {
        let mut draw =
            |key| rasterize(fonts.cosmic_mut(), swash_cache, key).unwrap_or(LetterRaster::Inkless);
        self.drawn.resize_with(self.keys.len(), || None);
        let sent = self.sent.as_ref();
        while let Some(index) = sent.and_then(|batch| batch.claim()) {
            self.drawn[index] = Some(draw(&self.keys[index]));
        }
        for (index, (key, drawn)) in self.keys.iter().zip(&mut self.drawn).enumerate() {
            let finished = sent.and_then(|batch| batch.finished(index)).is_some();
            if drawn.is_none() && !finished {
                *drawn = Some(draw(key));
            }
        }
        #[cfg(test)]
        self.tally.count(&self.drawn, sent);
    }

    /// The drawn letter behind a `request`, after `finish`.
    pub(super) fn get(&self, index: usize) -> &LetterRaster {
        self.drawn[index]
            .as_ref()
            .or_else(|| self.sent.as_ref()?.finished(index))
            .expect("finish leaves every requested letter drawn")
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
    fn count(&mut self, drawn: &[Option<LetterRaster>], sent: Option<&Arc<Batch>>) {
        self.by_frame = drawn.iter().flatten().count();
        self.by_worker = drawn.len() - self.by_frame;
        self.batches += usize::from(sent.is_some());
        self.last_batch = sent.cloned();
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
