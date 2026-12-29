// Runspec input vocabulary: the tool-facing JSON a headless run is driven from.
// See: context/plans/done/agentic-observability

#[cfg(feature = "observability")]
use glam::Vec2;
#[cfg(feature = "observability")]
use serde::Deserializer;
// Without the feature the section is only ever refused, whatever it holds.
#[cfg(all(feature = "observability", not(feature = "capture")))]
use serde::de::IgnoredAny as CaptureSection;
use serde::{Deserialize, Serialize};
#[cfg(feature = "observability")]
use thiserror::Error;

use postretro_entities::ComponentKind;
#[cfg(feature = "observability")]
use postretro_entities::components::inventory::WIELDABLE_SLOT_CAPACITY;
#[cfg(feature = "observability")]
use postretro_foundation::ActivationLane;

#[cfg(all(feature = "observability", feature = "capture"))]
use super::capture_run::{CaptureRequest, CaptureSection, VideoTickError};
use super::{DumpError, parse_component_kind};
#[cfg(feature = "observability")]
use crate::camera::{LookError, validate_look};
#[cfg(feature = "observability")]
pub(super) use crate::json_key::named;
#[cfg(feature = "observability")]
use crate::movement::MovementInput;

/// Default entry cap when a runspec omits `dump.cap`. Bounds the dumped entity
/// list so a large world cannot produce an unbounded document; the driver still
/// learns how many entries were dropped (see [`super::document::DumpSelection`]).
const DEFAULT_DUMP_CAP: usize = 1000;

/// Upper bound on `RunSpec::ticks`. 20 minutes at 60 Hz. A headless run is a
/// concise, targeted exercise; a longer run means the runspec needs better
/// setup. Guardrail against fat-fingering, not a hard limit — raise
/// deliberately with a concrete use case.
#[cfg(feature = "observability")]
const MAX_TICKS: u32 = 72_000;

/// The slots a number key names, counted from 1: the 0 key is the last.
#[cfg(feature = "observability")]
const SELECTABLE_SLOTS: std::ops::RangeInclusive<u32> = 1..=WIELDABLE_SLOT_CAPACITY as u32;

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

#[cfg(feature = "observability")]
fn aim<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<AimCommand>, D::Error> {
    named("commands[].aim", deserializer)
}

#[cfg(feature = "observability")]
fn yaw_deg<'de, D: Deserializer<'de>>(deserializer: D) -> Result<f32, D::Error> {
    named("yaw_deg", deserializer)
}

#[cfg(feature = "observability")]
fn pitch_deg<'de, D: Deserializer<'de>>(deserializer: D) -> Result<f32, D::Error> {
    named("pitch_deg", deserializer)
}

#[cfg(feature = "observability")]
fn select_slot<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<u32>, D::Error> {
    named("commands[].select_slot", deserializer)
}

#[cfg(feature = "observability")]
fn quick_melee<'de, D: Deserializer<'de>>(deserializer: D) -> Result<bool, D::Error> {
    named("commands[].quick_melee", deserializer)
}

/// One scripted command in the sparse per-tick timeline.
///
/// Movement fields carry the same snake_case names as the engine's
/// `MovementInput`; the facing is intentionally absent, as it comes from `aim`
/// and teleporters (`player_look.rs`), mirroring how the windowed engine takes
/// it from the camera.
#[cfg(feature = "observability")]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CommandEntry {
    /// Tick this command takes effect on (0-based).
    pub tick: u32,
    /// Movement intent. Absent → neutral (no wish direction, no buttons).
    #[serde(default)]
    pub movement: MovementCommand,
    /// Where the player looks and shoots from this tick on. Set once, on the
    /// entry's own tick. Absent → the player keeps facing as they were (aim
    /// carries no neutral, unlike movement).
    #[serde(default, deserialize_with = "aim")]
    pub aim: Option<AimCommand>,
    /// Fire button held this entry. Absent → not firing.
    #[serde(default)]
    pub fire: bool,
    /// Alt-fire button held this entry, as `fire` is. Absent → not held.
    #[serde(default)]
    pub alt_fire: bool,
    /// Reload requested this entry. Absent → no reload.
    #[serde(default)]
    pub reload: bool,
    /// The slot to switch to, counted from 1 as the number keys are. A press:
    /// it applies on the entry's own tick alone, however long the entry holds.
    #[serde(default, deserialize_with = "select_slot")]
    pub select_slot: Option<u32>,
    /// Quick-melee trigger held this entry, as `fire` is. Absent → not held.
    #[serde(default, deserialize_with = "quick_melee")]
    pub quick_melee: bool,
}

