// The frame side of a stream lane: batches land in request order, a bounded amount per drain.
// See: context/lib/rendering_pipeline.md §1 (Per-frame uploads), §4 (Streaming frame bounds)
//
// Each request is a ticket with a note the consumer reads once it has
// landed: once its last slice is submitted. Nothing overtakes: a ticket whose
// next slice is not built yet holds every later one. Slices submit through
// `UploadQueue`, the renderer's one submit chokepoint, so they keep their
// order against the frame's own writes.

use std::collections::VecDeque;

use super::{LentStaging, MarkSite, SliceBound, UploadQueue};
use crate::render::stream_thread::{BuiltSlice, LaneMessage, StreamJob, StreamLane};

/// When a drain lands what the stream thread built.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LandingPolicy {
    /// Production: each drain submits built slices in order up to the
    /// bound, at least one when one is built, and never waits.
    Bounded,
    /// Tests: every batch lands whole the given number of drains after its
    /// request, the drain waiting for its build.
    #[cfg_attr(not(test), allow(dead_code))]
    FixedCount(u32),
    /// Capture's synchronous path, and the renderer's unit tests by default:
    /// every batch lands before the call that asked for it returns.
    Synchronous,
}

impl LandingPolicy {
    /// What a level's stream lands under unless a caller sets another:
    /// bounded in every build but the renderer's own unit tests. No cargo
    /// feature changes it, so a release `dev-tools` playback lands bounded.
    pub(crate) const BUILD_DEFAULT: Self = if cfg!(test) {
        Self::Synchronous
    } else {
        Self::Bounded
    };
}

/// A build failed or the stream thread is gone. Fatal: nothing lands after.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StreamFailed(pub(crate) String);

/// One landed batch's facts: what it staged in all and how long it took to
/// build, read where its last slice lands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct LandedBatch {
    pub(crate) ticket: u64,
    pub(crate) bytes: u64,
    pub(crate) copies: u64,
    pub(crate) build_nanos: u64,
}

/// The slices one or more landings submitted: those with GPU work, and the
/// bytes and copies every slice staged, each counted in the landing that
/// submits it, a batch's last or not.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct LandedSlices {
    pub(crate) slices: u64,
    pub(crate) bytes: u64,
    pub(crate) copies: u64,
}

/// What a drain's bounded landing may submit: `bound`, of which the running
/// level's own landing took `landed` this frame when this drain is of a level
/// beside it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LandingBound {
    pub(crate) bound: SliceBound,
    pub(crate) landed: LandedSlices,
}

impl From<SliceBound> for LandingBound {
    fn from(bound: SliceBound) -> Self {
        Self {
            bound,
            landed: LandedSlices::default(),
        }
    }
}

/// One submitted slice, for tests reading landing order and bounds.
#[cfg(test)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SliceLog {
    pub(crate) ticket: u64,
    pub(crate) index: u32,
    pub(crate) last: bool,
    /// The landing call (drain) that submitted it, counted from one.
    pub(crate) drain: u64,
    pub(crate) bytes: u64,
    pub(crate) copies: u32,
    pub(crate) records: std::ops::Range<usize>,
}

struct Pending<N> {
    /// `None` for a request with nothing to build: it lands in its turn.
    ticket: Option<u64>,
    /// The landing call count when it was asked.
    requested: u64,
    note: N,
    slices: VecDeque<BuiltSlice>,
    received_last: bool,
    bytes: u64,
    copies: u64,
}

impl<N> Pending<N> {
    fn complete(&self) -> bool {
        self.ticket.is_none() || self.received_last
    }
}

