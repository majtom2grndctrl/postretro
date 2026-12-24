//! The one read issuer: every load's streamed positional reads, by tier, load and offset.
//! See: context/lib/rendering_pipeline.md §4 (one issuer, one budget)

// One thread at a time holds the issuer's turn: it takes submissions, plans
// and reads. A second thread stands by, idle. A route can retire while its
// positional read is still blocked in the OS; the read cannot be cancelled,
// so the retirement passes the turn to the stand-by, and the blocked thread
// returns its bytes to that route and becomes the stand-by. A load that ends
// stops all its routes before the first retires (`StreamLoad::retire`), so the
// stand-by never follows it into another of its reads. Nothing another load
// waits for therefore waits on an ended load's read.

use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::Instant;

use super::pending_reads::{PendingReads, PlanScratch, PlannedRead, SubmittedRead};
use super::read_route::{ReadRoute, RegisteredRoute, RouteKey};
use super::request::ReadRequest;

/// The issuer threads' name. It predates the shared layer; tests and
/// diagnostics name it.
pub(crate) const READ_ISSUER_THREAD_NAME: &str = "sh-probe-read";

/// The thread with the turn, and its stand-by.
const ISSUER_THREADS: usize = 2;

#[derive(Default)]
struct IssuerState {
    /// Submissions the issuer has not taken yet. Each live route reserves
    /// room for its permits, and a retiring route takes its own out, so a
    /// submission never waits, is never refused, and never allocates.
    submitted: Vec<SubmittedRead>,
    /// The permits of every live route.
    permits: usize,
    /// The pending reads while a read is in flight, for whichever thread
    /// holds the turn when it ends; otherwise that thread holds them.
    pending: PendingReads,
    in_flight: Option<Arc<RegisteredRoute>>,
    /// Retired routes, dropped here on the issuer's side: a route may hold
    /// the last handle on its level's file.
    retired: Vec<Arc<RegisteredRoute>>,
    /// Which turn is running. A retirement that passes the turn on starts
    /// the next one.
    turn: u64,
    turn_held: bool,
    closed: bool,
}

struct IssuerShared {
    state: Mutex<IssuerState>,
    /// The turn's holder waits here for work.
    work: Condvar,
    /// The stand-by waits here for the turn.
    relief: Condvar,
}

impl IssuerShared {
    /// Held only to move entries, never across a read or a route method.
    fn lock(&self) -> MutexGuard<'_, IssuerState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn close(&self) {
        self.lock().closed = true;
        self.work.notify_all();
        self.relief.notify_all();
    }

    /// Waits for the turn; `None` once the issuer closes.
    fn take_turn(&self) -> Option<u64> {
        let mut state = self.lock();
        while state.turn_held && !state.closed {
            state = self
                .relief
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
        if state.closed {
            return None;
        }
        state.turn_held = true;
        Some(state.turn)
    }
}

/// The issuer's threads. Dropping it stops them before their next read and
/// joins them; an OS read already in flight finishes first.
pub(crate) struct ReadIssuer {
    shared: Arc<IssuerShared>,
    threads: Vec<JoinHandle<()>>,
}

impl std::fmt::Debug for ReadIssuer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ReadIssuer").finish_non_exhaustive()
    }
}

impl ReadIssuer {
    /// Starts the threads over no route. On a spawn failure a thread already
    /// started stops before the error returns.
    pub(crate) fn spawn() -> std::io::Result<Self> {
        let mut issuer = Self {
            shared: Arc::new(IssuerShared {
                state: Mutex::default(),
                work: Condvar::new(),
                relief: Condvar::new(),
            }),
            threads: Vec::with_capacity(ISSUER_THREADS),
        };
        for _ in 0..ISSUER_THREADS {
            let shared = Arc::clone(&issuer.shared);
            let thread = thread::Builder::new()
                .name(READ_ISSUER_THREAD_NAME.into())
                .spawn(move || issuer_thread(&shared))?;
            issuer.threads.push(thread);
        }
        Ok(issuer)
    }

    /// Registers `route` under `key`. `permits` is the most submissions the
    /// route's resource can have outstanding: each holds one of its permits
    /// until the frame admits its completion.
    pub(crate) fn register(
        &self,
        key: Arc<RouteKey>,
        route: Box<dyn ReadRoute>,
        permits: usize,
    ) -> ReadRouteHandle {
        let mut state = self.shared.lock();
        state.permits += permits;
        let permitted = state.permits;
        state.submitted.reserve(permitted);
        drop(state);
        ReadRouteHandle {
            shared: Arc::clone(&self.shared),
            route: Some(Arc::new(RegisteredRoute::new(key, route))),
            permits,
        }
    }
}

impl Drop for ReadIssuer {
    fn drop(&mut self) {
        self.shared.close();
        for thread in self.threads.drain(..) {
            let _ = thread.join();
        }
    }
}

/// The frame side of one registered route: the only way to submit to it.
/// Dropping the handle retires the route, without waiting on anything: its
/// queued reads and decodes never start, one already running delivers
/// nowhere, and every byte returns to its ledger. The route, and the source
/// it reads through, drop on the issuer's side once nothing reads through
/// them; its owner drops its own handle on that source first.
pub(crate) struct ReadRouteHandle {
    shared: Arc<IssuerShared>,
    /// Taken only by the drop, which hands it to the issuer's side whole.
    route: Option<Arc<RegisteredRoute>>,
    permits: usize,
}

impl std::fmt::Debug for ReadRouteHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("ReadRouteHandle")
            .field(self.route().key())
            .finish()
    }
}

