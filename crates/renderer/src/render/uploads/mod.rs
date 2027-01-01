// Deferred renderer uploads and the single submission boundary.
// See: context/lib/rendering_pipeline.md §1, §4

use crate::render::GpuDevice;
use std::cell::{Cell, RefCell};
use std::panic::Location;
use std::sync::Arc;

use postretro_memory::Ledger;

use super::gpu_device::close_memory_epoch;

#[cfg(test)]
mod allocation_tests;
#[cfg(feature = "dev-tools")]
mod done_clock;
#[cfg(test)]
mod drift_tests;
#[cfg(feature = "dev-tools")]
mod frame_mark;
#[cfg(feature = "dev-tools")]
mod playback_ring;
#[cfg(feature = "dev-tools")]
mod playback_timing;
pub(crate) mod span_fill;
pub(crate) mod staged_uploads;
pub(crate) mod staging_pool;
pub(crate) mod stream_landing;
pub(crate) mod surplus_staging;
#[cfg(test)]
pub(crate) mod work_counters;
#[cfg(feature = "dev-tools")]
pub use done_clock::ClockDoubt;
#[cfg(feature = "dev-tools")]
pub(crate) use done_clock::{DoneClock, DoneSample};
#[cfg(feature = "dev-tools")]
pub use playback_timing::{PlaybackGpuSample, PlaybackGpuSpan};
pub(crate) use staged_uploads::{SliceBound, StagedUploads};
pub(crate) use staging_pool::{LentStaging, StagingCounts, StagingPool};

/// Which marked encoder a frame mark brackets: playback times each apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MarkSite {
    /// "Streamed Lightmap Drain".
    LightmapDrain,
    /// "Streamed SH Upload Copies", and the SH and mover-channel pool
    /// growth copies made inside the SH drain.
    ShUploads,
    /// "Streamed Probe Installs": the tiles and table rows of the probe batch
    /// a drain lands.
    ProbeInstalls,
    /// "Frame Encoder", the frame's last marked encoder.
    Frame,
}

// Measured campaign writer batches fit a 1 MiB size class.
// Retain four such buffers for two frames in flight; small uniform-only batches
// use 64 KiB. Larger one-off batches may allocate but cannot grow this free cap.
const FRAME_STAGING_MIN_BYTES: u64 = 64 * 1024;
const FRAME_STAGING_MAX_BYTES: u64 = 4 * 1024 * 1024;
const FRAME_STAGING_MAX_BUFFERS: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UploadError {
    Alignment,
    Bounds,
    TexturePayload,
}
impl std::fmt::Display for UploadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "renderer upload rejected: {self:?}")
    }
}
impl std::error::Error for UploadError {}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct UploadCounts {
    pub writes: u64,
    pub direct_writes: u64,
    pub submits: u64,
    pub batches: u64,
    pub copies: u64,
    pub bytes: u64,
    pub batches_first: u64,
}
#[derive(Clone, Copy, Debug)]
pub(crate) struct WriterCount {
    pub site: &'static Location<'static>,
    pub writes: u64,
}

#[cfg(test)]
impl WriterCount {
    /// Whether this writer sits at `line` of a file ending in `suffix`.
    pub(crate) fn is_at(&self, suffix: &str, line: u32) -> bool {
        self.site.line() == line && site_file_ends_with(self.site.file(), suffix)
    }
}

/// Suffix match for a `Location::file` path against a `/`-separated suffix.
/// `Location::file` uses the host separator, so Windows paths carry `\`.
#[cfg(test)]
pub(crate) fn site_file_ends_with(file: &str, suffix: &str) -> bool {
    file.replace('\\', "/").ends_with(suffix)
}