/// A consumer's in-order landing queue over its lane. With no lane (a state
/// with no GPU pools) requests carry notes alone and land by policy.
pub(crate) struct StreamLanding<N> {
    lane: Option<StreamLane>,
    bound: SliceBound,
    site: MarkSite,
    pending: VecDeque<Pending<N>>,
    /// Landing calls so far: one per drain.
    drains: u64,
    failed: Option<String>,
    landed_batches: Vec<LandedBatch>,
    /// Slices submitted since the last take.
    landed_slices: LandedSlices,
    /// Requests made, and requests landed or dropped by a reset: a request
    /// numbered `n` (counted from one) has settled once `settled >= n`.
    requested: u64,
    settled: u64,
    returned_scratch: Vec<Vec<u8>>,
    #[cfg(test)]
    pub(crate) log: Vec<SliceLog>,
}

impl<N> StreamLanding<N> {
    pub(crate) fn new(lane: Option<StreamLane>, bound: SliceBound, site: MarkSite) -> Self {
        Self {
            lane,
            bound,
            site,
            pending: VecDeque::new(),
            drains: 0,
            failed: None,
            landed_batches: Vec::new(),
            landed_slices: LandedSlices::default(),
            requested: 0,
            settled: 0,
            returned_scratch: Vec::new(),
            #[cfg(test)]
            log: Vec::new(),
        }
    }

    pub(crate) fn has_lane(&self) -> bool {
        self.lane.is_some()
    }

    /// Run `work` on the lane's thread, after every request sent before it
    /// and before any sent after; with no lane (a state with no GPU pools),
    /// here. A gone thread is fatal: the work never runs on this thread,
    /// where it could cost a frame what the stream thread exists to keep out.
    pub(crate) fn hand_off(&mut self, work: Box<dyn FnOnce() + Send>) -> Result<(), StreamFailed> {
        self.check()?;
        let Some(lane) = self.lane.as_ref() else {
            work();
            return Ok(());
        };
        if lane.run(work).is_err() {
            return Err(self.fail("the stream thread is gone".to_owned()));
        }
        Ok(())
    }

    /// Run `work` on the lane's thread ahead of every queued build, after the
    /// one running; with no lane, here. A gone thread is fatal, as for
    /// [`Self::hand_off`].
    pub(crate) fn run_ahead(&mut self, work: Box<dyn FnOnce() + Send>) -> Result<(), StreamFailed> {
        self.check()?;
        let Some(lane) = self.lane.as_ref() else {
            work();
            return Ok(());
        };
        if lane.run_ahead(work).is_err() {
            return Err(self.fail("the stream thread is gone".to_owned()));
        }
        Ok(())
    }

    /// Drop `leftovers` on the lane's thread; with no lane, here.
    pub(crate) fn discard(&self, leftovers: impl Send + 'static) {
        match self.lane.as_ref() {
            Some(lane) => lane.discard(leftovers),
            None => drop(leftovers),
        }
    }

    /// The lane's staging pool counts (acquired, created, live).
    #[cfg_attr(not(any(test, feature = "dev-tools")), allow(dead_code))]
    pub(crate) fn staging_counts(&self) -> Option<(u64, u64, u64)> {
        self.lane.as_ref().map(StreamLane::staging_counts)
    }

    /// The stream thread's build time on this lane so far, a running build's
    /// included; `None` with no lane.
    #[cfg_attr(not(any(test, feature = "dev-tools")), allow(dead_code))]
    pub(crate) fn build_busy_nanos(&self) -> Option<u64> {
        self.lane
            .as_ref()
            .map(|lane| lane.build_clock().busy_nanos())
    }

    /// Some request has not landed: its batch is building, waiting to be
    /// built, or built with slices still to submit.
    pub(crate) fn has_out(&self) -> bool {
        !self.pending.is_empty()
    }

    /// The notes of the requests not yet landed, oldest first.
    pub(crate) fn notes_out(&self) -> impl Iterator<Item = &N> {
        self.pending.iter().map(|pending| &pending.note)
    }

    /// The lane's recycled staging bytes (tests).
    #[cfg(test)]
    pub(crate) fn staging_free_bytes(&self) -> u64 {
        self.lane.as_ref().map_or(0, StreamLane::staging_free_bytes)
    }

