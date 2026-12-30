// Observe-live's live-only `transition` section: what crossing a seamless seam is doing now.
// Batch documents never carry it.
// See: context/lib/networking.md §Not netcode: the live introspection channel ·
// context/lib/entity_model.md §7e (Seamless crossing)

// A batch-only build carries the field type in `OutputDocument` and never fills it.
#![cfg_attr(not(feature = "observe-live"), allow(dead_code))]

use serde::{Deserialize, Serialize};

/// The `transition` section. Every live document carries one, `not-requested`
/// until the dump spec sets `transition`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "availability", rename_all = "kebab-case")]
pub(crate) enum LiveTransitionSection {
    /// The dump spec left `transition` unset, so nothing was read.
    NotRequested {
        reason: LiveTransitionReason,
    },
    Available(Box<TransitionDump>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum LiveTransitionReason {
    DumpTransitionUnset,
}

impl LiveTransitionSection {
    pub(crate) const NOT_REQUESTED: LiveTransitionSection = LiveTransitionSection::NotRequested {
        reason: LiveTransitionReason::DumpTransitionUnset,
    };

    /// The section for one dump. `read` runs only when `requested`.
    pub(crate) fn read(requested: bool, read: impl FnOnce() -> TransitionDump) -> Self {
        match requested {
            true => Self::Available(Box::new(read())),
            false => Self::NOT_REQUESTED,
        }
    }
}

/// What a crossing is doing. Each part is `null` while there is none of it, and
/// its key is always there.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct TransitionDump {
    /// The next level, loading or loaded beside the running one.
    pub(crate) held: Option<HeldLevelDump>,
    /// The wait open at a seam.
    pub(crate) wait: Option<SeamWaitDump>,
    /// The swap whose level is entered and not whole yet.
    pub(crate) swap: Option<LevelSwapDump>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct HeldLevelDump {
    pub(crate) seam: String,
    /// The running level.
    pub(crate) from: String,
    pub(crate) to: String,
    pub(crate) generation: u64,
    pub(crate) phase: HeldPhase,
    pub(crate) since_dispatch_ms: f64,
}

/// How far the load has come.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum HeldPhase {
    /// Nothing of it is read yet.
    Queued,
    Loading,
    /// Loaded, and settling on where players would arrive for as long as it is
    /// held.
    Ready,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct SeamWaitDump {
    pub(crate) seam: String,
    pub(crate) from: String,
    pub(crate) to: String,
    /// Every one there was at the last evaluation.
    pub(crate) holders: Vec<HolderDump>,
    pub(crate) since_open_ms: f64,
}

/// What holds the door, in the words of a `transition_wait` event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct HolderDump {
    pub(crate) holder: String,
    pub(crate) viewer: Option<String>,
    pub(crate) map: Option<String>,
}

/// The stepper's progress, in the words of a `transition_swap` event.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct LevelSwapDump {
    pub(crate) seam: String,
    pub(crate) from: String,
    /// The running level by now.
    pub(crate) to: String,
    pub(crate) generation: u64,
    pub(crate) swap_frame_ms: f64,
    /// The frames that have run since the swap frame.
    pub(crate) stepper_frames: usize,
    pub(crate) slowest_frame_ms: f64,
    /// `None` until a frame has run one.
    pub(crate) slowest_stage: Option<StageDump>,
    pub(crate) late_spawns: usize,
    pub(crate) incomplete_entries: usize,
    /// The stage the next frame starts with, one part-way through included.
    pub(crate) next_stage: Option<String>,
    /// How many the frames to come run, that one included.
    pub(crate) stages_left: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct StageDump {
    pub(crate) name: String,
    pub(crate) ms: f64,
}
