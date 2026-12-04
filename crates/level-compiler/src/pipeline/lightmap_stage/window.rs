//! Byte-budgeted sliding window over (layer, light) lightmap partitions, consumed in item order.
//! See: context/lib/build_pipeline.md §Compiler pipeline (step 12, Fused walk, Working-set gate)

use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use rayon::ScopeFifo;

use crate::governor::Governor;
use crate::lightmap_layer::{ChartRecords, LightmapLayer};

/// How many partitions the window may hold: admitted in item order while
/// the admitted items' predicted costs fit `share`, and always one when none
/// is admitted, so an item larger than the share is admitted alone and a
/// share of zero admits singly.
#[derive(Debug, Clone, Copy)]
pub(super) struct WindowLimit {
    pub(super) share: u64,
    /// Also caps the admitted items at a count: the retired fixed window,
    /// which tests compare against.
    #[cfg(test)]
    pub(super) count: Option<usize>,
}

impl WindowLimit {
    /// Whether an item costing `cost` joins `admitted` items charging
    /// `charged`: always when none is admitted.
    fn admits(self, admitted: usize, charged: u64, cost: u64) -> bool {
        if admitted == 0 {
            return true;
        }
        #[cfg(test)]
        if self.count.is_some_and(|count| admitted >= count) {
            return false;
        }
        charged.saturating_add(cost) <= self.share
    }
}

/// Where an item's partition comes from. Every method runs on a Rayon worker.
pub(super) trait PartitionSource: Sync {
    /// `item`'s predicted cost, the same with or without a cache: what the
    /// window charges it from admission to consumption. Runs on whichever
    /// worker admits it, outside any permit.
    fn admission_cost(&self, item: usize) -> u64;
    /// Cache read for `item`, outside any permit. `Some` skips the chart bake.
    /// A hit may then take a permit for texel-step detection, which runs before
    /// the window marks the partition resident.
    fn load(&self, item: usize) -> Option<LightmapLayer>;
    /// Charts `item` bakes, in the order their texels are concatenated. Charts
    /// the source skips count as complete progress here.
    fn plan_charts(&self, item: usize) -> Vec<usize>;
    /// One governed (light, chart) work unit: enters the governor exactly once.
    fn bake_chart(&self, item: usize, chart: usize) -> ChartRecords;
    /// Assemble the planned charts' records, in plan order, into a partition
    /// and write it to the cache, outside any permit. Texel-step detection
    /// follows the cache write and takes a permit; on this path the window has
    /// already marked the partition resident.
    fn finish(&self, item: usize, charts: Vec<(usize, ChartRecords)>) -> LightmapLayer;
}

/// Test instrumentation: holds and observers at the window's orderings.
#[cfg(test)]
#[derive(Clone, Default)]
pub(crate) struct WindowProbe {
    resident: Arc<AtomicUsize>,
    max_resident: Arc<AtomicUsize>,
    consumed: Arc<Mutex<Vec<usize>>>,
    /// Admissions, ready partitions and consumptions, in the order the
    /// window saw them.
    events: Arc<Mutex<Vec<WindowEvent>>>,
    /// Called with the item index when its partition becomes resident.
    on_ready: Option<Arc<dyn Fn(usize) + Send + Sync>>,
}

/// One ordering the window probe saw.
#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WindowEvent {
    /// `item` was admitted at `cost`, beside `admitted` items admitted and
    /// not yet consumed.
    Admitted {
        item: usize,
        cost: u64,
        admitted: usize,
    },
    /// `item`'s partition, holding `bytes` of records, joined the ready set.
    Ready { item: usize, bytes: u64 },
    /// `item` was consumed; its partition is no longer resident.
    Consumed { item: usize },
}

#[cfg(test)]
impl WindowProbe {
    pub(crate) fn with_on_ready(on_ready: impl Fn(usize) + Send + Sync + 'static) -> Self {
        Self {
            on_ready: Some(Arc::new(on_ready)),
            ..Self::default()
        }
    }

    /// Most partitions held at once between assembly (or load) and consumption.
    pub(crate) fn max_resident(&self) -> usize {
        self.max_resident.load(Ordering::SeqCst)
    }

