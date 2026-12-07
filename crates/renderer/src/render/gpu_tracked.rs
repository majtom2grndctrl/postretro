// Tracked GPU handles: a wgpu resource plus the memory-ledger entry that stands for it.
// See: context/lib/rendering_pipeline.md §12 (Memory Accounting)

use std::hash::{Hash, Hasher};
use std::ops::Deref;
use std::sync::Arc;

use postretro_memory::{Claim, LedgerEntry, Lifetime};

/// A `wgpu` resource made through [`super::gpu_create::GpuCreate`], holding
/// its ledger entry. It derefs to the resource, so `&tracked` passes where
/// `&wgpu::Buffer` (or texture, or query set) is expected. Clones share one
/// entry; when the last clone drops, the row moves to pending-free and leaves
/// the ledger once the GPU work submitted before the drop completes.
///
/// There is deliberately no accessor that hands out the inner handle by
/// value. A `wgpu` handle cloned through the deref would outlive the entry,
/// and its bytes would vanish from the ledger while still resident: store the
/// tracked handle instead. The one sanctioned plain clone is a staged upload
/// copy's target, which lives only until its batch submits
/// (`uploads::staged_uploads`).
#[derive(Clone, Debug)]
pub(crate) struct Tracked<R> {
    resource: R,
    // Held for its drop: the last clone's drop releases the row.
    _entry: Arc<LedgerEntry>,
}

pub(crate) type GpuBuffer = Tracked<wgpu::Buffer>;
pub(crate) type GpuTexture = Tracked<wgpu::Texture>;
pub(crate) type GpuQuerySet = Tracked<wgpu::QuerySet>;

impl<R> Tracked<R> {
    pub(super) fn new(resource: R, entry: LedgerEntry) -> Self {
        Self {
            resource,
            _entry: Arc::new(entry),
        }
    }

    /// The family and lifetime the resource's row reads in.
    pub(crate) fn claim(&self) -> Claim {
        self._entry.claim()
    }

    /// Moves the resource's live row to `lifetime`, keeping its family: a
    /// pool generation that stops serving reads `retiring` until it drops.
    pub(crate) fn set_lifetime(&self, lifetime: Lifetime) {
        self._entry.set_lifetime(lifetime);
    }
}

impl<R> Deref for Tracked<R> {
    type Target = R;

    fn deref(&self) -> &R {
        &self.resource
    }
}

impl<R> AsRef<R> for Tracked<R> {
    fn as_ref(&self) -> &R {
        &self.resource
    }
}

// Identity follows the wgpu handle, which compares by identity: two clones
// of one tracked handle are equal, as two clones of a wgpu handle are.
impl<R: PartialEq> PartialEq for Tracked<R> {
    fn eq(&self, other: &Self) -> bool {
        self.resource == other.resource
    }
}

impl<R: Eq> Eq for Tracked<R> {}

impl<R: Hash> Hash for Tracked<R> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.resource.hash(state);
    }
}