    /// Ask for `job` (none: nothing to build) and keep `note` until it lands.
    pub(crate) fn request(
        &mut self,
        job: Option<Box<dyn StreamJob>>,
        note: N,
    ) -> Result<(), StreamFailed> {
        self.check()?;
        let ticket = match (job, self.lane.as_mut()) {
            (Some(job), Some(lane)) => match lane.send(job) {
                Ok(ticket) => Some(ticket),
                Err(_) => return Err(self.fail("the stream thread is gone".to_owned())),
            },
            (Some(job), None) => {
                drop(job);
                return Err(self.fail("a streamed batch was asked with no lane".to_owned()));
            }
            (None, _) => None,
        };
        self.requested += 1;
        self.pending.push_back(Pending {
            ticket,
            requested: self.drains,
            note,
            slices: VecDeque::new(),
            received_last: false,
            bytes: 0,
            copies: 0,
        });
        Ok(())
    }

    /// Until the next call, the thread builds the requests out up to the last
    /// one `needed` picks, by its number (see [`Self::requested`]) and note,
    /// before any other load's. Those ahead of it rise with it because it
    /// cannot go without them: its copies read what they write, and nothing
    /// lands past them. Their count is bounded: installs up to the load's
    /// in-hand cap, and evictions and promotions of clusters it holds.
    pub(crate) fn raise_through(&self, needed: impl Fn(u64, &N) -> bool) {
        let Some(lane) = self.lane.as_ref() else {
            return;
        };
        let mut below = 0;
        let mut sent = 0;
        for (number, pending) in (self.settled + 1..).zip(&self.pending) {
            sent = pending.ticket.map_or(sent, |ticket| ticket + 1);
            if needed(number, &pending.note) {
                below = sent;
            }
        }
        lane.raise_below(below);
    }

    /// Requests not yet landed.
    #[cfg(test)]
    pub(crate) fn out(&self) -> usize {
        self.pending.len()
    }

    /// The notes of the requests out, each with whether it is raised.
    #[cfg(test)]
    pub(crate) fn raised_out(&self) -> impl Iterator<Item = (&N, bool)> {
        let below = self.lane.as_ref().map_or(0, StreamLane::raised_below);
        self.pending.iter().map(move |pending| {
            let raised = pending.ticket.is_some_and(|ticket| ticket < below);
            (&pending.note, raised)
        })
    }

    /// Requests made so far: the number the latest one carries.
    pub(crate) fn requested(&self) -> u64 {
        self.requested
    }

    /// Whether every request up to the one numbered `request` (see
    /// [`Self::requested`]) has landed, or a reset dropped it.
    pub(crate) fn settled_through(&self, request: u64) -> bool {
        self.settled >= request
    }

    /// The ticket the lane's next job takes (tests).
    #[cfg(test)]
    pub(crate) fn next_ticket(&self) -> Option<u64> {
        self.lane.as_ref().map(StreamLane::next_ticket)
    }

