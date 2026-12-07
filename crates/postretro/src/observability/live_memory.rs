// Observe-live's live-only `memory` section: one memory snapshot read on request, or why none
// was read. Batch documents never carry it.
// See: context/lib/networking.md §Not netcode: the live introspection channel ·
// context/lib/rendering_pipeline.md §12 (Memory Accounting)

// A batch-only build carries the field type in `OutputDocument` and never fills it.
#![cfg_attr(not(feature = "observe-live"), allow(dead_code))]

use postretro_memory::MemorySnapshot;
use serde::{Deserialize, Serialize};

/// Whether the section holds a snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum LiveMemoryAvailability {
    /// The dump spec left `memory` unset, so nothing was read.
    NotRequested,
    Available,
    /// Requested, but there was no device to read.
    Unavailable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum LiveMemoryReason {
    DumpMemoryUnset,
    NoRenderer,
}

/// Whether a level was installed when the snapshot was read. Without one the
/// snapshot holds the device's own rows and any rows still waiting on GPU
/// work, and no pools.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum LiveMemoryLevel {
    Installed,
    NoLevel,
}

/// The `memory` section. Every live document carries one, `not-requested`
/// until the dump spec sets `memory`. The snapshot is the one every memory
/// reader renders, in its own serde form.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct LiveMemorySection {
    pub(crate) availability: LiveMemoryAvailability,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) reason: Option<LiveMemoryReason>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) level: Option<LiveMemoryLevel>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) snapshot: Option<MemorySnapshot>,
}

impl LiveMemorySection {
    pub(crate) const NOT_REQUESTED: LiveMemorySection = LiveMemorySection {
        availability: LiveMemoryAvailability::NotRequested,
        reason: Some(LiveMemoryReason::DumpMemoryUnset),
        level: None,
        snapshot: None,
    };

    /// The section for one dump. `read` runs only when `requested`; it
    /// returns `None` when there is no device to read.
    pub(crate) fn read(
        requested: bool,
        level_installed: bool,
        read: impl FnOnce() -> Option<MemorySnapshot>,
    ) -> LiveMemorySection {
        if !requested {
            return LiveMemorySection::NOT_REQUESTED;
        }
        match read() {
            Some(snapshot) => LiveMemorySection {
                availability: LiveMemoryAvailability::Available,
                reason: None,
                level: Some(if level_installed {
                    LiveMemoryLevel::Installed
                } else {
                    LiveMemoryLevel::NoLevel
                }),
                snapshot: Some(snapshot),
            },
            None => LiveMemorySection {
                availability: LiveMemoryAvailability::Unavailable,
                reason: Some(LiveMemoryReason::NoRenderer),
                level: None,
                snapshot: None,
            },
        }
    }
}
