//! Session clears. A level's first generation needs none: its pool is
//! created at load in the state a clear leaves (`gpu/setup.rs`), on the
//! upload thread. A controller that replaces one over a live pool (a
//! streaming-mode change) clears it as requests under the drain's limits, a
//! range of records a drain, and the stream thread builds the fresh CPU
//! mirrors meanwhile (`session_fresh.rs`); the new generation places nothing
//! until the clear's last batch lands and the fresh mirrors are swapped in:
//! its ready clusters wait with the controller, and the drain does nothing
//! else of the session.
//! See: context/lib/rendering_pipeline.md §4 (Cluster SH residency, Streaming frame bounds)
//!
//! A clear writes every compose and sampled word zero, every moment texel
//! back to zero moments under the invalid word (G still packs through the
//! tile-reference table, so a tiled probe's cleared texel carries its
//! reference), every sparse row pair zero, and every pooled mover cell's
//! base word "not resident". It writes no atlas node, and nothing composes
//! over the cleared mirrors, so until a probe's texel lands it samples what
//! the old session left, whole, and after it the invalid word.

use super::drain_limits::LimitedStep;
use super::landing::LandingNote;
use super::requests::{MoverTable, WordRequest};
use super::session_fresh::SessionMirrors;
use super::*;
use crate::render::GpuDevice;
use crate::render::mover_channel::MoverChannelResources;

/// What one clear record covers: probes, row pairs or mover base words.
pub(super) const CLEAR_RECORD: u32 = 1024;

/// A level's pool against the clear state.
#[derive(Debug)]
pub(super) struct SessionClearState {
    /// The pool holds what a clear leaves: created so at load, or cleared
    /// since, with nothing placed after. A new generation over it needs no
    /// clear.
    clean: bool,
    /// The CPU mirrors are as the load or a swap left them: nothing placed
    /// since. A clear over them builds none.
    cpu_fresh: bool,
    /// The fresh mirrors the stream thread is building, sent back here.
    fresh: Option<std::sync::mpsc::Receiver<SessionMirrors>>,
    open: Option<OpenClear>,
    next_serial: u64,
    /// The thread the last fresh mirrors were built on (tests).
    #[cfg(test)]
    fresh_built_on: Option<std::thread::ThreadId>,
    /// What one record covers: [`CLEAR_RECORD`], but in tests that clear a
    /// small grid over several drains.
    record: u32,
}

impl Default for SessionClearState {
    /// A pool created clean at load.
    fn default() -> Self {
        Self {
            clean: true,
            cpu_fresh: true,
            fresh: None,
            open: None,
            next_serial: 0,
            #[cfg(test)]
            fresh_built_on: None,
            record: CLEAR_RECORD,
        }
    }
}

/// A replacement clear under way: what it has still to request.
#[derive(Debug)]
struct OpenClear {
    /// Numbers its requests: a reset drops every request out, so a note of
    /// a dropped clear never lands.
    serial: u64,
    next_dense: u32,
    dense_end: u32,
    /// `(sparse family, next row, end row)`.
    rows: Vec<(u32, u32, u32)>,
    /// `(table, next byte offset, end byte offset)` of pooled base words.
    mover: Vec<(MoverTable, u64, u64)>,
    /// Every record requested: only its last batch's landing is left.
    sent_all: bool,
    /// Its last batch landed.
    landed: bool,
}

impl OpenClear {
    fn remaining(&self) -> bool {
        self.next_dense < self.dense_end
            || self.rows.iter().any(|&(_, next, end)| next < end)
            || self.mover.iter().any(|&(_, next, end)| next < end)
    }
}

