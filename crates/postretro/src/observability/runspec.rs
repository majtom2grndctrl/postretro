// Runspec input vocabulary: the tool-facing JSON a headless run is driven from.
// See: context/plans/done/agentic-observability

#[cfg(feature = "observability")]
use serde::Deserializer;
// Without the feature the section is only ever refused, whatever it holds.
#[cfg(all(feature = "observability", not(feature = "capture")))]
use serde::de::IgnoredAny as CaptureSection;
use serde::{Deserialize, Serialize};
#[cfg(feature = "observability")]
use thiserror::Error;

use postretro_entities::ComponentKind;

#[cfg(all(feature = "observability", feature = "capture"))]
use super::capture_run::{CaptureRequest, CaptureSection, VideoTickError};
use super::{DumpError, parse_component_kind};
#[cfg(feature = "observability")]
use crate::scripted_input::{CommandEntry, CommandError, MAX_TICKS, validate_commands};

/// Default entry cap when a runspec omits `dump.cap`. Bounds the dumped entity
/// list so a large world cannot produce an unbounded document; the driver still
/// learns how many entries were dropped (see [`super::document::DumpSelection`]).
const DEFAULT_DUMP_CAP: usize = 1000;

/// A complete headless run description: which map, how many fixed ticks, the
/// scripted per-tick commands, and how to filter the resulting state dump.
///
/// `deny_unknown_fields` makes a typo or stale key a hard parse error rather than
/// a silently-ignored field — the runspec is a stable tool-facing surface, so
/// drift must be loud.
#[cfg(feature = "observability")]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RunSpec {
    /// Content-relative path to the `.prl` map to load.
    pub map: String,
    /// Number of fixed game-logic ticks to advance before dumping.
    pub ticks: u32,
    /// Ordered, sparse per-tick command entries. Each entry applies from its
    /// `tick` until the next entry's tick; ticks before the first entry (and any
    /// unset field within an entry) use neutral input.
    #[serde(default)]
    pub commands: Vec<CommandEntry>,
    /// How to filter and cap the entity-state dump.
    #[serde(default)]
    pub dump: DumpSpec,
    /// Captures to draw during the run. Absent, the run is a batch run and
    /// needs no adapter. Nothing writes a runspec out, so the section has no
    /// JSON writer.
    #[serde(default, deserialize_with = "present", skip_serializing)]
    pub capture: Option<CaptureSection>,
}

/// Reads a key that is there, `null` included, as given: only a runspec without
/// the key is a batch run.
#[cfg(feature = "observability")]
pub(super) fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    deserializer: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(deserializer).map(Some)
}

/// Dump filter: which component column(s), which tag, which entity ids, and the
/// entry cap. All fields default so a runspec may omit `dump` entirely.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct DumpSpec {
    /// Snake_case component-kind filter (same strings as `ComponentValue`'s
    /// serde `kind` tag). `None` dumps every component of every entity.
    pub component: Option<String>,
    /// Tag filter. `None` matches every entity; `Some` keeps only entities
    /// carrying that tag.
    pub tag: Option<String>,
    /// Raw entity-id allowlist. `None` matches every entity; `Some` keeps only
    /// the listed ids.
    pub entities: Option<Vec<u32>>,
    /// Maximum number of dumped records; overflow is truncated and counted.
    pub cap: usize,
    /// Whether the output document includes the per-tick event lists.
    pub events: bool,
    /// Whether a batch document includes the state slots. A live document never
    /// carries them.
    pub slots: bool,
    /// Whether the output includes the baked cell-visibility relation.
    pub cell_visibility: bool,
    /// Whether the output includes every weapon strike's resolved timing.
    pub strikes: bool,
    /// Live-only: the latest closed CPU stage timing window. Wall-clock timing
    /// has no batch meaning and would break batch byte-identity, so a batch
    /// runspec that requests it is rejected.
    pub cpu_timing: bool,
    /// Live-only: the memory ledger's snapshot, read without moving any
    /// high-water baseline. Every live document carries the section,
    /// `not-requested` until this is set. A wall-clock device reading has no
    /// batch meaning, so a batch runspec that requests it is rejected.
    pub memory: bool,
    /// Live-only: what crossing a seamless seam is doing now. Every live
    /// document carries the section, `not-requested` until this is set. A batch
    /// run crosses no seam, so a batch runspec that requests it is rejected.
    pub transition: bool,
}

impl Default for DumpSpec {
    fn default() -> Self {
        Self {
            component: None,
            tag: None,
            entities: None,
            cap: DEFAULT_DUMP_CAP,
            events: true,
            slots: true,
            cell_visibility: false,
            strikes: true,
            cpu_timing: false,
            memory: false,
            transition: false,
        }
    }
}

impl DumpSpec {
    /// Resolve the component-kind filter string to a [`ComponentKind`]. `Ok(None)`
    /// means "no component filter" (dump all kinds); an unrecognized string is a
    /// [`DumpError::UnknownComponentKind`].
    pub(crate) fn resolve_component(&self) -> Result<Option<ComponentKind>, DumpError> {
        match &self.component {
            None => Ok(None),
            Some(name) => parse_component_kind(name)
                .map(Some)
                .ok_or_else(|| DumpError::UnknownComponentKind(name.clone())),
        }
    }
}