pub(crate) struct UploadQueue {
    device: GpuDevice,
    raw: wgpu::Queue,
    /// The device's memory ledger. Each completed frame closes its epoch.
    ledger: Arc<Ledger>,
    enabled: Cell<bool>,
    batch: RefCell<StagedUploads>,
    pool: RefCell<StagingPool>,
    counts: Cell<UploadCounts>,
    writers: RefCell<Vec<WriterCount>>,
    diagnostics: bool,
    window_frames: Cell<u32>,
    window_start: Cell<UploadCounts>,
    window_max_live: Cell<u64>,
    window_max_batch_bytes: Cell<u64>,
    /// Camera-route playback's frame mark, read by every marked encoder.
    #[cfg(feature = "dev-tools")]
    frame_mark: RefCell<frame_mark::FrameMark>,
    /// Camera-route playback's timestamp ring; `None` unless a run with GPU
    /// timing enabled it.
    #[cfg(feature = "dev-tools")]
    playback_timing: RefCell<Option<playback_timing::PlaybackTiming>>,
    /// Stands in for the ring in a windowed run's frame record, on an adapter
    /// without timestamps.
    #[cfg(feature = "dev-tools")]
    done_clock: RefCell<Option<done_clock::DoneClock>>,
}

impl UploadQueue {
    pub(crate) fn new(device: &GpuDevice, raw: wgpu::Queue, enabled: bool) -> Self {
        Self {
            device: device.clone(),
            raw,
            ledger: Arc::clone(device.ledger()),
            enabled: Cell::new(enabled),
            batch: RefCell::new(StagedUploads::default()),
            pool: RefCell::new(
                StagingPool::bounded(
                    device,
                    FRAME_STAGING_MIN_BYTES,
                    FRAME_STAGING_MAX_BYTES,
                    FRAME_STAGING_MAX_BUFFERS,
                )
                .on_the_frame_thread(),
            ),
            counts: Cell::new(UploadCounts::default()),
            writers: RefCell::new(Vec::with_capacity(128)),
            diagnostics: cfg!(test) || std::env::var_os("POSTRETRO_UPLOAD_TIMING").is_some(),
            window_frames: Cell::new(0),
            window_start: Cell::new(UploadCounts::default()),
            window_max_live: Cell::new(0),
            window_max_batch_bytes: Cell::new(0),
            #[cfg(feature = "dev-tools")]
            frame_mark: RefCell::default(),
            #[cfg(feature = "dev-tools")]
            playback_timing: RefCell::new(None),
            #[cfg(feature = "dev-tools")]
            done_clock: RefCell::new(None),
        }
    }

    /// Camera-route playback names the frame it records: `Some(k)` brackets
    /// each drain and frame encoder in a `pr-frame <k> <site>` debug group
    /// (`<site>` is `lightmap`, `sh`, `probe` or `frame`) until the next
    /// call, and gives frame `k` a slot group of the playback ring when one is
    /// enabled; `None` leaves every encoder as it is.
    #[cfg(feature = "dev-tools")]
    pub(crate) fn set_frame_mark(&self, frame: Option<u64>) {
        self.frame_mark.borrow_mut().set(frame);
        if let Some(clock) = self.done_clock.borrow_mut().as_mut() {
            clock.mark(frame);
        }
        if let Some(timing) = self.playback_timing.borrow_mut().as_mut() {
            match frame {
                Some(frame) => timing.begin_frame(frame),
                None => timing.end_frame(),
            }
        }
    }

    /// Builds the playback timestamp ring. The caller has checked the device
    /// carries the timestamp features per-pass GPU timing uses.
    #[cfg(feature = "dev-tools")]
    pub(crate) fn enable_playback_timing(&self) {
        let mut timing = self.playback_timing.borrow_mut();
        if timing.is_none() {
            *timing = Some(playback_timing::PlaybackTiming::new(
                &self.device,
                &self.raw,
            ));
        }
    }