impl ReadRouteHandle {
    fn route(&self) -> &Arc<RegisteredRoute> {
        self.route.as_ref().expect("held until the drop")
    }

    /// Queues one request without blocking on a read. Refused only for a
    /// route that stopped by itself (its receiver went, or it panicked), an
    /// issuer that stopped, or another resource's request.
    pub(crate) fn submit(&self, request: ReadRequest) -> Result<(), &'static str> {
        if request.resource != self.route().key().resource() {
            return Err("read route belongs to another resource");
        }
        let mut state = self.live_issuer()?;
        state.submitted.push(SubmittedRead {
            route: Arc::clone(self.route()),
            request,
            submitted_at: Instant::now(),
        });
        drop(state);
        self.shared.work.notify_one();
        Ok(())
    }

    /// Fails once the route stopped by itself, or the issuer did: the reads
    /// still owed will never complete.
    pub(crate) fn check(&self) -> Result<(), &'static str> {
        self.live_issuer().map(drop)
    }

    fn live_issuer(&self) -> Result<MutexGuard<'_, IssuerState>, &'static str> {
        if self.route().key().is_stopped() {
            return Err("read route stopped");
        }
        let state = self.shared.lock();
        if state.closed {
            return Err("read issuer stopped");
        }
        Ok(state)
    }
}

impl Drop for ReadRouteHandle {
    fn drop(&mut self) {
        let Some(route) = self.route.take() else {
            return;
        };
        route.key().stop();
        let mut state = self.shared.lock();
        state.permits -= self.permits;
        if state.closed {
            return;
        }
        state
            .submitted
            .retain(|submitted| !Arc::ptr_eq(&submitted.route, &route));
        let blocked = state
            .in_flight
            .take_if(|reading| Arc::ptr_eq(reading, &route))
            .is_some();
        state.retired.push(route);
        if blocked {
            state.turn += 1;
            state.turn_held = false;
        }
        drop(state);
        if blocked {
            self.shared.relief.notify_one();
        } else {
            self.shared.work.notify_one();
        }
    }
}

/// Route methods cannot unwind into the issuer. Should it panic itself, it
/// closes, so submissions fail loudly instead of waiting forever.
struct CloseOnPanic<'a>(&'a IssuerShared);

impl Drop for CloseOnPanic<'_> {
    fn drop(&mut self) {
        if thread::panicking() {
            self.0.close();
        }
    }
}

fn issuer_thread(shared: &IssuerShared) {
    let _close = CloseOnPanic(shared);
    while let Some(turn) = shared.take_turn() {
        issue_reads(shared, turn);
    }
}

/// Runs one turn, until the issuer closes or a retirement passes the turn on.
///
/// Each pass takes every newly submitted request, drops stopped routes'
/// work, cancels pending work whose key left its resource's targets, then
/// issues one planned physical read. Taking new requests between reads lets
/// fresh mandatory work preempt the rest of the optional tier.
fn issue_reads(shared: &IssuerShared, turn: u64) {
    let mut pending = std::mem::take(&mut shared.lock().pending);
    let mut scratch = PlanScratch::default();
    let mut submitted = Vec::new();
    let mut retired = Vec::new();
    loop {
        {
            let mut state = shared.lock();
            while !state.closed
                && pending.is_empty()
                && state.submitted.is_empty()
                && state.retired.is_empty()
            {
                state = shared
                    .work
                    .wait(state)
                    .unwrap_or_else(PoisonError::into_inner);
            }
            if state.closed {
                return;
            }
            // Appended, never swapped: the frame side keeps its capacity.
            submitted.append(&mut state.submitted);
            retired.append(&mut state.retired);
        }
        for submission in submitted.drain(..) {
            pending.accept(submission);
        }
        pending.cancel_departed();
        for route in retired.drain(..) {
            route.retired();
        }
        let Some(read) = pending.plan(&mut scratch) else {
            continue;
        };
        let started = Instant::now();
        let held = issue_read(shared, turn, &read, &mut pending, &mut scratch);
        if let Some(busy) = read.route.key().load().busy() {
            busy.record(started.elapsed());
        }
        if !held {
            return;
        }
    }
}

/// One physical read and what it completes. False once the turn has passed
/// to the stand-by, which then has the pending reads.
fn issue_read(
    shared: &IssuerShared,
    turn: u64,
    read: &PlannedRead,
    pending: &mut PendingReads,
    scratch: &mut PlanScratch,
) -> bool {
    let route = &read.route;
    if !route.charge_read_bytes(read.payload_bytes) {
        return true;
    }
    {
        // Under the lock a retirement either stops this read here or sees it
        // in flight.
        let mut state = shared.lock();
        if state.closed || route.key().is_stopped() {
            drop(state);
            route.release_read_bytes(read.payload_bytes);
            return true;
        }
        state.pending = std::mem::take(pending);
        state.in_flight = Some(Arc::clone(route));
    }
    let result = route.read_span(read.span.clone());
    let closed = {
        let mut state = shared.lock();
        if state.turn != turn {
            drop(state);
            route.release_read_bytes(read.payload_bytes);
            return false;
        }
        state.in_flight = None;
        *pending = std::mem::take(&mut state.pending);
        state.closed
    };
    match result {
        Some(result) if !closed => pending.finish(read, result, scratch),
        _ => route.release_read_bytes(read.payload_bytes),
    }
    true
}

#[cfg(test)]
#[path = "issuer_tests.rs"]
mod tests;
