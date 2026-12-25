// Test-only record of a growth's layer writes and of every generation the upload thread created or dropped, and a hold that parks a creation job.
// See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool)

use postretro_render_cpu::lightmap_pool::{GrowthSlice, PoolKind};

use super::growth::SizeChange;

/// Every layer write a growth took and every generation the upload thread
/// created or dropped, for the tests of AC 45 and 46.
#[derive(Debug, Default)]
pub(super) struct GrowthLedger {
    pub(super) growths: std::collections::BTreeMap<u64, GrowthWrites>,
    pub(super) events: Vec<(PoolKind, GenerationEvent)>,
}

#[derive(Debug, Clone)]
pub(super) struct GrowthWrites {
    pub(super) kind: PoolKind,
    pub(super) change: SizeChange,
    /// Layers zeroed on the upload thread, and copied by slices, in order.
    pub(super) zeroed: Vec<u32>,
    pub(super) copied: Vec<u32>,
    /// The slices' layer counts, in order.
    pub(super) slices: Vec<u32>,
    pub(super) swapped: bool,
    /// Every zeroing ran on the upload thread.
    pub(super) zeroed_off_frame_thread: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum GenerationEvent {
    Created { on_upload_thread: bool },
    Dropped { on_upload_thread: bool },
}

pub(super) use crate::render::growth_lane::CreationHold;

fn on_upload_thread() -> bool {
    std::thread::current().name() == Some("render-upload")
}

impl GrowthLedger {
    pub(super) fn created(&mut self, kind: PoolKind) {
        let on_upload_thread = on_upload_thread();
        self.events
            .push((kind, GenerationEvent::Created { on_upload_thread }));
    }

    pub(super) fn dropped(&mut self, kind: PoolKind) {
        let on_upload_thread = on_upload_thread();
        self.events
            .push((kind, GenerationEvent::Dropped { on_upload_thread }));
    }

    fn entry(&mut self, id: u64, kind: PoolKind, change: SizeChange) -> &mut GrowthWrites {
        self.growths.entry(id).or_insert_with(|| GrowthWrites {
            kind,
            change,
            zeroed: Vec::new(),
            copied: Vec::new(),
            slices: Vec::new(),
            swapped: false,
            zeroed_off_frame_thread: true,
        })
    }

    pub(super) fn zeroed(
        &mut self,
        id: u64,
        kind: PoolKind,
        change: SizeChange,
        first: u32,
        count: u32,
    ) {
        let on_upload_thread = on_upload_thread();
        let writes = self.entry(id, kind, change);
        writes.zeroed.extend(first..first + count);
        writes.zeroed_off_frame_thread &= on_upload_thread;
    }

    pub(super) fn copied(&mut self, id: u64, slice: GrowthSlice) {
        let kind = self
            .growths
            .get(&id)
            .map(|writes| writes.kind)
            .expect("a generation is zeroed before any slice copies into it");
        let writes = self.entry(id, kind, SizeChange::Grow(slice.growth));
        writes.copied.extend(slice.first..slice.first + slice.count);
        writes.slices.push(slice.count);
        writes.swapped |= slice.swap;
    }

    /// Generations of `kind` alive after each event, the first included:
    /// never more than two.
    pub(super) fn alive_after_each(&self, kind: PoolKind) -> Vec<u32> {
        let mut alive = 1;
        self.events
            .iter()
            .filter(|(of, _)| *of == kind)
            .map(|(_, event)| {
                match event {
                    GenerationEvent::Created { .. } => alive += 1,
                    GenerationEvent::Dropped { .. } => alive -= 1,
                }
                alive
            })
            .collect()
    }
}