impl ShResidencyState {
    /// A new generation's start: a clean pool needs nothing more, and one
    /// that held the old session begins a replacement clear, dropping what
    /// a clear it replaces left unrequested. Only fixed-size state resets
    /// here: the grid's word mirrors reset a range at a time with their
    /// requests, and the stream thread builds the fresh session mirrors
    /// unless a build is already on its way or the mirrors are fresh. A gone
    /// stream thread is fatal: the build never runs on the frame thread.
    pub(super) fn begin_session_clear(
        &mut self,
        mover_channel: Option<&mut MoverChannelResources>,
    ) -> Result<(), ShResidencyDrainError> {
        if self.session_clear.clean {
            self.session_clear.open = None;
            return Ok(());
        }
        self.reset_fixed_session_state();
        if !self.session_clear.cpu_fresh && self.session_clear.fresh.is_none() {
            let sizes = self.session_sizes();
            let (send, receive) = std::sync::mpsc::channel();
            self.hand_off_to_stream(Box::new(move || {
                let _ = send.send(SessionMirrors::fresh(&sizes));
            }))?;
            self.session_clear.fresh = Some(receive);
        }
        let mover = if let Some(mover_channel) = mover_channel.filter(|_| self.gpu.is_some()) {
            let runs = mover_channel.clear_pools();
            self.observe_mover_pool(mover_channel);
            runs.into_iter()
                .map(|(table, first, cells)| {
                    (
                        MoverTable::from_index(table),
                        first,
                        first + u64::from(cells) * 4,
                    )
                })
                .collect()
        } else {
            Vec::new()
        };
        let rows = self
            .sparse_pools
            .iter()
            .map(|(&family, pool)| (family, 0, pool.row_pairs.len() as u32))
            .collect();
        let serial = self.session_clear.next_serial;
        self.session_clear.next_serial += 1;
        self.session_clear.open = Some(OpenClear {
            serial,
            next_dense: 0,
            dense_end: self.sampled_words.len() as u32,
            rows,
            mover,
            sent_all: false,
            landed: false,
        });
        Ok(())
    }

    /// A replacement clear has requests still to send or land: the new
    /// generation places nothing yet.
    pub(super) fn clearing(&self) -> bool {
        self.session_clear.open.is_some()
    }

    /// A placement begins: the pool and the mirrors hold more than a clear
    /// leaves.
    pub(super) fn mark_pool_written(&mut self) {
        self.session_clear.clean = false;
        self.session_clear.cpu_fresh = false;
    }

    /// Request the open clear's next records, as many as the drain's limits
    /// allow (at least one), as one request.
    pub(super) fn continue_session_clear(
        &mut self,
        device: &GpuDevice,
        queue: &crate::render::uploads::UploadQueue,
        sh: &crate::render::sh_volume::ShVolumeResources,
    ) -> Result<(), ShResidencyDrainError> {
        self.advance_session_clear()?;
        if !self
            .session_clear
            .open
            .as_ref()
            .is_some_and(|open| !open.sent_all)
        {
            return Ok(());
        }
        // A clear is the target transition's: building its records counts
        // there, and sending the request in `stream_send`.
        let resume = self.meter.pin(ShDrainPhase::Targets);
        let references = sh.depth_tiles.references();
        let built = self.take_clear_records(references);
        self.meter.unpin(resume);
        let (request, priors, serial, last) = built?;
        self.send_clear(
            Some((device, queue, &sh.mover_channel)),
            references,
            request,
            priors,
            serial,
            last,
        )
    }

    /// [`Self::continue_session_clear`] for a state with no GPU pools: its
    /// notes alone, landing at the policy's count.
    #[cfg(test)]
    pub(super) fn continue_session_clear_without_gpu(
        &mut self,
        references: &ProbeDepthTileReferences,
    ) -> Result<(), ShResidencyDrainError> {
        assert!(self.gpu.is_none(), "a GPU state clears through its drain");
        self.advance_session_clear()?;
        if !self
            .session_clear
            .open
            .as_ref()
            .is_some_and(|open| !open.sent_all)
        {
            return Ok(());
        }
        let (request, priors, serial, last) = self.take_clear_records(references)?;
        self.send_clear(None, references, request, priors, serial, last)
    }

