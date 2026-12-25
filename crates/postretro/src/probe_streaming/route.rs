//! Reflection probes' route on the shared read issuer: targets, bytes, and
//! the completion handoff. Tiles are stored raw, so a read record goes
//! straight to the frame with no decode; its distance tile is checked here,
//! as the whole-section decoder checks every distance region.
//! See: context/lib/rendering_pipeline.md §4 (one issuer, one budget)

use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};

use postretro_level_loader::{PrlLoadError, ReflectionProbeStreamSource};

use super::MAX_PROBE_STREAM_PERMITS;
use crate::streaming::drain_budget::DrainClass;
use crate::streaming::held_bytes::{ByteLedger, HeldBytes};
use crate::streaming::read_route::{ReadOutcome, ReadRecord, ReadRoute};
use crate::streaming::request::{ReadRequest, StreamResource};
use crate::streaming::target_set::TargetSet;

/// Completions the frame side can have outstanding: one per permit, so the
/// issuer never waits on the frame.
pub(crate) const PROBE_COMPLETION_CAPACITY: usize = MAX_PROBE_STREAM_PERMITS;

/// A read probe record as the session receives it.
#[derive(Debug)]
pub(crate) enum ProbeReadResult {
    /// The record's colour chain and distance tile, exactly as stored.
    Read { colour: Vec<u8>, distance: Vec<u8> },
    /// The read failed, or its distance tile holds a value the decoder
    /// refuses; the record is never uploaded.
    Failed(PrlLoadError),
    /// The probe left the targets before every range was read.
    Cancelled,
}

#[derive(Debug)]
pub(crate) struct ProbeCompletion {
    pub(crate) request: ReadRequest,
    pub(crate) result: ProbeReadResult,
    /// The route ledger's charge for this completion until the session
    /// consumes or drops it: a read record's stored size, otherwise nothing.
    pub(crate) held: HeldBytes,
}

/// Route-side counters shared with the frame thread.
#[derive(Debug, Default)]
pub(crate) struct ProbeRouteLedger {
    /// Tile bytes in hand and not yet consumed by the session: charged as the
    /// issuer reads them, released when the frame takes the completion.
    in_memory_bytes: AtomicU64,
    physical_reads: AtomicU64,
    span_bytes: AtomicU64,
    /// Probe reads merge only byte-contiguous ranges, so this stays 0.
    gap_bytes: AtomicU64,
}

impl ProbeRouteLedger {
    #[cfg(test)]
    pub(crate) fn in_memory_bytes(&self) -> u64 {
        self.in_memory_bytes.load(Ordering::Acquire)
    }

    /// Positional reads the issuer performed for this route; a coalesced
    /// read of several ranges counts once.
    #[cfg(test)]
    pub(crate) fn physical_reads(&self) -> u64 {
        self.physical_reads.load(Ordering::Acquire)
    }

    fn charge(&self, bytes: u64) {
        self.in_memory_bytes.fetch_add(bytes, Ordering::AcqRel);
    }

    fn release(&self, bytes: u64) {
        self.in_memory_bytes.fetch_sub(bytes, Ordering::AcqRel);
    }
}

impl ByteLedger for ProbeRouteLedger {
    fn take_back(&self, bytes: u64) {
        self.release(bytes);
    }
}

/// Reads tiles through the level's retained file, checks the session's
/// targets, and hands each read record to the session's completion queue.
pub(crate) struct ProbeReadRoute {
    source: Arc<ReflectionProbeStreamSource>,
    targets: Arc<TargetSet>,
    ledger: Arc<ProbeRouteLedger>,
    completed: SyncSender<ProbeCompletion>,
}

/// A route and the frame side's completion receiver.
pub(crate) fn probe_route(
    source: Arc<ReflectionProbeStreamSource>,
    targets: Arc<TargetSet>,
    ledger: Arc<ProbeRouteLedger>,
) -> (ProbeReadRoute, Receiver<ProbeCompletion>) {
    let (completed, receiver) = sync_channel(PROBE_COMPLETION_CAPACITY);
    (
        ProbeReadRoute {
            source,
            targets,
            ledger,
            completed,
        },
        receiver,
    )
}

impl ProbeReadRoute {
    fn complete(&self, request: ReadRequest, result: ProbeReadResult, held: HeldBytes) -> bool {
        self.completed
            .send(ProbeCompletion {
                request,
                result,
                held,
            })
            .is_ok()
    }
}

impl ReadRoute for ProbeReadRoute {
    fn is_targeted(&self, key: u32) -> bool {
        self.targets.contains(key)
    }

    fn live_class(&self, key: u32) -> Option<DrainClass> {
        self.targets.class(key)
    }

    fn read_span(&self, span: Range<u64>) -> Result<Vec<u8>, PrlLoadError> {
        self.source.read_file_span(span)
    }

    fn charge_read_bytes(&self, bytes: u64) {
        self.ledger.charge(bytes);
    }

    fn release_read_bytes(&self, bytes: u64) {
        self.ledger.release(bytes);
    }

    fn record_read(&self, read: &ReadRecord<'_>) {
        self.ledger.physical_reads.fetch_add(1, Ordering::AcqRel);
        self.ledger
            .span_bytes
            .fetch_add(read.span_bytes, Ordering::AcqRel);
        self.ledger
            .gap_bytes
            .fetch_add(read.gap_bytes, Ordering::AcqRel);
    }

    /// A read record stays charged at its stored size until the session
    /// takes it. A distance tile the decoder would refuse fails the record,
    /// its charge returned. False when the session is gone.
    fn deliver(&self, request: ReadRequest, outcome: ReadOutcome) -> bool {
        match outcome {
            ReadOutcome::Read(parts) => {
                let mut parts = parts.into_iter();
                let colour = parts.next().unwrap_or_default();
                let distance = parts.next().unwrap_or_default();
                let ledger = Arc::clone(&self.ledger);
                let held = HeldBytes::charged(ledger, (colour.len() + distance.len()) as u64);
                if !ReflectionProbeStreamSource::distance_tile_valid(&distance) {
                    drop(held);
                    let (probe, world) = crate::streaming::request::probe_of_read_key(request.key);
                    let error = PrlLoadError::SectionValidation {
                        section: StreamResource::ReflectionProbe.label(),
                        message: format!(
                            "probe {probe}'s {} distance tile holds a negative or non-finite \
                             value",
                            if world { "world" } else { "water" }
                        ),
                    };
                    return self.complete(
                        request,
                        ProbeReadResult::Failed(error),
                        HeldBytes::default(),
                    );
                }
                self.complete(request, ProbeReadResult::Read { colour, distance }, held)
            }
            ReadOutcome::Failed(error) => self.complete(
                request,
                ProbeReadResult::Failed(error),
                HeldBytes::default(),
            ),
            ReadOutcome::Cancelled => {
                self.complete(request, ProbeReadResult::Cancelled, HeldBytes::default())
            }
        }
    }
}