#[cfg(feature = "observability")]
impl CommandEntry {
    /// The trigger levels this entry holds, by lane.
    pub fn held_triggers(&self) -> [bool; ActivationLane::COUNT] {
        ActivationLane::ALL.map(|lane| match lane {
            ActivationLane::Primary => self.fire,
            ActivationLane::Secondary => self.alt_fire,
            ActivationLane::Quick => self.quick_melee,
        })
    }

    /// Build the engine `MovementInput` for this command, supplying the
    /// `(pitch, yaw)` the player looks along.
    /// Centralizes the runspec-vocabulary → engine-input mapping so the driver
    /// never hand-assembles a `MovementInput`.
    pub(crate) fn movement_input(&self, (facing_pitch, facing_yaw): (f32, f32)) -> MovementInput {
        let m = &self.movement;
        MovementInput {
            wish_dir: Vec2::new(m.wish_dir[0], m.wish_dir[1]),
            jump_pressed: m.jump_pressed,
            dash_pressed: m.dash_pressed,
            running: m.running,
            crouch_intent: m.crouch_intent,
            // No "use" verb in the runspec yet; headless drives no trigger stage.
            use_pressed: false,
            drop_pressed: false,
            facing_yaw,
            facing_pitch,
        }
    }

    /// The sim's index of the slot this entry switches to, counted from 0.
    pub(crate) fn selected_slot_index(&self) -> Option<usize> {
        self.select_slot.map(|slot| slot as usize - 1)
    }
}

/// Movement intent, field-for-field mirroring the engine `MovementInput` (minus
/// the driver-derived facing). Every field defaults to neutral so a
/// partial `movement` block reads cleanly.
#[cfg(feature = "observability")]
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct MovementCommand {
    /// `[right, forward]` wish direction; each component in `[-1.0, 1.0]`
    /// (negative is valid: left-strafe / reverse). See
    /// [`RunSpecError::WishDirOutOfRange`].
    pub wish_dir: [f32; 2],
    pub jump_pressed: bool,
    pub dash_pressed: bool,
    pub running: bool,
    pub crouch_intent: bool,
}

