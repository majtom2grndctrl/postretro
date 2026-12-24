//! One resource of one load on the shared read issuer: its route, and when it stops.
//! See: context/lib/rendering_pipeline.md §4 (one issuer, one budget)

use std::ops::Range;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use postretro_level_loader::PrlLoadError;

use super::drain_budget::DrainClass;
use super::load::StreamLoad;
use super::request::{MAX_READ_RANGES, ReadRequest, StreamResource};

/// One resource's side of the shared issuer: its target membership, its
/// reader, its in-memory byte accounting, and where its bytes go.
///
/// Every method runs on an issuer thread. An implementor must not block
/// except in `read_span` and in `deliver`'s bounded queue send, which its
/// resource sizes so that it never waits.
pub(crate) trait ReadRoute: Send + Sync {
    /// Whether the resource still targets `key`. Checked before every
    /// physical read; a request whose key fails it is cancelled whole.
    fn is_targeted(&self, key: u32) -> bool;
    /// One physical positional read. Must return exactly the span's length,
    /// and may reject a span outside the resource's own sections.
    fn read_span(&self, span: Range<u64>) -> Result<Vec<u8>, PrlLoadError>;
    /// Payload bytes (gaps excluded) a read is about to bring into memory.
    /// They stay charged after delivery until the resource consumes them.
    fn charge_read_bytes(&self, bytes: u64);
    /// Returns charged bytes that will never be delivered: a failed or
    /// cancelled read, a request cancelled or failed after a partial read,
    /// or any read of a route that stopped.
    fn release_read_bytes(&self, bytes: u64);
    /// Counters for one successful physical read.
    fn record_read(&self, read: &ReadRecord<'_>);
    /// Hands over a request's one outcome. False when the resource's
    /// receiver is gone, the bytes released; the route then stops.
    fn deliver(&self, request: ReadRequest, outcome: ReadOutcome) -> bool;
    /// `key`'s live class, read from the target set the frame thread writes;
    /// `None` when `key` is not a member (every production publish stores a
    /// class with each member). A pending request's tier is read from it
    /// before every plan, so a request whose key turned mandatory after its
    /// submission is lifted, and one whose key turned optional is lowered,
    /// without a message to the issuer. A request whose key is not a member
    /// keeps its own class until the membership check cancels it.
    fn live_class(&self, key: u32) -> Option<DrainClass>;
    /// The route retired: drop what it handed on and has not started, such
    /// as its queued decodes. Called once.
    fn retired(&self) {}
}

/// One successful physical read, as its route's counters see it.
#[derive(Debug)]
pub(crate) struct ReadRecord<'a> {
    pub(crate) span_bytes: u64,
    /// Ranges the read served; more than one means it was coalesced.
    pub(crate) ranges_served: usize,
    /// Bytes read only to bridge ranges, then discarded.
    pub(crate) gap_bytes: u64,
    /// Submission-to-bytes-in-hand time of each served range, in read order.
    pub(crate) latencies: &'a [Duration],
}

#[derive(Debug)]
pub(crate) enum ReadOutcome {
    /// Every range was read.
    Read(ReadParts),
    /// A read the request needed failed; the whole request fails.
    Failed(PrlLoadError),
    /// The resource stopped targeting the key before every range was read.
    Cancelled,
}

/// One buffer per request range, in the request's range order. An empty
/// range yields an empty buffer.
#[derive(Debug, Default)]
pub(crate) struct ReadParts {
    pub(super) parts: [Vec<u8>; MAX_READ_RANGES],
    pub(super) len: usize,
}

impl ReadParts {
    fn bytes(&self) -> u64 {
        self.parts.iter().map(|part| part.len() as u64).sum()
    }
}

impl IntoIterator for ReadParts {
    type Item = Vec<u8>;
    type IntoIter = std::iter::Take<std::array::IntoIter<Vec<u8>, MAX_READ_RANGES>>;

    fn into_iter(self) -> Self::IntoIter {
        self.parts.into_iter().take(self.len)
    }
}