    /// The open clear's next records under the drain's clear limit: the
    /// grid's words and texels a range at a time (their mirrors reset with
    /// them), then each family's row pairs, then the mover base words.
    /// Returns the request, the texels' words before it (the GPU's until it
    /// lands), its clear's serial, and whether it is the clear's last.
    #[allow(clippy::type_complexity)]
    fn take_clear_records(
        &mut self,
        references: &ProbeDepthTileReferences,
    ) -> Result<(WordRequest, Vec<(u32, u32)>, u64, bool), ShResidencyDrainError> {
        let grid = self.grid_dimensions();
        let tiled = references.tile_count() > 0;
        let record = self.session_clear.record;
        let mut open = self.session_clear.open.take().expect("a clear is open");
        let mut request = WordRequest::default();
        let mut priors = Vec::new();
        let mut updates = Vec::new();
        while open.remaining() && self.budget.may_continue(LimitedStep::Clear) {
            self.budget.record(LimitedStep::Clear);
            if open.next_dense < open.dense_end {
                let start = open.next_dense;
                let end = start.saturating_add(record).min(open.dense_end);
                let range = start as usize..end as usize;
                if tiled {
                    priors.extend(
                        (start..end).zip(self.sampled_words[range.clone()].iter().copied()),
                    );
                }
                self.compose_words[range.clone()].fill(0);
                self.sampled_words[range].fill(0);
                push_zero_span(&mut request.compose, start, end);
                updates.clear();
                updates.extend((start..end).map(|dense| (dense, 0u16, 0u16)));
                match super::gpu::capture_moment_texels(
                    &self.sampled_words,
                    &updates,
                    grid,
                    references,
                ) {
                    Ok(texels) => request.moments.extend(texels),
                    Err(error) => {
                        // Fatal, but the clear stays open, as it stood.
                        self.session_clear.open = Some(open);
                        return Err(error);
                    }
                }
                self.budget.work.clear_words += u64::from(end - start);
                open.next_dense = end;
                continue;
            }
            if let Some(run) = open.rows.iter_mut().find(|run| run.1 < run.2) {
                let (family, start) = (run.0, run.1);
                let end = start.saturating_add(record).min(run.2);
                request
                    .row_clears
                    .extend((start..end).map(|row| (family, row)));
                self.budget.work.clear_rows += u64::from(end - start);
                run.1 = end;
                continue;
            }
            if let Some(run) = open.mover.iter_mut().find(|run| run.1 < run.2) {
                let (table, start) = (run.0, run.1);
                let end = start.saturating_add(u64::from(record) * 4).min(run.2);
                request
                    .mover_releases
                    .extend((start..end).step_by(4).map(|offset| (table, offset)));
                self.budget.work.clear_rows += (end - start) / 4;
                run.1 = end;
            }
        }
        let last = !open.remaining();
        open.sent_all = last;
        let serial = open.serial;
        self.session_clear.open = Some(open);
        Ok((request, priors, serial, last))
    }

    /// Send one clear request, its texels registered for a mover's rewrite
    /// while it is out.
    fn send_clear(
        &mut self,
        gpu: Option<(
            &GpuDevice,
            &crate::render::uploads::UploadQueue,
            &MoverChannelResources,
        )>,
        references: &ProbeDepthTileReferences,
        request: WordRequest,
        priors: Vec<(u32, u32)>,
        serial: u64,
        last: bool,
    ) -> Result<(), ShResidencyDrainError> {
        let words_serial = self.note_texel_request(references, priors);
        let note = LandingNote::SessionClear {
            words_serial,
            clear_serial: serial,
            last,
        };
        match gpu {
            Some((device, queue, mover_channel)) if self.gpu.is_some() => {
                self.send_word_job(device, queue, mover_channel, request, note)
            }
            Some((_, queue, _)) => self.send_note(Some(queue), note),
            None => self.send_note(None, note),
        }
    }

    /// A clear request landed: its last, unless a later clear replaced it
    /// (whose own last will), leaves only the fresh mirrors' swap.
    pub(super) fn land_session_clear(&mut self, clear_serial: u64, last: bool) {
        if let Some(open) = self.session_clear.open.as_mut()
            && last
            && open.serial == clear_serial
        {
            open.landed = true;
        }
    }

    /// Swap in the fresh mirrors once the stream thread sent them, retiring
    /// the old ones there; then a clear whose last batch landed is done, and
    /// the pool is clean. Never waits: the build was handed off ahead of the
    /// clear's requests, in the thread's order, so it has arrived by the
    /// drain that lands the clear's last batch.
    fn advance_session_clear(&mut self) -> Result<(), ShResidencyDrainError> {
        if let Some(fresh) = self.session_clear.fresh.as_ref() {
            match fresh.try_recv() {
                Ok(mirrors) => {
                    #[cfg(test)]
                    {
                        self.session_clear.fresh_built_on = Some(mirrors.built_on);
                    }
                    let retired = self.swap_in_mirrors(mirrors);
                    self.discard_on_stream(retired);
                    self.session_clear.fresh = None;
                    self.session_clear.cpu_fresh = true;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    return Err(ShResidencyDrainError::StreamFailed(
                        "the stream thread dropped a replacement clear's fresh session".to_owned(),
                    ));
                }
            }
        }
        if self.session_clear.cpu_fresh
            && self
                .session_clear
                .open
                .as_ref()
                .is_some_and(|open| open.landed)
        {
            self.session_clear.open = None;
            self.session_clear.clean = true;
            self.forget_first_compose();
        }
        Ok(())
    }