    /// One drain's landing under `policy`; `unbounded` (a Settling drain)
    /// lifts the bound. Returns the notes of the batches that landed, in
    /// order.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn land(
        &mut self,
        queue: Option<&UploadQueue>,
        policy: LandingPolicy,
        unbounded: bool,
    ) -> Result<Vec<N>, StreamFailed> {
        let bound = (!unbounded).then_some(self.bound.into());
        self.land_within(queue, policy, bound)
    }

    /// [`Self::land`] under this drain's own bound, `None` unbounded: a
    /// bounded landing submits up to `bound`, which may exceed the slice
    /// size the lane cuts to (a raised drain budget lands more slices).
    pub(crate) fn land_within(
        &mut self,
        queue: Option<&UploadQueue>,
        policy: LandingPolicy,
        bound: Option<LandingBound>,
    ) -> Result<Vec<N>, StreamFailed> {
        self.land_up_to(queue, policy, bound, usize::MAX)
    }

    /// One drain's landing for a lane whose batches land whole: up to `limit`
    /// built batches when bounded.
    pub(crate) fn land_batches(
        &mut self,
        queue: Option<&UploadQueue>,
        policy: LandingPolicy,
        limit: usize,
    ) -> Result<Vec<N>, StreamFailed> {
        self.land_up_to(queue, policy, None, limit)
    }

    /// Begin a drain that lands its requests one at a time
    /// ([`Self::land_front`]): count it, and take every message that has
    /// arrived. A failed build or a gone thread fails here.
    pub(crate) fn begin_drain(&mut self) -> Result<(), StreamFailed> {
        self.drains += 1;
        self.pump()
    }

    /// Whether the oldest request out has a batch to build; `None` with none
    /// out.
    pub(crate) fn front_builds(&self) -> Option<bool> {
        self.pending.front().map(|front| front.ticket.is_some())
    }

    /// Land the oldest request out alone, where `policy` lets it land in this
    /// drain (see [`Self::begin_drain`]), and return its note. Its batch is
    /// submitted before this returns, so a frame write the caller makes for
    /// the note lands behind it, and ahead of the next request's batch.
    pub(crate) fn land_front(
        &mut self,
        queue: Option<&UploadQueue>,
        policy: LandingPolicy,
    ) -> Result<Option<N>, StreamFailed> {
        self.check()?;
        let Some(front) = self.pending.front() else {
            return Ok(None);
        };
        let due = match policy {
            LandingPolicy::Bounded => front.complete(),
            LandingPolicy::FixedCount(count) => self.drains - front.requested >= u64::from(count),
            LandingPolicy::Synchronous => true,
        };
        if !due {
            return Ok(None);
        }
        self.wait_complete(0)?;
        Ok(self.take_and_submit(queue, 1, None)?.pop())
    }

    fn land_up_to(
        &mut self,
        queue: Option<&UploadQueue>,
        policy: LandingPolicy,
        bound: Option<LandingBound>,
        limit: usize,
    ) -> Result<Vec<N>, StreamFailed> {
        self.drains += 1;
        self.pump()?;
        match policy {
            LandingPolicy::Synchronous => self.land_all(queue),
            LandingPolicy::FixedCount(count) => {
                let due = self
                    .pending
                    .iter()
                    .take_while(|pending| self.drains - pending.requested >= u64::from(count))
                    .count();
                for index in 0..due {
                    self.wait_complete(index)?;
                }
                self.take_and_submit(queue, due, None)
            }
            LandingPolicy::Bounded => {
                self.take_and_submit(queue, limit.min(self.pending.len()), bound)
            }
        }
    }

    /// Land every request out, waiting on the stream thread for each build:
    /// capture's synchronous path.
    pub(crate) fn land_all(&mut self, queue: Option<&UploadQueue>) -> Result<Vec<N>, StreamFailed> {
        self.pump()?;
        for index in 0..self.pending.len() {
            self.wait_complete(index)?;
        }
        self.take_and_submit(queue, self.pending.len(), None)
    }

    /// How many of the oldest requests out stand together under `same`, each
    /// against the oldest: 0 with none out.
    pub(crate) fn front_group(&self, same: impl Fn(&N, &N) -> bool) -> usize {
        let Some(front) = self.pending.front() else {
            return 0;
        };
        self.pending
            .iter()
            .take_while(|pending| same(&front.note, &pending.note))
            .count()
    }

    /// Drop each request out that `drops` names, unsubmitted; the rest keep
    /// their order. Its slices, and any the thread has still to build, drop
    /// on the thread. For a queue that never asks
    /// [`Self::settled_through`], which counts from the oldest.
    pub(crate) fn drop_where(&mut self, drops: impl Fn(&N) -> bool) {
        let mut slices = Vec::new();
        let before = self.pending.len();
        self.pending.retain_mut(|pending| {
            let dropped = drops(&pending.note);
            if dropped {
                slices.extend(pending.slices.drain(..));
            }
            !dropped
        });
        self.settled += (before - self.pending.len()) as u64;
        if !slices.is_empty() {
            self.discard(slices);
        }
    }

    /// Drop every request out: none of it lands. The thread drops their
    /// builds and slices; returns their notes.
    pub(crate) fn reset(&mut self) -> Vec<N> {
        let mut slices = Vec::new();
        let notes = self
            .pending
            .drain(..)
            .map(|pending| {
                slices.extend(pending.slices);
                pending.note
            })
            .collect::<Vec<_>>();
        self.settled = self.requested;
        if let Some(lane) = self.lane.as_ref() {
            lane.cancel_below(lane.next_ticket());
            if !slices.is_empty() {
                lane.discard(slices);
            }
        }
        notes
    }

    /// Batches landed since the last take.
    pub(crate) fn take_landed_batches(&mut self) -> Vec<LandedBatch> {
        std::mem::take(&mut self.landed_batches)
    }

    /// Slices submitted since the last take, with what they staged; an
    /// empty batch's marker slice submits nothing and is not counted.
    pub(crate) fn take_landed_slices(&mut self) -> LandedSlices {
        std::mem::take(&mut self.landed_slices)
    }

    /// Byte vectors of batches packed by hand (tests), back once built.
    pub(crate) fn take_returned_scratch(&mut self) -> Option<Vec<u8>> {
        self.returned_scratch
            .drain(..)
            .max_by_key(|scratch| scratch.capacity())
    }

    fn fail(&mut self, reason: String) -> StreamFailed {
        self.failed.get_or_insert(reason.clone());
        StreamFailed(reason)
    }

    fn check(&self) -> Result<(), StreamFailed> {
        match &self.failed {
            Some(reason) => Err(StreamFailed(reason.clone())),
            None => Ok(()),
        }
    }

    /// Take every message that has arrived.
    fn pump(&mut self) -> Result<(), StreamFailed> {
        self.check()?;
        loop {
            let Some(lane) = self.lane.as_mut() else {
                return Ok(());
            };
            match lane.try_recv() {
                Ok(Some(message)) => self.route(message),
                Ok(None) => break,
                Err(_) => return Err(self.fail("the stream thread is gone".to_owned())),
            }
        }
        self.check()
    }

    /// Wait until the request at `index` has every slice.
    fn wait_complete(&mut self, index: usize) -> Result<(), StreamFailed> {
        while !self.pending[index].complete() {
            self.check()?;
            let Some(lane) = self.lane.as_mut() else {
                return Err(self.fail("a streamed batch is out with no lane".to_owned()));
            };
            match lane.recv() {
                Ok(message) => self.route(message),
                Err(_) => return Err(self.fail("the stream thread is gone".to_owned())),
            }
        }
        self.check()
    }

    fn route(&mut self, message: LaneMessage) {
        let ticket = match &message {
            LaneMessage::Slice(slice) => Some(slice.ticket),
            LaneMessage::Failed { ticket, .. } => *ticket,
        };
        let pending = self
            .pending
            .iter_mut()
            .find(|pending| ticket.is_some() && pending.ticket == ticket);
        match (message, pending) {
            (LaneMessage::Slice(slice), Some(pending)) => {
                pending.received_last |= slice.last;
                pending.slices.push_back(slice);
            }
            // A request's build failed, or work handed to the lane panicked.
            (LaneMessage::Failed { reason, .. }, Some(_))
            | (
                LaneMessage::Failed {
                    ticket: None,
                    reason,
                },
                None,
            ) => {
                self.failed.get_or_insert(reason);
            }
            // A dropped request's work, built before the thread saw the reset.
            (LaneMessage::Slice(slice), None) => {
                if let Some(lane) = self.lane.as_ref() {
                    lane.discard(slice);
                }
            }
            (LaneMessage::Failed { .. }, None) => {}
        }
    }

    /// Take slices in order from the first `limit` requests, under `bound`
    /// when given (at least one built slice, the running level's counted in a
    /// frame it landed first), submit them as one, and return
    /// the notes of the requests whose last slice went.
    fn take_and_submit(
        &mut self,
        queue: Option<&UploadQueue>,
        limit: usize,
        bound: Option<LandingBound>,
    ) -> Result<Vec<N>, StreamFailed> {
        self.check()?;
        let mut taken: Vec<BuiltSlice> = Vec::new();
        let mut landed = Vec::new();
        let before = bound.map(|bound| bound.landed).unwrap_or_default();
        let (mut bytes, mut copies, mut real) = (before.bytes, before.copies, before.slices);
        let bound = bound.map(|bound| bound.bound);
        'requests: while landed.len() < limit {
            let Some(front) = self.pending.front_mut() else {
                break;
            };
            if front.ticket.is_some() {
                while let Some(slice) = front.slices.front() {
                    if let Some(bound) = bound
                        && !slice.commands.is_empty()
                        && real > 0
                        && (bytes + slice.bytes > bound.bytes
                            || copies + u64::from(slice.copies) > u64::from(bound.copies))
                    {
                        break 'requests;
                    }
                    let slice = front.slices.pop_front().expect("checked front");
                    if !slice.commands.is_empty() {
                        real += 1;
                        bytes += slice.bytes;
                        copies += u64::from(slice.copies);
                    }
                    front.bytes += slice.bytes;
                    front.copies += u64::from(slice.copies);
                    let last = slice.last;
                    if last {
                        self.landed_batches.push(LandedBatch {
                            ticket: slice.ticket,
                            bytes: front.bytes,
                            copies: front.copies,
                            build_nanos: slice.build_nanos,
                        });
                    }
                    taken.push(slice);
                    if last {
                        break;
                    }
                }
                if !front.received_last || !front.slices.is_empty() {
                    // Its next slice is not built yet: it holds every later one.
                    break;
                }
            }
            let front = self.pending.pop_front().expect("checked front");
            self.settled += 1;
            landed.push(front.note);
        }
        self.submit_slices(queue, taken);
        Ok(landed)
    }

    fn submit_slices(&mut self, queue: Option<&UploadQueue>, taken: Vec<BuiltSlice>) {
        if taken.is_empty() {
            return;
        }
        let mut commands = Vec::with_capacity(taken.len());
        let mut staging = Vec::with_capacity(taken.len());
        for mut slice in taken {
            #[cfg(test)]
            self.log.push(SliceLog {
                ticket: slice.ticket,
                index: slice.index,
                last: slice.last,
                drain: self.drains,
                bytes: slice.bytes,
                copies: slice.copies,
                records: slice.records.clone(),
            });
            if !slice.commands.is_empty() {
                self.landed_slices.slices += 1;
                commands.append(&mut slice.commands);
            }
            self.landed_slices.bytes += slice.bytes;
            self.landed_slices.copies += u64::from(slice.copies);
            staging.extend(slice.staging.take().and_then(LentStaging::submitted));
            if let Some(scratch) = slice.scratch.take() {
                self.returned_scratch.push(scratch);
            }
        }
        if !commands.is_empty() {
            queue
                .expect("a built slice lands through the queue")
                .submit_marked(self.site, commands);
        }
        if let Some(lane) = self.lane.as_ref() {
            for staging in staging {
                lane.recycle(staging);
            }
        }
    }
}

impl<N> Drop for StreamLanding<N> {
    fn drop(&mut self) {
        // Slices out drop on the stream thread, as the lane's close does.
        let slices: Vec<BuiltSlice> = self
            .pending
            .drain(..)
            .flat_map(|pending| pending.slices)
            .collect();
        if let Some(lane) = self.lane.as_ref()
            && !slices.is_empty()
        {
            lane.discard(slices);
        }
    }
}