/// The key one resource of one load registers and submits under, shared by
/// its route and its queued decodes. Ids are never reused in a process.
#[derive(Debug)]
pub(crate) struct RouteKey {
    id: u64,
    load: Arc<StreamLoad>,
    resource: StreamResource,
    stopped: AtomicBool,
}

static NEXT_ROUTE_ID: AtomicU64 = AtomicU64::new(1);

impl RouteKey {
    pub(crate) fn new(load: &Arc<StreamLoad>, resource: StreamResource) -> Arc<Self> {
        Arc::new(Self {
            id: NEXT_ROUTE_ID.fetch_add(1, Ordering::Relaxed),
            load: Arc::clone(load),
            resource,
            stopped: AtomicBool::new(false),
        })
    }

    pub(super) fn id(&self) -> u64 {
        self.id
    }

    pub(super) fn load(&self) -> &StreamLoad {
        &self.load
    }

    pub(super) fn resource(&self) -> StreamResource {
        self.resource
    }

    /// The route retired, lost its receiver, or panicked, or its whole load
    /// ended: none of its reads or decodes start, and one already running
    /// delivers nowhere.
    pub(crate) fn is_stopped(&self) -> bool {
        self.stopped.load(Ordering::Acquire) || self.load.is_retired()
    }

    /// Whether this call stopped it.
    pub(super) fn stop(&self) -> bool {
        !self.stopped.swap(true, Ordering::AcqRel)
    }
}

/// A route under its key. A route method that panics stops its own route and
/// leaves the issuer thread, and every other route's reads, running.
pub(super) struct RegisteredRoute {
    key: Arc<RouteKey>,
    route: Box<dyn ReadRoute>,
}

impl RegisteredRoute {
    pub(super) fn new(key: Arc<RouteKey>, route: Box<dyn ReadRoute>) -> Self {
        Self { key, route }
    }

    pub(super) fn key(&self) -> &RouteKey {
        &self.key
    }

    fn guarded<T>(&self, call: impl FnOnce(&dyn ReadRoute) -> T) -> Option<T> {
        match catch_unwind(AssertUnwindSafe(|| call(self.route.as_ref()))) {
            Ok(value) => Some(value),
            Err(panic) => {
                if self.key.stop() {
                    log::error!(
                        "[Streaming] the {} read route panicked: {}; its reads stop",
                        self.key.resource.label(),
                        panic_message(panic.as_ref()),
                    );
                }
                None
            }
        }
    }

    pub(super) fn is_targeted(&self, key: u32) -> bool {
        self.guarded(|route| route.is_targeted(key))
            .unwrap_or(false)
    }

    pub(super) fn live_class(&self, key: u32) -> Option<DrainClass> {
        self.guarded(|route| route.live_class(key)).flatten()
    }

    /// `None` when the read panicked.
    pub(super) fn read_span(&self, span: Range<u64>) -> Option<Result<Vec<u8>, PrlLoadError>> {
        self.guarded(|route| route.read_span(span))
    }

    /// Whether the bytes were charged.
    pub(super) fn charge_read_bytes(&self, bytes: u64) -> bool {
        self.guarded(|route| route.charge_read_bytes(bytes))
            .is_some()
    }

    pub(super) fn release_read_bytes(&self, bytes: u64) {
        self.guarded(|route| route.release_read_bytes(bytes));
    }

    pub(super) fn record_read(&self, read: &ReadRecord<'_>) {
        self.guarded(|route| route.record_read(read));
    }

    pub(super) fn retired(&self) {
        self.guarded(|route| route.retired());
    }

    /// A stopped route's outcome goes nowhere, its bytes released.
    pub(super) fn deliver(&self, request: ReadRequest, outcome: ReadOutcome) {
        if self.key.is_stopped() {
            if let ReadOutcome::Read(parts) = outcome {
                self.release_read_bytes(parts.bytes());
            }
            return;
        }
        if self.guarded(|route| route.deliver(request, outcome)) == Some(false) {
            self.key.stop();
        }
    }
}

pub(super) fn panic_message(panic: &(dyn std::any::Any + Send)) -> &str {
    panic
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| panic.downcast_ref::<String>().map(String::as_str))
        .unwrap_or("non-string panic payload")
}
