//! Test-only record of every SH generation the upload thread created,
//! zeroed and dropped, and a hold that parks a creation job.
//! See: context/lib/rendering_pipeline.md §4 (Bounded SH pool)

use super::super::gpu::ZeroItem;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::render::sh_streaming) enum GenerationEvent {
    Created {
        id: u64,
        bytes: u64,
        on_upload_thread: bool,
    },
    /// One zeroing job: its bytes and items.
    Zeroed {
        id: u64,
        bytes: u64,
        items: usize,
        on_upload_thread: bool,
    },
    Arrived {
        id: u64,
    },
    /// A cancelled or failed creation dropped what it built.
    Dropped {
        id: u64,
        on_upload_thread: bool,
    },
    /// Something handed to the lane to drop: a generation, or retired
    /// backings.
    Retired {
        on_upload_thread: bool,
    },
}

#[derive(Debug, Default)]
pub(in crate::render::sh_streaming) struct GenerationLedger {
    pub(in crate::render::sh_streaming) events: Vec<GenerationEvent>,
}

fn on_upload_thread() -> bool {
    std::thread::current().name() == Some("render-upload")
}

impl GenerationLedger {
    pub(super) fn created(&mut self, id: u64, bytes: u64) {
        self.events.push(GenerationEvent::Created {
            id,
            bytes,
            on_upload_thread: on_upload_thread(),
        });
    }

    pub(super) fn zeroed(&mut self, id: u64, items: &[ZeroItem]) {
        self.events.push(GenerationEvent::Zeroed {
            id,
            bytes: items.iter().map(ZeroItem::bytes).sum(),
            items: items.len(),
            on_upload_thread: on_upload_thread(),
        });
    }

    pub(super) fn arrived(&mut self, id: u64) {
        self.events.push(GenerationEvent::Arrived { id });
    }

    pub(super) fn dropped(&mut self, id: u64) {
        self.events.push(GenerationEvent::Dropped {
            id,
            on_upload_thread: on_upload_thread(),
        });
    }

    pub(super) fn retired(&mut self) {
        self.events.push(GenerationEvent::Retired {
            on_upload_thread: on_upload_thread(),
        });
    }
}

pub(in crate::render::sh_streaming) use crate::render::growth_lane::CreationHold;
