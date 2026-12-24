//! Two or more scripted loads over one real issuer and decode pool: held
//! reads and decodes, faults, one shared journal, a ledger per load.
//! See: context/lib/testing_guide.md

use std::ops::Range;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use postretro_level_loader::PrlLoadError;

use super::decode_pool::{DecodeJob, DecodeQueue, DecodeRank};
use super::drain_budget::DrainClass;
use super::issuer::ReadRouteHandle;
use super::issuer_busy::IssuerBusyLog;
use super::load::{LoadRank, StreamLoad};
use super::read_gate_test_fixture::ReadGate;
use super::read_route::{ReadOutcome, ReadRecord, ReadRoute, RouteKey};
use super::request::{ReadIdentity, ReadRanges, ReadRequest, StreamResource};
use super::stream_io::StreamIo;
use super::target_set::TargetSet;

const KEYS: u32 = 64;
pub(crate) const LEN: u64 = 64;

/// What happened, in one order across every load and thread. Items are named
/// `<load>.<resource><key>`, as `A.s3`.
#[derive(Default)]
pub(crate) struct Journal(Mutex<Vec<(&'static str, String)>>);

impl Journal {
    fn push(&self, what: &'static str, who: String) {
        self.0.lock().unwrap().push((what, who));
    }

    pub(crate) fn all(&self, what: &str) -> Vec<String> {
        let events = self.0.lock().unwrap();
        let of_kind = events.iter().filter(|(event, _)| *event == what);
        of_kind.map(|(_, who)| who.clone()).collect()
    }

    /// `load`'s events of one kind.
    pub(crate) fn of(&self, load: &str, what: &str) -> Vec<String> {
        let mut all = self.all(what);
        all.retain(|who| who.starts_with(load));
        all
    }
}

pub(crate) fn wait_until(what: &str, done: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::yield_now();
    }
}

/// Which route method misbehaves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Fault {
    ReceiverGone,
    PanicOnTargets,
    PanicOnClass,
    PanicOnCharge,
    PanicOnRead,
    PanicOnRecord,
    PanicOnDeliver,
}

/// The file a load's routes read through: records the thread that drops it
/// last.
struct Source {
    load: &'static str,
    journal: Arc<Journal>,
}

impl Drop for Source {
    fn drop(&mut self) {
        let thread = std::thread::current();
        let name = thread.name().unwrap_or("unnamed");
        self.journal
            .push("source dropped", format!("{}.{name}", self.load));
    }
}

/// One load: its key, its gates, and the bytes charged to its ledger.
pub(crate) struct Load {
    name: &'static str,
    pub(crate) load: Arc<StreamLoad>,
    /// Reads starting at a held item's offset block.
    pub(crate) reads: Arc<ReadGate>,
    /// Decodes of a held key block.
    pub(crate) decodes: Arc<ReadGate>,
    pub(crate) charged: Arc<AtomicI64>,
    journal: Arc<Journal>,
    source: Mutex<Option<Arc<Source>>>,
}

/// The offset of `key`'s item: the same in every load. SH's items are 1 MiB
/// apart, so none coalesce; the other resources' lie between them.
pub(crate) fn offset(resource: StreamResource, key: u32) -> u64 {
    (u64::from(key) << 20) + ((resource.index() as u64) << 18)
}

fn letter(resource: StreamResource) -> char {
    match resource {
        StreamResource::Sh => 's',
        StreamResource::LightmapBlock => 'b',
        StreamResource::ReflectionProbe => 'p',
    }
}

impl Load {
    pub(crate) fn new(name: &'static str, rank: LoadRank, journal: &Arc<Journal>) -> Self {
        Self::timed(name, rank, journal, None)
    }

    pub(crate) fn timed(
        name: &'static str,
        rank: LoadRank,
        journal: &Arc<Journal>,
        busy: Option<Arc<IssuerBusyLog>>,
    ) -> Self {
        Self {
            name,
            load: StreamLoad::new(rank, busy),
            reads: Arc::default(),
            decodes: Arc::default(),
            charged: Arc::default(),
            journal: Arc::clone(journal),
            source: Mutex::new(Some(Arc::new(Source {
                load: name,
                journal: Arc::clone(journal),
            }))),
        }
    }

    /// Opens `resource`'s route: SH and lightmap reads decode, probe reads
    /// deliver at once, as in production.
    pub(crate) fn open(&self, io: &mut StreamIo, resource: StreamResource) -> Resource {
        self.open_with(io, resource, None)
    }

    pub(crate) fn open_with(
        &self,
        io: &mut StreamIo,
        resource: StreamResource,
        fault: Option<Fault>,
    ) -> Resource {
        let targets = Arc::new(TargetSet::new(KEYS));
        let handle = io
            .open_route(&self.load, resource, KEYS as usize, |decode| {
                Box::new(ScriptRoute {
                    item: Item {
                        load: self.name,
                        resource,
                        journal: Arc::clone(&self.journal),
                        charged: Arc::clone(&self.charged),
                        targets: Arc::clone(&targets),
                    },
                    reads: Arc::clone(&self.reads),
                    decodes: Arc::clone(&self.decodes),
                    source: self.source.lock().unwrap().clone().expect("a live load"),
                    decode: (resource != StreamResource::ReflectionProbe).then_some(decode),
                    fault,
                    stopped_delivering: AtomicBool::new(false),
                })
            })
            .unwrap();
        Resource {
            resource,
            targets,
            handle,
        }
    }

    /// Drops the load's own handle on its source, as a session does before
    /// it drops its routes.
    pub(crate) fn drop_source(&self) {
        self.source.lock().unwrap().take();
    }

    pub(crate) fn charged(&self) -> i64 {
        self.charged.load(Ordering::SeqCst)
    }
}

