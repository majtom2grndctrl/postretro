// Playback's memory windows: one ledger snapshot per playback window, built as the
// window closes and never per frame, sent as a `playback_memory_window` event beside
// `playback_window` and copied into the record.
// See: context/lib/rendering_pipeline.md §12 (Memory Accounting, Camera-Route Playback)

use postretro_memory::{HighWaterRead, MemorySnapshot};
use serde::Serialize;

use super::record::{LifeStateEntry, PlaybackRecord};
use super::window::ClosedWindow;
use crate::render::{MemoryReads, Renderer};
use crate::session::Session;
use crate::session::sh_residency::ShStreamingSession;

/// Why a memory window carries no snapshot.
const NO_RENDERER: &str = "no renderer existed to read the ledger";

/// What a memory window event covers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum MemorySpan {
    /// Everything before the run's first world frame after Settling: boot,
    /// load and Settling. Its peaks are never a route peak.
    BeforeFirstRow,
    /// One playback window, beside the `playback_window` of the same index.
    Window,
}

/// `playback_memory_window`: the ledger snapshot one span's close reads, its
/// pools' high-water and the ledger's peaks taken since the previous close.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct PlaybackMemoryWindowEvent {
    pub(crate) span: MemorySpan,
    /// The `playback_window` this one closes beside; `null` before the
    /// first row.
    pub(crate) window_index: Option<u64>,
    /// The record frame index of the window's first and last rows; `null`
    /// before the first row.
    pub(crate) first_frame: Option<u64>,
    pub(crate) last_frame: Option<u64>,
    /// The run ended before the window filled.
    pub(crate) partial: bool,
    /// When the span closed, Unix epoch milliseconds: the snapshot's own
    /// `unix_ms`, or the clock's when no renderer read one. The record copies
    /// events without their envelope, so this is the only time a
    /// snapshot-less window has there.
    pub(crate) unix_ms: u64,
    /// Followed-pawn changes the frames saw since the previous memory
    /// window, each naming what changed (`teleport`, `life_state`, ...).
    /// Before the first row: a change since the run armed (Settling's),
    /// which names no row and is never a mid-run change.
    pub(crate) life_states: Vec<LifeStateEntry>,
    /// Every memory reader's one shape; `null` only with no renderer, and
    /// then `reason` says so.
    pub(crate) snapshot: Option<MemorySnapshot>,
    pub(crate) reason: Option<&'static str>,
}

/// A test's stand-in for the renderer: handed the read the window makes.
#[cfg(test)]
pub(crate) type MemorySource = std::rc::Rc<dyn Fn(HighWaterRead) -> MemorySnapshot>;

/// Where a run stands in its memory series.
#[derive(Default)]
pub(crate) struct PlaybackMemory {
    /// The span before the first row has closed: the windows count from it.
    baseline_taken: bool,
    /// `record.life_states()[..life_named]` were named by an earlier event.
    life_named: usize,
    #[cfg(test)]
    pub(crate) source: Option<MemorySource>,
}

impl PlaybackMemory {
    /// Reads the snapshot that closes a span. This is the engine's one
    /// [`HighWaterRead::TakeWindow`] reader: every pool's high-water and the
    /// ledger's peaks restart from what is held now, so the next span counts
    /// from here. Allocates; called only as a span closes.
    pub(crate) fn read(
        &self,
        renderer: Option<&Renderer>,
        session: Option<&Session>,
    ) -> Option<MemorySnapshot> {
        let high_water = HighWaterRead::TakeWindow;
        #[cfg(test)]
        if let Some(source) = &self.source {
            return Some(source(high_water));
        }
        let renderer = renderer?;
        let mandatory = session
            .and_then(|session| session.streaming.running()?.sh())
            .map(ShStreamingSession::mandatory_targets);
        Some(renderer.memory_snapshot_with(MemoryReads {
            sh_mandatory_clusters: mandatory.as_deref(),
            high_water,
        }))
    }

    /// The run's first world frame after Settling has not yet closed the
    /// span before it.
    pub(crate) fn needs_baseline(&self) -> bool {
        !self.baseline_taken
    }

    /// Closes the span before the first row: its peaks are load and
    /// Settling's, reported apart from every window.
    pub(crate) fn close_before_first_row(
        &mut self,
        snapshot: Option<MemorySnapshot>,
        record: &mut PlaybackRecord,
    ) {
        self.baseline_taken = true;
        self.emit(MemorySpan::BeforeFirstRow, None, snapshot, record);
    }

    /// Closes the memory window beside the `playback_window` just closed.
    pub(crate) fn close_window(
        &mut self,
        closed: ClosedWindow,
        snapshot: Option<MemorySnapshot>,
        record: &mut PlaybackRecord,
    ) {
        self.emit(MemorySpan::Window, Some(closed), snapshot, record);
    }

    fn emit(
        &mut self,
        span: MemorySpan,
        closed: Option<ClosedWindow>,
        snapshot: Option<MemorySnapshot>,
        record: &mut PlaybackRecord,
    ) {
        let life_states = record.life_states()[self.life_named..].to_vec();
        self.life_named = record.life_states().len();
        let event = PlaybackMemoryWindowEvent {
            span,
            window_index: closed.map(|closed| closed.window_index),
            first_frame: closed.map(|closed| closed.first_frame),
            last_frame: closed.map(|closed| closed.last_frame),
            partial: closed.is_some_and(|closed| closed.partial),
            unix_ms: snapshot
                .as_ref()
                .map_or_else(unix_ms_now, |snapshot| snapshot.unix_ms),
            life_states,
            reason: snapshot.is_none().then_some(NO_RENDERER),
            snapshot,
        };
        log_memory_window(&event);
        postretro_telemetry::emit(postretro_telemetry::Kind::PlaybackMemoryWindow, &event);
        record.push_memory_window(event);
    }
}

/// The wall clock, Unix epoch milliseconds, as a snapshot stamps itself.
fn unix_ms_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| {
            u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX)
        })
}

fn log_memory_window(event: &PlaybackMemoryWindowEvent) {
    let span = match (event.span, event.window_index) {
        (MemorySpan::Window, Some(index)) => format!(
            "window {index}{}",
            if event.partial { " (partial)" } else { "" }
        ),
        _ => "before the first row".to_string(),
    };
    let Some(snapshot) = &event.snapshot else {
        log::info!("[Playback] memory {span}: no snapshot, {NO_RENDERER}");
        return;
    };
    let ledger = snapshot
        .ledger_total
        .bytes_value()
        .map_or_else(|| "unavailable".to_string(), |bytes| format!("{bytes} B"));
    log::info!(
        "[Playback] memory {span}: ledger {ledger}, ledger peak {} B, unclaimed {} B, {} pools, {} life-state changes",
        snapshot.peaks.total_bytes,
        snapshot.unclaimed.iter().map(|row| row.bytes).sum::<u64>(),
        snapshot.pools.len(),
        event.life_states.len(),
    );
}

#[cfg(test)]
#[path = "memory_tests.rs"]
pub(crate) mod tests;

#[cfg(test)]
#[path = "memory_fixture_tests.rs"]
mod fixture_tests;