/// Failure parsing a runspec document. Wraps the underlying serde_json error,
/// which already carries a line/column and, for `deny_unknown_fields`, the
/// offending field name — a useful diagnostic the driver can print before
/// exiting non-zero.
#[cfg(feature = "observability")]
#[derive(Debug, Error)]
pub(crate) enum RunSpecError {
    #[error("invalid runspec: {0}")]
    // Not a source: a report prints the chain, and this message holds it whole.
    Parse(serde_json::Error),
    #[error("invalid runspec: {0}")]
    Commands(#[from] CommandError),
    #[error("invalid runspec: commands[{index}].use does nothing headless, where no trigger runs")]
    UseWithoutTriggers { index: usize },
    /// A headless run is a concise, targeted exercise; an unbounded `ticks`
    /// buffers unbounded per-tick state and can spin for a very long time.
    /// Rejected at parse rather than allowed to run so a fat-fingered value
    /// fails loudly instead of hanging or exhausting memory.
    #[error("invalid runspec: ticks {ticks} exceeds the cap of {cap}")]
    TicksExceedCap { ticks: u32, cap: u32 },
    /// A live-only dump section has no batch meaning (wall-clock CPU timing
    /// over rendered frames, the device's memory ledger, a crossing between
    /// levels), and batch output must stay byte-identical.
    #[error(
        "invalid runspec: {field} is a live-only dump section (observe-live); batch runs cannot request it"
    )]
    LiveOnlySection { field: &'static str },
    /// This build has no code to draw a capture, and a dump alone would pass
    /// for the run that was asked for.
    #[cfg(not(feature = "capture"))]
    #[error(
        "invalid runspec: the `capture` section requires the `capture` feature; \
         run it with an SDK bundle's authoring engine, `bin/postretro-engine`"
    )]
    CaptureWithoutFeature,
    /// Capture tick N draws the state after N ticks, so `ticks` itself, the
    /// dumped state, is the last one in range.
    #[cfg(feature = "capture")]
    #[error(
        "invalid runspec: capture.frames[{index}].tick = {tick} is past the run's end; ticks is {ticks}"
    )]
    CaptureTickPastEnd { index: usize, tick: u32, ticks: u32 },
    #[cfg(feature = "capture")]
    #[error("invalid runspec: {0}")]
    VideoTick(#[from] VideoTickError),
}

/// Parse a runspec from JSON text. Malformed JSON, unknown fields, out-of-order
/// or duplicate command ticks, non-finite or out-of-range `wish_dir`
/// components, an `aim` no camera can take, a `select_slot` no key names, a
/// `ticks` value above [`MAX_TICKS`], and a `capture` section that is malformed,
/// past the run's end or beyond this build all yield an `Err` with a diagnostic
/// message.
#[cfg(feature = "observability")]
pub(crate) fn parse_runspec(json: &str) -> Result<RunSpec, RunSpecError> {
    let spec: RunSpec = serde_json::from_str(json).map_err(RunSpecError::Parse)?;
    #[cfg(not(feature = "capture"))]
    if spec.capture.is_some() {
        return Err(RunSpecError::CaptureWithoutFeature);
    }
    if spec.dump.cpu_timing {
        return Err(RunSpecError::LiveOnlySection {
            field: "dump.cpu_timing",
        });
    }
    if spec.dump.memory {
        return Err(RunSpecError::LiveOnlySection {
            field: "dump.memory",
        });
    }
    if spec.dump.transition {
        return Err(RunSpecError::LiveOnlySection {
            field: "dump.transition",
        });
    }
    if spec.ticks > MAX_TICKS {
        return Err(RunSpecError::TicksExceedCap {
            ticks: spec.ticks,
            cap: MAX_TICKS,
        });
    }
    validate_commands(&spec.commands)?;
    if let Some(index) = spec.commands.iter().position(|entry| entry.use_press) {
        return Err(RunSpecError::UseWithoutTriggers { index });
    }
    #[cfg(feature = "capture")]
    if let Some(capture) = &spec.capture {
        validate_capture_ticks(capture, spec.ticks)?;
    }
    Ok(spec)
}

#[cfg(all(feature = "observability", feature = "capture"))]
fn validate_capture_ticks(capture: &CaptureSection, ticks: u32) -> Result<(), RunSpecError> {
    let frames = match &capture.request {
        CaptureRequest::Frames(frames) => frames,
        CaptureRequest::Video(video) => return Ok(video.check_ticks(ticks)?),
    };
    for (index, frame) in frames.iter().enumerate() {
        if frame.tick > ticks {
            return Err(RunSpecError::CaptureTickPastEnd {
                index,
                tick: frame.tick,
                ticks,
            });
        }
    }
    Ok(())
}

#[cfg(all(test, feature = "observability"))]
#[path = "runspec_tests.rs"]
mod tests;