/// Where the player looks, in a capture camera's units, signs and limits. Shots
/// leave the player's own eye along it, so it names no origin.
#[cfg(feature = "observability")]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct AimCommand {
    #[serde(deserialize_with = "yaw_deg")]
    pub yaw_deg: f32,
    #[serde(deserialize_with = "pitch_deg")]
    pub pitch_deg: f32,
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
    /// `active_command_at` (`commands.rs`) selects the active entry with a
    /// reverse scan that is only correct if `commands` is sorted strictly
    /// ascending by tick. An out-of-order or duplicate tick silently
    /// shadows a command instead of erroring, so it is rejected here at parse
    /// rather than sorted or de-duplicated for the caller.
    #[error(
        "invalid runspec: commands must be strictly ascending by tick; \
         commands[{index}].tick = {tick} is not greater than the previous tick {previous}"
    )]
    UnorderedCommandTick {
        index: usize,
        tick: u32,
        previous: u32,
    },
    /// `wish_dir` feeds `MovementInput::wish_dir` which the movement system
    /// normalizes; a non-finite component (e.g. from an oversized authored
    /// value overflowing to `inf`) normalizes to NaN, propagating to a NaN
    /// pawn position that `serde_json` silently serializes as `null`. Rejected
    /// here instead of clamped so authoring bugs surface loudly.
    #[error("invalid runspec: commands[{index}].movement.wish_dir must be finite, got [{x}, {y}]")]
    NonFiniteWishDir { index: usize, x: f32, y: f32 },
    /// `wish_dir` is analog movement input consumed by `wish_dir_from_input`
    /// (`movement/substrate.rs`), which scales the forward/right basis vectors
    /// by each component before normalizing — component magnitudes must stay
    /// within `[-1.0, 1.0]` (negative is valid: reverse/left-strafe). A
    /// finite-but-huge value like `1e20` passes the finite check but overflows
    /// to `inf` during normalization downstream, silently becoming a no-op
    /// movement. Rejected here so the failure is loud, not a wrong-but-exit-0 run.
    #[error(
        "invalid runspec: commands[{index}].movement.wish_dir components must be in [-1.0, 1.0], got [{x}, {y}]"
    )]
    WishDirOutOfRange { index: usize, x: f32, y: f32 },
    /// Message opens with the angle's own key.
    #[error("invalid runspec: commands[{index}].aim.{refusal}")]
    Aim { index: usize, refusal: LookError },
    #[error(
        "invalid runspec: commands[{index}].select_slot must be between {} and {}, got {slot}",
        SELECTABLE_SLOTS.start(),
        SELECTABLE_SLOTS.end()
    )]
    SlotOutOfRange { index: usize, slot: u32 },
    /// A headless run is a concise, targeted exercise; an unbounded `ticks`
    /// buffers unbounded per-tick state and can spin for a very long time.
    /// Rejected at parse rather than allowed to run so a fat-fingered value
    /// fails loudly instead of hanging or exhausting memory.
    #[error("invalid runspec: ticks {ticks} exceeds the cap of {cap}")]
    TicksExceedCap { ticks: u32, cap: u32 },
    /// A live-only dump section has no batch meaning (wall-clock CPU timing
    /// over rendered frames, the device's memory ledger), and batch output
    /// must stay byte-identical.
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
    if spec.ticks > MAX_TICKS {
        return Err(RunSpecError::TicksExceedCap {
            ticks: spec.ticks,
            cap: MAX_TICKS,
        });
    }
    validate_commands(&spec.commands)?;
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

/// Validate the sparse command timeline: ticks must be strictly ascending (no
/// out-of-order or duplicate entries), every `wish_dir` component must be
/// finite and within `[-1.0, 1.0]`, every `aim` must be one a camera can take,
/// and every `select_slot` one a number key names. See
/// [`RunSpecError::UnorderedCommandTick`], [`RunSpecError::NonFiniteWishDir`]
/// and [`RunSpecError::WishDirOutOfRange`] for why these are parse-time
/// rejections rather than silent sort/clamp.
#[cfg(feature = "observability")]
fn validate_commands(commands: &[CommandEntry]) -> Result<(), RunSpecError> {
    let mut previous_tick: Option<u32> = None;
    for (index, entry) in commands.iter().enumerate() {
        if let Some(previous) = previous_tick
            && entry.tick <= previous
        {
            return Err(RunSpecError::UnorderedCommandTick {
                index,
                tick: entry.tick,
                previous,
            });
        }
        previous_tick = Some(entry.tick);

        let [x, y] = entry.movement.wish_dir;
        if !x.is_finite() || !y.is_finite() {
            return Err(RunSpecError::NonFiniteWishDir { index, x, y });
        }
        // NaN.abs() > 1.0 is false, so the is_finite check above still catches
        // NaN; this range check alone would let it through.
        if x.abs() > 1.0 || y.abs() > 1.0 {
            return Err(RunSpecError::WishDirOutOfRange { index, x, y });
        }

        if let Some(aim) = &entry.aim {
            validate_look(aim.yaw_deg, aim.pitch_deg)
                .map_err(|refusal| RunSpecError::Aim { index, refusal })?;
        }
        if let Some(slot) = entry.select_slot
            && !SELECTABLE_SLOTS.contains(&slot)
        {
            return Err(RunSpecError::SlotOutOfRange { index, slot });
        }
    }
    Ok(())
}

#[cfg(all(test, feature = "observability"))]
#[path = "runspec_tests.rs"]
mod tests;
