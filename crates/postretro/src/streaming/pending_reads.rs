//! The issuer's pending reads: absorption, cancellation, planning and completion.
//! See: context/lib/rendering_pipeline.md §4 (one issuer, one budget)

use std::ops::Range;
use std::sync::Arc;
use std::time::{Duration, Instant};

use postretro_level_loader::PrlLoadError;

use super::read_route::{ReadOutcome, ReadParts, ReadRecord, RegisteredRoute};
use super::request::{MAX_READ_RANGES, ReadRequest, StreamResource};
use super::schedule::{RangeSlot, ReadPlan, plan_next_read, split_span};

/// A request stamped when the frame thread handed it over, so read latency
/// covers queueing behind earlier reads.
pub(super) struct SubmittedRead {
    pub(super) route: Arc<RegisteredRoute>,
    pub(super) request: ReadRequest,
    pub(super) submitted_at: Instant,
}

/// Dropping one returns its held bytes to its route.
struct PendingRead {
    route: Arc<RegisteredRoute>,
    request: ReadRequest,
    submitted_at: Instant,
    parts: [Vec<u8>; MAX_READ_RANGES],
    /// Bit `i` is set while range `i` is still unread.
    unread: u8,
    /// Charged bytes of ranges already read, held until the request resolves.
    held_bytes: u64,
}

impl PendingRead {
    fn release_held(&mut self) {
        let bytes = std::mem::take(&mut self.held_bytes);
        if bytes != 0 {
            self.route.release_read_bytes(bytes);
        }
    }

    /// Delivers the parts read, and their charge with them.
    fn deliver_parts(mut self) {
        self.held_bytes = 0;
        let parts = ReadParts {
            parts: std::mem::take(&mut self.parts),
            len: self.request.ranges.len(),
        };
        self.route.deliver(self.request, ReadOutcome::Read(parts));
    }

    /// Ends the request without its bytes.
    fn resolve(mut self, outcome: ReadOutcome) {
        self.release_held();
        self.route.deliver(self.request, outcome);
    }
}

impl Drop for PendingRead {
    fn drop(&mut self) {
        self.release_held();
    }
}

/// One planned physical read, its route and its payload charge apart from
/// the pending reads, which another issuer thread may take over while it
/// runs.
pub(super) struct PlannedRead {
    pub(super) route: Arc<RegisteredRoute>,
    pub(super) span: Range<u64>,
    /// Span bytes the plan's ranges asked for: what the read charges.
    pub(super) payload_bytes: u64,
    plan: ReadPlan,
}

/// Every accepted request not yet resolved, in submission order.
#[derive(Default)]
pub(super) struct PendingReads {
    reads: Vec<PendingRead>,
}

impl PendingReads {
    pub(super) fn is_empty(&self) -> bool {
        self.reads.is_empty()
    }

    /// Queues one submission. An identical pending request on the same route
    /// absorbs it, keeping the more urgent of the two classes; a request
    /// with nothing to read completes at once, unless its key has departed.
    pub(super) fn accept(&mut self, submitted: SubmittedRead) {
        let request = submitted.request;
        if let Some(existing) = self.reads.iter_mut().find(|read| {
            Arc::ptr_eq(&read.route, &submitted.route) && read.request.same_item(&request)
        }) {
            existing.request.class = existing.request.class.min(request.class);
            return;
        }
        let mut read = PendingRead {
            route: submitted.route,
            request,
            submitted_at: submitted.submitted_at,
            parts: Default::default(),
            unread: 0,
            held_bytes: 0,
        };
        for range_index in 0..request.ranges.len() {
            if !request.ranges.get(range_index).is_empty() {
                read.unread |= 1 << range_index;
            }
        }
        if read.unread != 0 {
            self.reads.push(read);
        } else if read.route.is_targeted(request.key) {
            read.deliver_parts();
        } else {
            read.resolve(ReadOutcome::Cancelled);
        }
    }

    /// Drops every stopped route's requests, then cancels, in pending order,
    /// every request whose key left its resource's targets. Bytes already
    /// read for either are released.
    pub(super) fn cancel_departed(&mut self) {
        self.reads.retain(|read| !read.route.key().is_stopped());
        let mut index = 0;
        while index < self.reads.len() {
            let read = &self.reads[index];
            if read.route.is_targeted(read.request.key) {
                index += 1;
            } else {
                self.reads.remove(index).resolve(ReadOutcome::Cancelled);
            }
        }
    }

    pub(super) fn plan(&self, scratch: &mut PlanScratch) -> Option<PlannedRead> {
        scratch.collect(&self.reads);
        let plan = plan_next_read(&scratch.slots)?;
        let (first, _) = scratch.owners[plan.members[0]];
        let span = plan.span.clone();
        Some(PlannedRead {
            route: Arc::clone(&self.reads[first].route),
            payload_bytes: (span.end - span.start).saturating_sub(plan.gap_bytes(&scratch.slots)),
            span,
            plan,
        })
    }