    /// Item indices in the order the consumer received them.
    pub(crate) fn consumed(&self) -> Vec<usize> {
        self.consumed
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    /// Every admission, ready partition and consumption, in order.
    pub(crate) fn events(&self) -> Vec<WindowEvent> {
        self.events
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    fn push(&self, event: WindowEvent) {
        self.events
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .push(event);
    }
}

struct InFlight {
    slots: Mutex<Vec<Option<(usize, ChartRecords)>>>,
    remaining: AtomicUsize,
}

struct Consumer<F> {
    consume: F,
    next_admit: usize,
    /// Each admitted, unconsumed item's charge, oldest first: the items
    /// `next_consume..next_admit`.
    admitted: VecDeque<u64>,
    charged: u64,
    /// The cost of `next_admit`, computed once while it waits.
    pending_cost: Option<u64>,
    /// Most items admitted at once, and most bytes charged at once.
    most_admitted: usize,
    most_charged: u64,
}

struct Window<'w, S, F> {
    source: &'w S,
    governor: &'w Governor,
    item_count: usize,
    limit: WindowLimit,
    ready: Mutex<BTreeMap<usize, LightmapLayer>>,
    /// Record bytes of the partitions ready and not yet consumed, and their
    /// peak: what the window observed resident, for the stage's log.
    resident_bytes: AtomicU64,
    most_resident_bytes: AtomicU64,
    next_consume: AtomicUsize,
    consumer: Mutex<Consumer<F>>,
    #[cfg(test)]
    probe: Option<WindowProbe>,
}

/// A partition's record bytes, as allocated.
fn record_bytes(partition: &LightmapLayer) -> u64 {
    (partition.texels.capacity() * std::mem::size_of::<crate::lightmap_layer::LayerTexel>()) as u64
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Produce one partition per item and hand each to `consume` in item order,
/// admitting items in that order while their predicted costs fit `limit`'s
/// share (one at a time past it), and releasing each item's charge once it
/// is consumed.
///
/// `consume` folds in strictly ascending item order, so output bytes do not
/// depend on worker timing. Any worker that finishes an item publishes it to the
/// ready set and `try_lock`s the consumer; the holder drains the consecutively
/// ready items, then admits new ones. A worker that loses `try_lock` leaves, and
/// the holder re-checks the ready set after unlocking, so no partition is
/// stranded. Chart tasks hold governor permits, and so may `consume`, which
/// must never wait on a chart task; cache get/put hold none.
pub(super) fn consume_in_order<S, F>(
    source: &S,
    governor: &Governor,
    item_count: usize,
    limit: WindowLimit,
    consume: F,
    #[cfg(test)] probe: Option<WindowProbe>,
) where
    S: PartitionSource,
    F: FnMut(usize, LightmapLayer) + Send,
{
    #[cfg(test)]
    assert!(
        limit.count != Some(0),
        "lightmap partition window must be at least one"
    );
    if item_count == 0 {
        return;
    }
    let state = Window {
        source,
        governor,
        item_count,
        limit,
        ready: Mutex::new(BTreeMap::new()),
        next_consume: AtomicUsize::new(0),
        resident_bytes: AtomicU64::new(0),
        most_resident_bytes: AtomicU64::new(0),
        consumer: Mutex::new(Consumer {
            consume,
            next_admit: 0,
            admitted: VecDeque::new(),
            charged: 0,
            pending_cost: None,
            most_admitted: 0,
            most_charged: 0,
        }),
        #[cfg(test)]
        probe,
    };
    // No task runs yet, so the first admissions spawn after the lock drops.
    let first = state.admit(&mut lock(&state.consumer));
    rayon::scope_fifo(|scope| {
        for item in first {
            let state = &state;
            scope.spawn_fifo(move |scope| state.start(scope, item));
        }
    });
    debug_assert_eq!(state.next_consume.load(Ordering::SeqCst), item_count);
    let consumer = lock(&state.consumer);
    log::info!(
        "[Compiler] lightmap partition window: {item_count} partition(s), at most {} admitted at once charging {} bytes of a {}-byte share; resident partitions peaked at {} record bytes",
        consumer.most_admitted,
        consumer.most_charged,
        limit.share,
        state.most_resident_bytes.load(Ordering::Relaxed),
    );
}

impl<'w, S, F> Window<'w, S, F>
where
    S: PartitionSource,
    F: FnMut(usize, LightmapLayer) + Send,
{
    fn start<'s>(&'s self, scope: &ScopeFifo<'s>, item: usize) {
        // Before `load`, which reports a hit as complete progress: a paused bake
        // must not count hits. Holds no permit, so the cache get stays outside one.
        self.governor.checkpoint();
        if let Some(partition) = self.source.load(item) {
            self.ready(scope, item, partition);
            return;
        }
        let charts = self.source.plan_charts(item);
        if charts.is_empty() {
            // Still finished (and cached) so the next build hits this partition.
            let partition = self.source.finish(item, Vec::new());
            self.ready(scope, item, partition);
            return;
        }
        let in_flight = Arc::new(InFlight {
            slots: Mutex::new(vec![None; charts.len()]),
            remaining: AtomicUsize::new(charts.len()),
        });
        for (ordinal, chart) in charts.into_iter().enumerate() {
            let in_flight = Arc::clone(&in_flight);
            scope.spawn_fifo(move |scope| {
                let records = self.source.bake_chart(item, chart);
                lock(&in_flight.slots)[ordinal] = Some((chart, records));
                if in_flight.remaining.fetch_sub(1, Ordering::AcqRel) == 1 {
                    let slots = std::mem::take(&mut *lock(&in_flight.slots));
                    let charts: Vec<(usize, ChartRecords)> = slots
                        .into_iter()
                        .map(|slot| slot.expect("every chart slot is filled"))
                        .collect();
                    self.mark_resident(item);
                    let partition = self.source.finish(item, charts);
                    self.ready_marked(scope, item, partition);
                }
            });
        }
    }

    fn ready<'s>(&'s self, scope: &ScopeFifo<'s>, item: usize, partition: LightmapLayer) {
        self.mark_resident(item);
        self.ready_marked(scope, item, partition);
    }