/// Opens every hold, so a failed assertion cannot hang the join.
impl Drop for Load {
    fn drop(&mut self) {
        self.reads.release_all();
        self.decodes.release_all();
    }
}

/// The frame side of one resource of one load. Dropping it retires the route.
pub(crate) struct Resource {
    resource: StreamResource,
    pub(crate) targets: Arc<TargetSet>,
    pub(crate) handle: ReadRouteHandle,
}

impl Resource {
    pub(crate) fn request(&self, key: u32, class: DrainClass) -> ReadRequest {
        let start = offset(self.resource, key);
        ReadRequest {
            resource: self.resource,
            key,
            class,
            identity: ReadIdentity {
                generation: 1,
                content_tag: [1; 32],
                item_hash: [0; 32],
            },
            ranges: ReadRanges::one(start..start + LEN),
        }
    }

    pub(crate) fn submit(&self, key: u32, class: DrainClass) {
        self.targets.set(key, Some(class));
        self.handle.submit(self.request(key, class)).unwrap();
    }
}

#[derive(Clone)]
struct Item {
    load: &'static str,
    resource: StreamResource,
    journal: Arc<Journal>,
    charged: Arc<AtomicI64>,
    targets: Arc<TargetSet>,
}

impl Item {
    fn log(&self, what: &'static str, key: u32) {
        let who = format!("{}.{}{key}", self.load, letter(self.resource));
        self.journal.push(what, who);
    }

    fn charge(&self, bytes: i64) {
        self.charged.fetch_add(bytes, Ordering::SeqCst);
    }
}

struct ScriptRoute {
    item: Item,
    reads: Arc<ReadGate>,
    decodes: Arc<ReadGate>,
    source: Arc<Source>,
    decode: Option<DecodeQueue>,
    fault: Option<Fault>,
    stopped_delivering: AtomicBool,
}

impl ScriptRoute {
    fn may_panic(&self, fault: Fault) {
        assert!(self.fault != Some(fault), "scripted {fault:?}");
    }
}

impl ReadRoute for ScriptRoute {
    fn is_targeted(&self, key: u32) -> bool {
        self.may_panic(Fault::PanicOnTargets);
        self.item.targets.contains(key)
    }

    fn read_span(&self, span: Range<u64>) -> Result<Vec<u8>, PrlLoadError> {
        self.may_panic(Fault::PanicOnRead);
        debug_assert_eq!(self.source.load, self.item.load);
        let key = (span.start >> 20) as u32;
        assert_eq!(span.start, offset(self.item.resource, key));
        self.item.log("read", key);
        self.reads.wait_while_held(span.start);
        Ok(vec![7; (span.end - span.start) as usize])
    }

    fn charge_read_bytes(&self, bytes: u64) {
        self.may_panic(Fault::PanicOnCharge);
        self.item.charge(bytes as i64);
    }

    fn release_read_bytes(&self, bytes: u64) {
        self.item.charge(-(bytes as i64));
    }

    fn record_read(&self, _: &ReadRecord<'_>) {
        self.may_panic(Fault::PanicOnRecord);
    }

    fn deliver(&self, request: ReadRequest, outcome: ReadOutcome) -> bool {
        let ReadOutcome::Read(parts) = outcome else {
            self.item.log("cancelled", request.key);
            return true;
        };
        let bytes: i64 = parts.into_iter().map(|part| part.len() as i64).sum();
        if self.fault == Some(Fault::ReceiverGone) {
            assert!(
                !self.stopped_delivering.swap(true, Ordering::SeqCst),
                "delivered to a gone receiver twice"
            );
            self.item.charge(-bytes);
            return false;
        }
        if self.fault == Some(Fault::PanicOnDeliver) {
            self.item.charge(-bytes);
        }
        self.may_panic(Fault::PanicOnDeliver);
        let Some(decode) = &self.decode else {
            self.item.log("delivered", request.key);
            self.item.charge(-bytes);
            return true;
        };
        let key = request.key;
        let delivered = decode.submit(Box::new(ScriptDecode {
            item: self.item.clone(),
            request,
            held: bytes,
            gate: Arc::clone(&self.decodes),
        }));
        self.item.log("queued", key);
        delivered
    }

    fn live_class(&self, key: u32) -> Option<DrainClass> {
        self.may_panic(Fault::PanicOnClass);
        self.item.targets.class(key)
    }

    fn retired(&self) {
        if let Some(decode) = &self.decode {
            decode.discard_queued();
        }
    }
}

struct ScriptDecode {
    item: Item,
    request: ReadRequest,
    held: i64,
    gate: Arc<ReadGate>,
}

impl ScriptDecode {
    fn end(&mut self, what: &'static str) {
        self.item.charge(-std::mem::take(&mut self.held));
        self.item.log(what, self.request.key);
    }
}

impl DecodeJob for ScriptDecode {
    fn rank(&self) -> DecodeRank {
        let Item {
            targets, resource, ..
        } = &self.item;
        DecodeRank::live(targets, self.request.key, self.request.class, *resource)
    }

    fn run(&mut self, route: &RouteKey, _: Duration) {
        if route.is_stopped() {
            return self.end("discarded");
        }
        if !self.item.targets.contains(self.request.key) {
            return self.end("departed");
        }
        self.item.log("decode", self.request.key);
        self.gate.wait_while_held(u64::from(self.request.key));
        self.end(if route.is_stopped() {
            "released"
        } else {
            "delivered"
        });
    }

    fn discard(mut self: Box<Self>) {
        self.end("discarded");
    }

    fn panicked(self: Box<Self>, _: &RouteKey) {
        unreachable!("no scripted decode panics");
    }
}