    /// Splits a finished read into its requests' ranges and delivers, in read
    /// order, each request whose last range is now in hand; the rest keep
    /// their pending order. Gap bytes drop with the span. A failed read fails
    /// every request it served, whole.
    pub(super) fn finish(
        &mut self,
        read: &PlannedRead,
        result: Result<Vec<u8>, PrlLoadError>,
        scratch: &mut PlanScratch,
    ) {
        let in_hand = Instant::now();
        let span = &read.span;
        let span_bytes = span.end - span.start;
        let bytes = match result {
            Ok(bytes) if bytes.len() as u64 == span_bytes => bytes,
            Ok(bytes) => {
                let message = format!("returned {} bytes", bytes.len());
                let error = span_error(read.plan.resource, span, message);
                return self.fail_members(read, error, scratch);
            }
            Err(error) => return self.fail_members(read, error, scratch),
        };
        let members = &read.plan.members;
        scratch.latencies.clear();
        scratch.latencies.extend(members.iter().map(|&slot| {
            let (pending_index, _) = scratch.owners[slot];
            in_hand.duration_since(self.reads[pending_index].submitted_at)
        }));
        read.route.record_read(&ReadRecord {
            span_bytes,
            ranges_served: members.len(),
            gap_bytes: span_bytes - read.payload_bytes,
            latencies: &scratch.latencies,
        });
        let ranges: Vec<Range<u64>> = members
            .iter()
            .map(|&slot| scratch.slots[slot].range.clone())
            .collect();
        for (&slot, part) in members.iter().zip(split_span(span, bytes, &ranges)) {
            let (pending_index, range_index) = scratch.owners[slot];
            let pending = &mut self.reads[pending_index];
            pending.held_bytes += part.len() as u64;
            pending.parts[range_index] = part;
            pending.unread &= !(1 << range_index);
        }
        self.take_members(
            read,
            scratch,
            |pending| pending.unread == 0,
            |pending| {
                pending.deliver_parts();
            },
        );
    }

    /// Each request gets its own error, because `PrlLoadError` is not `Clone`.
    fn fail_members(&mut self, read: &PlannedRead, error: PrlLoadError, scratch: &PlanScratch) {
        read.route.release_read_bytes(read.payload_bytes);
        let message = error.to_string();
        let mut original = Some(error);
        self.take_members(
            read,
            scratch,
            |_| true,
            |pending| {
                let error = original
                    .take()
                    .unwrap_or_else(|| span_error(read.plan.resource, &read.span, message.clone()));
                pending.resolve(ReadOutcome::Failed(error));
            },
        );
    }

    /// Takes each request `read` served that `select` picks, once, in read
    /// order, and hands it to `resolve`.
    fn take_members(
        &mut self,
        read: &PlannedRead,
        scratch: &PlanScratch,
        select: impl Fn(&PendingRead) -> bool,
        mut resolve: impl FnMut(PendingRead),
    ) {
        let mut taken: Vec<Option<PendingRead>> = self.reads.drain(..).map(Some).collect();
        for &slot in &read.plan.members {
            let (pending_index, _) = scratch.owners[slot];
            if let Some(pending) = taken[pending_index].take_if(|pending| select(pending)) {
                resolve(pending);
            }
        }
        self.reads.extend(taken.into_iter().flatten());
    }
}

/// Planner input rebuilt before every read, kept across reads so steady
/// streaming reuses its capacity.
#[derive(Default)]
pub(super) struct PlanScratch {
    slots: Vec<RangeSlot>,
    /// `(pending index, range index)` of each slot.
    owners: Vec<(usize, usize)>,
    latencies: Vec<Duration>,
}

impl PlanScratch {
    /// Each pending request's tier is its key's live class, or its own class
    /// when its key has none (it has left the targets and is cancelled
    /// before its next read). Its load's rank is read here too.
    fn collect(&mut self, pending: &[PendingRead]) {
        self.slots.clear();
        self.owners.clear();
        for (pending_index, read) in pending.iter().enumerate() {
            let request = &read.request;
            let key = read.route.key();
            let tier = read
                .route
                .live_class(request.key)
                .unwrap_or(request.class)
                .tier();
            let load = key.load().order();
            for range_index in 0..request.ranges.len() {
                if read.unread & (1 << range_index) != 0 {
                    self.slots.push(RangeSlot {
                        load,
                        route: key.id(),
                        resource: request.resource,
                        tier,
                        range: request.ranges.get(range_index),
                    });
                    self.owners.push((pending_index, range_index));
                }
            }
        }
    }
}

fn span_error(resource: StreamResource, span: &Range<u64>, message: String) -> PrlLoadError {
    PrlLoadError::SectionValidation {
        section: resource.label(),
        message: format!("read of file span {}..{}: {message}", span.start, span.end),
    }
}