    #[cfg(feature = "dev-tools")]
    pub(crate) fn playback_timing(
        &self,
    ) -> std::cell::RefMut<'_, Option<playback_timing::PlaybackTiming>> {
        self.playback_timing.borrow_mut()
    }

    /// Starts the clock that stands in for the ring.
    #[cfg(feature = "dev-tools")]
    pub(crate) fn start_done_clock(&self) -> std::io::Result<()> {
        let clock = done_clock::DoneClock::start(&self.device)?;
        *self.done_clock.borrow_mut() = Some(clock);
        Ok(())
    }

    #[cfg(feature = "dev-tools")]
    pub(crate) fn done_clock(&self) -> std::cell::RefMut<'_, Option<done_clock::DoneClock>> {
        self.done_clock.borrow_mut()
    }

    /// After a frame's submit: drives the playback ring's readbacks, or hands
    /// the frame to the clock that stands in for it.
    #[cfg(feature = "dev-tools")]
    pub(crate) fn playback_post_submit(&self) {
        if let Some(clock) = self.done_clock.borrow_mut().as_mut() {
            clock.close_frame();
        }
        if let Some(timing) = self.playback_timing.borrow_mut().as_mut() {
            timing.post_submit(&self.device);
        }
    }

    /// Opens this frame's playback mark for `site` on `encoder`, returning
    /// whether it did; hand the result to [`Self::close_frame_mark`] before
    /// `finish`. While the playback ring is enabled the mark also writes the
    /// begin timestamps of `site`'s spans. Unmarked, and in builds without
    /// playback, it records nothing.
    pub(crate) fn open_frame_mark(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        site: MarkSite,
    ) -> bool {
        #[cfg(feature = "dev-tools")]
        if let Some(label) = self.frame_mark.borrow().label(site) {
            encoder.push_debug_group(label);
            if let Some(timing) = self.playback_timing.borrow_mut().as_mut() {
                timing.open(encoder, site);
            }
            return true;
        }
        let _ = (encoder, site);
        false
    }

    pub(crate) fn close_frame_mark(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        site: MarkSite,
        opened: bool,
    ) {
        if !opened {
            return;
        }
        #[cfg(feature = "dev-tools")]
        if let Some(timing) = self.playback_timing.borrow_mut().as_mut() {
            timing.close(encoder, site);
        }
        let _ = site;
        encoder.pop_debug_group();
    }

    /// The device's memory ledger.
    #[cfg(test)]
    pub(crate) fn memory_ledger(&self) -> &Arc<Ledger> {
        &self.ledger
    }

    /// Only installation and third-party resource owners receive the raw queue.
    pub(crate) fn raw(&self) -> &wgpu::Queue {
        &self.raw
    }
    pub(crate) fn enable(&self) {
        self.assert_empty("enabling frame uploads");
        self.enabled.set(true);
    }

    #[track_caller]
    pub(crate) fn write_buffer(&self, target: &wgpu::Buffer, offset: u64, data: &[u8]) {
        if self.enabled.get() {
            self.batch
                .borrow_mut()
                .write_buffer(target, offset, data)
                .unwrap_or_else(|error| panic!("{error}"));
            self.count_write(Location::caller(), false, data.is_empty());
        } else {
            self.direct_write_buffer(target, offset, data);
        }
    }

    /// A texture region of `rows_per_image` tightly packed rows per layer,
    /// staged like [`Self::write_buffer`]; direct while staging is disabled.
    ///
    /// `bytes_per_row` is the tight row size and needs no 256-byte alignment:
    /// the staged path pads rows itself, and the direct path is a queue
    /// write, not a buffer-to-texture copy.
    #[track_caller]
    pub(crate) fn write_texture(
        &self,
        target: &wgpu::Texture,
        origin: wgpu::Origin3d,
        data: &[u8],
        bytes_per_row: u32,
        rows_per_image: u32,
        extent: wgpu::Extent3d,
    ) {
        self.write_texture_mip(
            target,
            0,
            origin,
            data,
            bytes_per_row,
            rows_per_image,
            extent,
        );
    }

    /// [`Self::write_texture`] into mip `mip_level`.
    #[track_caller]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn write_texture_mip(
        &self,
        target: &wgpu::Texture,
        mip_level: u32,
        origin: wgpu::Origin3d,
        data: &[u8],
        bytes_per_row: u32,
        rows_per_image: u32,
        extent: wgpu::Extent3d,
    ) {
        if self.enabled.get() {
            self.batch
                .borrow_mut()
                .write_texture_mip(
                    target,
                    mip_level,
                    origin,
                    data,
                    bytes_per_row,
                    rows_per_image,
                    extent,
                )
                .unwrap_or_else(|error| panic!("{error}"));
            self.count_write(Location::caller(), false, data.is_empty());
        } else {
            self.raw.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: target,
                    mip_level,
                    origin,
                    aspect: wgpu::TextureAspect::All,
                },
                data,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(bytes_per_row),
                    rows_per_image: Some(rows_per_image),
                },
                extent,
            );
            self.count_write(Location::caller(), true, data.is_empty());
        }
    }

    #[track_caller]
    pub(crate) fn direct_write_buffer(&self, target: &wgpu::Buffer, offset: u64, data: &[u8]) {
        #[cfg(debug_assertions)]
        assert!(
            !self.batch.borrow().touches_buffer(target),
            "direct write follows a pending batched write to the same buffer"
        );
        self.raw.write_buffer(target, offset, data);
        self.count_write(Location::caller(), true, data.is_empty());
    }

    fn count_write(&self, site: &'static Location<'static>, direct: bool, empty: bool) {
        if empty {
            return;
        }
        let mut counts = self.counts.get();
        if direct {
            counts.direct_writes += 1;
        } else {
            counts.writes += 1;
        }
        self.counts.set(counts);
        if self.diagnostics {
            let mut writers = self.writers.borrow_mut();
            if let Some(writer) = writers.iter_mut().find(|writer| writer.site == site) {
                writer.writes += 1;
            } else {
                writers.push(WriterCount { site, writes: 1 });
            }
        }
    }

    /// Copies precede every command of the first submission after a write.
    pub(crate) fn submit(
        &self,
        commands: impl IntoIterator<Item = wgpu::CommandBuffer>,
    ) -> wgpu::SubmissionIndex {
        // The per-frame batch is frame work, whoever's scope submits it.
        #[cfg(test)]
        let _frame_work = work_counters::suspend();
        let mut batch = self.batch.borrow_mut();
        let mut pool = self.pool.borrow_mut();
        let mut counts = self.counts.get();
        counts.submits += 1;
        let recorded = if batch.is_empty() {
            None
        } else {
            counts.batches += 1;
            counts.batches_first += 1;
            counts.copies += batch.copy_count() as u64;
            counts.bytes += batch.byte_len() as u64;
            if self.diagnostics {
                self.window_max_batch_bytes.set(
                    self.window_max_batch_bytes
                        .get()
                        .max(batch.byte_len() as u64),
                );
            }
            let mut encoder = self
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("Per-frame Upload Copies"),
                });
            let staging = batch
                .record_reusing(&mut pool, &self.device, &mut encoder)
                .expect("nonempty upload batch records a staging buffer");
            Some((encoder.finish(), staging))
        };
        self.counts.set(counts);
        let (first, staging) = match recorded {
            Some((command, buffer)) => (Some(command), Some(buffer)),
            None => (None, None),
        };
        #[cfg(feature = "dev-tools")]
        if let Some(clock) = self.done_clock.borrow_mut().as_mut() {
            clock.submitting();
        }
        // This is the only raw renderer submission, including boot and readbacks.
        let commands = first.into_iter().chain(commands);
        let callbacks = self.device.callbacks();
        let index = callbacks.during(|| self.raw.submit(commands));
        #[cfg(feature = "dev-tools")]
        if let Some(clock) = self.done_clock.borrow_mut().as_mut() {
            clock.submitted(&self.raw);
        }
        if let Some(staging) = staging {
            pool.recycle(staging);
        }
        index
    }

    /// Submit streamed slices built on another thread as one submission,
    /// bracketed by `site`'s frame mark while playback marks frames. The
    /// slices' own encoders were finished elsewhere and cannot carry the
    /// mark, so it rides two encoders that hold only the mark.
    pub(crate) fn submit_marked(
        &self,
        site: MarkSite,
        commands: Vec<wgpu::CommandBuffer>,
    ) -> wgpu::SubmissionIndex {
        #[cfg(feature = "dev-tools")]
        if let Some(label) = self.frame_mark.borrow().label(site).map(str::to_owned) {
            let mut head = self
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("Streamed Slices Mark Open"),
                });
            head.push_debug_group(&label);
            if let Some(timing) = self.playback_timing.borrow_mut().as_mut() {
                timing.open(&mut head, site);
            }
            head.pop_debug_group();
            let mut tail = self
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("Streamed Slices Mark Close"),
                });
            tail.push_debug_group(&label);
            if let Some(timing) = self.playback_timing.borrow_mut().as_mut() {
                timing.close(&mut tail, site);
            }
            tail.pop_debug_group();
            let head = head.finish();
            let tail = tail.finish();
            return self.submit(
                std::iter::once(head)
                    .chain(commands)
                    .chain(std::iter::once(tail)),
            );
        }
        let _ = site;
        self.submit(commands)
    }

    pub(crate) fn submit_unbatched(
        &self,
        commands: impl IntoIterator<Item = wgpu::CommandBuffer>,
        boundary: &str,
    ) -> wgpu::SubmissionIndex {
        self.assert_empty(boundary);
        self.submit(commands)
    }

    pub(crate) fn flush_skipped_frame(&self) {
        self.flush_pending("skipped frame exit");
    }

    /// Submits any staged writes on their own, leaving the batch empty. A
    /// skipped frame expects writes here, since no frame submit took them; a
    /// completed frame expects none (`complete_frame`). The assertion after
    /// is the submit's own post-condition: it took the whole batch.
    fn flush_pending(&self, boundary: &str) {
        if !self.batch.borrow().is_empty() {
            self.submit(std::iter::empty());
        }
        self.assert_empty(boundary);
    }

    pub(crate) fn assert_empty(&self, boundary: &str) {
        debug_assert!(
            self.batch.borrow().is_empty(),
            "pending renderer uploads at {boundary}"
        );
    }

    /// Load/install writes remain on the direct queue timeline; never interleave
    /// them with pending frame writes.
    pub(crate) fn installation(&self) -> Installation<'_> {
        self.assert_empty("level install/unload");
        let previous = self.enabled.replace(false);
        Installation {
            queue: self,
            previous,
        }
    }

    /// After a frame's submit: closes the memory ledger's epoch, so rows the
    /// frame dropped leave once its work completes, then folds the upload
    /// diagnostics window.
    pub(crate) fn complete_frame(&self) {
        // The frame's submit took every staged write, so a write here was
        // staged after it: a bug debug builds still name.
        self.assert_empty("completed frame exit (a write staged after the frame's submit)");
        // Release builds flush it, as a skipped frame does: a staged write
        // left past the frame's submit would land after the epoch's
        // completion callback, so a resource it targets could leave the
        // ledger while that write is still pending.
        self.flush_pending("completed frame exit");
        close_memory_epoch(&self.ledger, &self.raw);
        if !self.diagnostics {
            return;
        }
        let frames = self.window_frames.get() + 1;
        let live = self.pool_counts().2;
        self.window_max_live
            .set(self.window_max_live.get().max(live));
        self.window_frames.set(frames);
        if frames == 120 {
            let now = self.counts();
            let before = self.window_start.get();
            let batches = now.batches - before.batches;
            log::info!(
                "[Renderer uploads] frames=120 staged_writes_per_frame={:.2} copies_per_batch={:.2} bytes_per_frame={:.2} batches={} direct_writes={} live_staging_max={} created_staging={} batch_bytes_max={}",
                (now.writes - before.writes) as f64 / 120.0,
                (now.copies - before.copies) as f64 / batches.max(1) as f64,
                (now.bytes - before.bytes) as f64 / 120.0,
                batches,
                now.direct_writes - before.direct_writes,
                self.window_max_live.get(),
                self.pool_counts().1,
                self.window_max_batch_bytes.get()
            );
            for writer in self.writer_counts().iter() {
                log::debug!(
                    "[Renderer uploads] site={} staged_writes={}",
                    writer.site,
                    writer.writes
                );
            }
            self.window_start.set(now);
            self.window_frames.set(0);
            self.window_max_live.set(0);
            self.window_max_batch_bytes.set(0);
        }
    }

    pub(crate) fn counts(&self) -> UploadCounts {
        self.counts.get()
    }
    pub(crate) fn pool_counts(&self) -> (u64, u64, u64) {
        self.pool.borrow().counts()
    }
    pub(crate) fn writer_counts(&self) -> std::cell::Ref<'_, Vec<WriterCount>> {
        self.writers.borrow()
    }
}

pub(crate) struct Installation<'a> {
    queue: &'a UploadQueue,
    previous: bool,
}
impl Drop for Installation<'_> {
    fn drop(&mut self) {
        self.queue.enabled.set(self.previous);
    }
}

#[cfg(test)]
mod renderer_tests;
#[cfg(test)]
mod tests;