    fn ready_marked<'s>(&'s self, scope: &ScopeFifo<'s>, item: usize, partition: LightmapLayer) {
        let bytes = record_bytes(&partition);
        let resident = self.resident_bytes.fetch_add(bytes, Ordering::Relaxed) + bytes;
        self.most_resident_bytes
            .fetch_max(resident, Ordering::Relaxed);
        #[cfg(test)]
        if let Some(probe) = &self.probe {
            probe.push(WindowEvent::Ready { item, bytes });
        }
        lock(&self.ready).insert(item, partition);
        loop {
            let Ok(mut consumer) = self.consumer.try_lock() else {
                // The holder re-checks the ready set after it unlocks.
                return;
            };
            self.drain(scope, &mut consumer);
            drop(consumer);
            let next = self.next_consume.load(Ordering::SeqCst);
            if !lock(&self.ready).contains_key(&next) {
                return;
            }
        }
    }

    fn drain<'s>(&'s self, scope: &ScopeFifo<'s>, consumer: &mut Consumer<F>) {
        loop {
            let next = self.next_consume.load(Ordering::SeqCst);
            let Some(partition) = lock(&self.ready).remove(&next) else {
                return;
            };
            self.governor.checkpoint();
            let bytes = record_bytes(&partition);
            (consumer.consume)(next, partition);
            self.resident_bytes.fetch_sub(bytes, Ordering::Relaxed);
            self.release_resident(next);
            let released = consumer
                .admitted
                .pop_front()
                .expect("a consumed item was admitted");
            consumer.charged = consumer.charged.saturating_sub(released);
            self.next_consume.store(next + 1, Ordering::SeqCst);
            for admitted in self.admit(consumer) {
                scope.spawn_fifo(move |scope| self.start(scope, admitted));
            }
        }
    }

    /// Admit items in order while the limit takes them, charging each its
    /// predicted cost; the caller spawns them. The next item never waits
    /// behind a later one.
    fn admit(&self, consumer: &mut Consumer<F>) -> std::ops::Range<usize> {
        let first = consumer.next_admit;
        while consumer.next_admit < self.item_count {
            let item = consumer.next_admit;
            let cost = *consumer
                .pending_cost
                .get_or_insert_with(|| self.source.admission_cost(item));
            if !self
                .limit
                .admits(consumer.admitted.len(), consumer.charged, cost)
            {
                break;
            }
            #[cfg(test)]
            if let Some(probe) = &self.probe {
                probe.push(WindowEvent::Admitted {
                    item,
                    cost,
                    admitted: consumer.admitted.len(),
                });
            }
            consumer.pending_cost = None;
            consumer.admitted.push_back(cost);
            consumer.charged = consumer.charged.saturating_add(cost);
            consumer.next_admit += 1;
            consumer.most_admitted = consumer.most_admitted.max(consumer.admitted.len());
            consumer.most_charged = consumer.most_charged.max(consumer.charged);
        }
        first..consumer.next_admit
    }

    #[cfg_attr(not(test), allow(unused_variables))]
    fn mark_resident(&self, item: usize) {
        #[cfg(test)]
        if let Some(probe) = &self.probe {
            let now = probe.resident.fetch_add(1, Ordering::SeqCst) + 1;
            probe.max_resident.fetch_max(now, Ordering::SeqCst);
            if let Some(on_ready) = &probe.on_ready {
                on_ready(item);
            }
        }
    }

    #[cfg_attr(not(test), allow(unused_variables))]
    fn release_resident(&self, item: usize) {
        #[cfg(test)]
        if let Some(probe) = &self.probe {
            probe.resident.fetch_sub(1, Ordering::SeqCst);
            lock(&probe.consumed).push(item);
            probe.push(WindowEvent::Consumed { item });
        }
    }
}
