//! What a live dump reads beside the registry: the CPU timer's latest window,
//! the renderer's memory ledger and the crossing under way, each read on
//! request without consuming.
//! See: context/lib/networking.md §Not netcode: the live introspection channel ·
//! context/lib/rendering_pipeline.md §12 (Memory Accounting)

use postretro_memory::{HighWaterRead, MemorySnapshot};

use super::ingress::LiveCpuTiming;
use crate::cpu_timing::CpuFrameTimer;
use crate::observability::TransitionDump;
use crate::render::{MemoryReads, Renderer};
use crate::session::Session;
use crate::session::sh_residency::ShStreamingSession;

/// The live-only sections' sources at the frame boundary.
#[derive(Clone, Copy)]
pub(crate) struct LiveReads<'a> {
    pub(crate) cpu_timing: LiveCpuTiming<'a>,
    pub(crate) memory: LiveMemory<'a>,
    /// Reads what crossing a seam is doing now.
    pub(crate) transition: &'a dyn Fn() -> TransitionDump,
}

impl<'a> LiveReads<'a> {
    #[cfg(test)]
    pub(crate) const OFF: LiveReads<'static> = LiveReads {
        cpu_timing: LiveCpuTiming::OFF,
        memory: LiveMemory::NoRenderer,
        transition: &(TransitionDump::default as fn() -> TransitionDump),
    };

    pub(crate) fn of(
        timer: &'a CpuFrameTimer,
        renderer: Option<&'a Renderer>,
        session: Option<&'a Session>,
        transition: &'a dyn Fn() -> TransitionDump,
    ) -> LiveReads<'a> {
        LiveReads {
            cpu_timing: LiveCpuTiming {
                gate: timer.gate(),
                last_window: timer.last_window(),
            },
            memory: renderer.map_or(LiveMemory::NoRenderer, |renderer| LiveMemory::Renderer {
                renderer,
                sh: session.and_then(|session| session.streaming.running()?.sh()),
            }),
            transition,
        }
    }
}

/// Where the live `memory` section reads its snapshot.
#[derive(Clone, Copy)]
pub(crate) enum LiveMemory<'a> {
    /// No renderer exists, so there is no device to read.
    NoRenderer,
    /// The renderer's ledger, priced with the SH session's mandatory set
    /// when the level streams SH.
    Renderer {
        renderer: &'a Renderer,
        sh: Option<&'a ShStreamingSession>,
    },
    /// A test's reader, handed the read a renderer would get.
    #[cfg(test)]
    Read(&'a dyn Fn(HighWaterRead) -> MemorySnapshot),
}

impl LiveMemory<'_> {
    /// One live read, built now. It peeks at every pool's high-water and the
    /// ledger's peaks, so a live dump never moves a playback window's
    /// baseline: only the window's own close takes them, and a peak that came
    /// and went between closes still reaches that window's snapshot.
    pub(crate) fn snapshot(self) -> Option<MemorySnapshot> {
        let high_water = HighWaterRead::Peek;
        match self {
            LiveMemory::NoRenderer => None,
            LiveMemory::Renderer { renderer, sh } => {
                let mandatory = sh.map(ShStreamingSession::mandatory_targets);
                Some(renderer.memory_snapshot_with(MemoryReads {
                    sh_mandatory_clusters: mandatory.as_deref(),
                    high_water,
                }))
            }
            #[cfg(test)]
            LiveMemory::Read(read) => Some(read(high_water)),
        }
    }
}