    /// The session state of fixed size a clear resets at its start: open
    /// work, the compose frame's scratch and counters. Every mirror sized
    /// by the level is the fresh session's.
    fn reset_fixed_session_state(&mut self) {
        #[cfg(feature = "dev-tools")]
        self.probe_readback.invalidate();
        self.open_eviction = None;
        self.open_placement = None;
        self.open_undos.clear();
        self.promotion_cursor = None;
        self.compose_membership_changes.clear();
        self.compose_frame_plan = None;
        self.compose_input_regions.clear();
        self.compose_region_rows.clear();
        self.compose_residency_rows.clear();
        self.compose_animated_weights.clear();
        self.indirect_compose_diagnostics = ShComposePassDiagnostics::default();
        self.static_direct_compose_diagnostics = ShComposePassDiagnostics::default();
        self.animated_direct_compose_diagnostics = ShComposePassDiagnostics::default();
        self.compose_planning_cpu_micros = 0;
        self.indirect_compose_epoch = 0;
        self.direct_compose_epoch = 0;
    }

    /// Undo every growth and planned resize of the pools, one under way
    /// included, so the next session finds each family at the size the level's
    /// load created it with, and nothing asked. The mirrors empty with what
    /// they address. The grid's words stand, as the GPU holds them, for the
    /// clear the next session opens with. Pools still at their first size keep
    /// what they hold: records a shrink moved stay where it moved them.
    pub(in crate::render) fn restore_first_generation(
        &mut self,
        device: &GpuDevice,
        sh: &crate::render::sh_volume::ShVolumeResources,
        selection_weights: &wgpu::Buffer,
    ) -> Result<(), ShResidencyDrainError> {
        self.forget_growth();
        let Some(pools) = self.gpu.as_mut() else {
            return Ok(());
        };
        let resized = pools.past_first_generation();
        if resized.is_empty() {
            return Ok(());
        }
        pools.restore_first_generation(
            &resized,
            device,
            &self.base_metadata,
            sh,
            selection_weights,
        )?;
        self.reset_fixed_session_state();
        let fresh = SessionMirrors::fresh(&self.session_sizes());
        drop(self.swap_in_mirrors(fresh));
        self.session_clear.cpu_fresh = true;
        Ok(())
    }

    /// The CPU half of a whole session clear at once (tests): every mirror,
    /// the grid's words included.
    #[cfg(test)]
    pub(super) fn clear_session_mirrors(&mut self) {
        self.reset_fixed_session_state();
        self.targets.clear();
        let fresh = SessionMirrors::fresh(&self.session_sizes());
        drop(self.swap_in_mirrors(fresh));
        self.compose_words.fill(0);
        self.sampled_words.fill(0);
    }

    /// The open clear's serial and whether all of it is requested (tests).
    #[cfg(test)]
    pub(super) fn open_clear(&self) -> Option<(u64, bool)> {
        self.session_clear
            .open
            .as_ref()
            .map(|open| (open.serial, open.sent_all))
    }

    /// Clear records of `record` probes, rows or base words (tests).
    #[cfg(test)]
    pub(super) fn set_clear_record(&mut self, record: u32) {
        self.session_clear.record = record.max(1);
    }

    /// The thread the last fresh session mirrors were built on (tests).
    #[cfg(test)]
    pub(super) fn fresh_built_on(&self) -> Option<std::thread::ThreadId> {
        self.session_clear.fresh_built_on
    }

    /// The pool holds what a clear leaves (tests).
    #[cfg(test)]
    pub(super) fn pool_clean(&self) -> bool {
        self.session_clear.clean
    }
}

/// Append a span of zero words over `[start, end)`, joined to the request's
/// last span when it ends there.
fn push_zero_span(spans: &mut super::requests::WordSpans, start: u32, end: u32) {
    match spans.spans.last_mut() {
        Some((last_start, len)) if *last_start + *len == start => *len += end - start,
        _ => spans.spans.push((start, end - start)),
    }
    spans
        .words
        .resize(spans.words.len() + (end - start) as usize, 0);
}
