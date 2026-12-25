//! Resource-neutral read request: resource, key, class, identity, and ranges.
//! See: context/lib/rendering_pipeline.md §4 (one issuer, one budget)

use std::ops::Range;

use super::drain_budget::DrainClass;

/// A streamed resource that shares the one read issuer and drain budget.
/// Declaration order is the drain tie-break at equal class: SH, then
/// lightmap blocks, then reflection probes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum StreamResource {
    /// One id-50 cluster chunk. Key: cluster id.
    Sh,
    /// One lightmap cell block with its shadowmask block, installed as a
    /// pair. Key: block id.
    LightmapBlock,
    /// One reflection probe's whole record in one class pool: its colour
    /// chain and distance tile. Key: [`probe_read_key`] of the probe and its
    /// class, so a probe binding water and world faces reads, ranks and
    /// installs each class's record apart.
    ReflectionProbe,
}

impl StreamResource {
    pub(crate) const COUNT: usize = 3;

    /// Every resource, in declaration order: `ALL[r.index()] == r`.
    pub(crate) const ALL: [Self; Self::COUNT] =
        [Self::Sh, Self::LightmapBlock, Self::ReflectionProbe];

    pub(crate) const fn index(self) -> usize {
        match self {
            Self::Sh => 0,
            Self::LightmapBlock => 1,
            Self::ReflectionProbe => 2,
        }
    }

    /// Error-section label, matching the resource's log tag.
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Sh => "SH streaming",
            Self::LightmapBlock => "lightmap streaming",
            Self::ReflectionProbe => "probe streaming",
        }
    }
}

/// One value per streamed resource, indexed by [`StreamResource`]: what the
/// level-scope seams (settle answers, settle-set sizes, drain admissions)
/// hold per resource, so a resource joins by its variant alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub(crate) struct PerResource<T>(pub(crate) [T; StreamResource::COUNT]);

impl<T> PerResource<T> {
    /// Each resource's value from `value`.
    pub(crate) fn from_fn(mut value: impl FnMut(StreamResource) -> T) -> Self {
        Self(StreamResource::ALL.map(&mut value))
    }

    /// `(resource, value)` in declaration order.
    pub(crate) fn iter(&self) -> impl Iterator<Item = (StreamResource, &T)> {
        StreamResource::ALL.into_iter().zip(self.0.iter())
    }
}

impl<T> std::ops::Index<StreamResource> for PerResource<T> {
    type Output = T;
    fn index(&self, resource: StreamResource) -> &T {
        &self.0[resource.index()]
    }
}

impl<T> std::ops::IndexMut<StreamResource> for PerResource<T> {
    fn index_mut(&mut self, resource: StreamResource) -> &mut T {
        &mut self.0[resource.index()]
    }
}

/// A reflection-probe read's key: the level probe id and its class, so each
/// class's record is its own item. Water is even, world odd.
pub(crate) const fn probe_read_key(probe: u32, world: bool) -> u32 {
    probe * 2 + world as u32
}

/// The probe and whether it is the world class, from [`probe_read_key`].
pub(crate) const fn probe_of_read_key(key: u32) -> (u32, bool) {
    (key / 2, key % 2 == 1)
}

/// Mandatory work of every resource is read and drained before optional
/// work of any. Declaration order is that precedence.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum ReadTier {
    Mandatory,
    Optional,
}

/// Ranges one request may carry. A lightmap pair reads id 22's irradiance
/// plus direction blob and id 42's two shadowmask groups: two ranges. A
/// probe record reads its colour chain and its distance tile: two ranges.
pub(crate) const MAX_READ_RANGES: usize = 2;

/// A request's absolute PRL file ranges, in the order its bytes are handed
/// back. Inline, so a request is `Copy` and submitting one never allocates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ReadRanges {
    spans: [(u64, u64); MAX_READ_RANGES],
    len: u8,
}

impl ReadRanges {
    /// One range. An empty range needs no read; it is handed back as an
    /// empty buffer.
    pub(crate) fn one(range: Range<u64>) -> Self {
        debug_assert!(range.start <= range.end, "reversed read range");
        Self {
            spans: [(range.start, range.end), (0, 0)],
            len: 1,
        }
    }

    /// Two ranges read as one unit: the request completes once, after both.
    pub(crate) fn pair(first: Range<u64>, second: Range<u64>) -> Self {
        debug_assert!(first.start <= first.end && second.start <= second.end);
        Self {
            spans: [(first.start, first.end), (second.start, second.end)],
            len: 2,
        }
    }

    pub(crate) fn len(&self) -> usize {
        usize::from(self.len)
    }

    pub(crate) fn get(&self, index: usize) -> Range<u64> {
        let (start, end) = self.spans[..self.len()][index];
        start..end
    }
}

/// Which level generation and content a request was issued against. A
/// completion whose identity no longer matches its resource is stale.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ReadIdentity {
    pub(crate) generation: u64,
    /// The level's content tag.
    pub(crate) content_tag: [u8; 32],
    /// The item's own content hash: an SH chunk hash, or zero for a resource
    /// whose items carry none.
    pub(crate) item_hash: [u8; 32],
}

/// One resource item for the shared issuer to read.
///
/// Invariants the issuer keeps for every request, whatever its resource:
/// - Mandatory requests of every resource are read before optional requests
///   of any; within a tier, the running load's before those of a load beside
///   it; within a load's tier, ranges are read in ascending file offset. A
///   request's tier is its key's live class (`ReadRoute::live_class`), or its
///   own class while its key has none, so a pending request whose key turns
///   mandatory is read in the mandatory tier with no second submission.
/// - Ranges of one route coalesce into one physical read under
///   `COALESCE_MAX_SPAN_BYTES`: SH ranges across gaps up to
///   `COALESCE_MAX_GAP_BYTES`, lightmap blocks and probe tiles only when
///   byte-contiguous. A
///   read never spans two resources or two loads, so each route's reader
///   validates its own spans.
/// - New submissions are taken after every physical read, so fresh mandatory
///   work preempts queued optional work.
/// - A request whose key its resource no longer targets is cancelled before
///   its next read, whole: bytes already read for it are dropped.
/// - A request completes exactly once, after all its ranges are read, or
///   is cancelled or failed whole; one whose route stopped never completes.
/// - A submission identical to a request still pending on the same route
///   (same key and identity) is absorbed: no second read, no second
///   completion. A submission the issuer has already completed is read
///   again.
///
/// Every submission is a read that holds one of its resource's permits until
/// the frame admits its completion, so a resource never has more requests in
/// the issuer's queue than it has permits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ReadRequest {
    pub(crate) resource: StreamResource,
    /// Resource-local key: SH cluster id, lightmap block id, or a probe's
    /// [`probe_read_key`].
    pub(crate) key: u32,
    /// The item's class at submission, or the most urgent class among
    /// identical submissions absorbed while it was pending.
    pub(crate) class: DrainClass,
    pub(crate) identity: ReadIdentity,
    pub(crate) ranges: ReadRanges,
}

impl ReadRequest {
    /// True when `other` names the same item: resource, key, and identity.
    pub(crate) fn same_item(&self, other: &Self) -> bool {
        self.resource == other.resource && self.key == other.key && self.identity == other.identity
    }
}
