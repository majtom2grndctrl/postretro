// Shared batch/live output-document vocabulary and entity filter.
// See: context/plans/done/agentic-observability

use std::collections::{BTreeMap, HashSet};

use serde::{Deserialize, Serialize};

use postretro_entities::components::health::HealthComponent;
#[cfg(feature = "observability")]
use postretro_entities::slot_table::{SlotOwnership, SlotTable, SlotValue};
use postretro_entities::{ComponentValue, EntityId, EntityRegistry, Transform};
use postretro_level_loader::{CoupledCellPair, LevelWorld};

use super::runspec::DumpSpec;
use super::strikes::{StrikeRecord, strike_records};
use super::{ALL_KINDS, DumpError};

/// Stable, tool-facing document emitted by batch runs and live queries.
/// Field order here is the emitted top-level order; nested map keys are sorted by
/// [`super::to_deterministic_json`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct OutputDocument {
    /// Caller-supplied map identity.
    pub map: String,
    /// Caller-supplied tick count.
    pub ticks_run: u32,
    /// `true` when the run drew captures, whose presentation settles lights,
    /// fog and emitters a batch run leaves alone. Absent from every other
    /// document.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub capture: bool,
    /// Filtered entity records (see [`EntityRecord`]).
    pub entities: Vec<EntityRecord>,
    /// Count of records dropped by the entry cap. `0` when nothing was
    /// truncated; a positive value is reported explicitly so a truncated dump is
    /// never silently short.
    pub truncated: usize,
    /// Caller-supplied tick events. Live queries leave this empty and declare
    /// the omission in `out_of_frame.present_not_dumped`.
    pub events: Vec<TickEventRecord>,
    /// Current local player-pawn summary, when one exists.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub player: Option<PlayerPawnSummary>,
    /// Baked cell-to-cell visibility relation, when requested by the dump.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cell_visibility: Option<CellVisibilityDump>,
    /// Every weapon strike's resolved timing, unless the dump turned it off or
    /// no level is installed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strikes: Option<Vec<StrikeRecord>>,
    /// Batch-only state slots by full name, `null` for a slot holding no value.
    /// Live queries never set it and declare the omission in `out_of_frame`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slots: Option<BTreeMap<String, serde_json::Value>>,
    /// Live-only CPU stage timing, when an observe-live dump requests it.
    /// Never set by batch runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpu_timing: Option<crate::cpu_timing::CpuTimingLiveReport>,
    /// Live-only memory ledger snapshot. Every observe-live document carries
    /// it, `not-requested` until the dump asks; batch runs never set it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory: Option<super::live_memory::LiveMemorySection>,
    /// Live-only: what crossing a seamless seam is doing. Every observe-live
    /// document carries it, `not-requested` until the dump asks; batch runs
    /// never set it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transition: Option<super::live_transition::LiveTransitionSection>,
    /// State absent from this output, split into two categories.
    pub out_of_frame: OutOfFrame,
}

#[cfg(all(feature = "observability", feature = "capture"))]
impl OutputDocument {
    /// Declare that a capture run wrote this batch document.
    pub(crate) fn mark_capture_run(&mut self) {
        self.capture = true;
        self.out_of_frame = OutOfFrame::capture_run();
    }
}

/// One dumped entity component: its raw entity id, its tags, and the
/// `ComponentValue` serialized through its own serde derive.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct EntityRecord {
    /// Raw packed entity id (`index | generation << 16`).
    pub entity: u32,
    /// The entity's tags (empty when untagged).
    pub tags: Vec<String>,
    /// The component payload. Serializes with its `kind` discriminant tag.
    pub component: ComponentValue,
}

/// Per-tick event lists supplied by the caller.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub(crate) struct TickEventRecord {
    pub tick: u32,
    #[serde(default)]
    pub movement: Vec<String>,
    #[serde(default)]
    pub ai: Vec<String>,
    #[serde(default)]
    pub weapon: Vec<String>,
    #[serde(default)]
    pub death: Vec<String>,
}

/// Curated view of the local player pawn at document-build time.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct PlayerPawnSummary {
    pub entity: u32,
    pub position: [f32; 3],
    pub facing_yaw: f32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub health: Option<PawnHealth>,
}

/// Health slice of the pawn summary.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct PawnHealth {
    pub current: f32,
    pub max: f32,
}

/// Baked portal-reachability partition and graded coupling details for a map.
///
/// The component array is always present when this record is requested. It
/// distinguishes disconnected cells from same-component pairs whose graded
/// detail was omitted by the coupling cap.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct CellVisibilityDump {
    /// One portal-reachability component ID for every runtime cell.
    pub component_ids: Vec<u32>,
    /// Canonically ordered coupled off-diagonal pairs with their graded details.
    pub coupled_pairs: Vec<CoupledCellPairRecord>,
}

/// One unordered coupled cell pair in a [`CellVisibilityDump`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct CoupledCellPairRecord {
    pub cell_a: usize,
    pub cell_b: usize,
    pub distance: Option<u32>,
    pub aperture: Option<u32>,
}

/// Two categories of omitted state, so consumers never mistake absence for
/// "there is none." Each channel has its own declaration: [`Self::headless`]
/// for batch runs, `capture_run` for headless runs that draw captures, `live`
/// for a running windowed session.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct OutOfFrame {
    /// State that does not exist as entities in headless mode at all.
    pub absent_headless: Vec<String>,
    /// State this document omits, and stages of play the channel does not run.
    pub present_not_dumped: Vec<String>,
}

/// What a batch run skips and a capture run plays, in its presentation step.
#[cfg(all(feature = "observability", feature = "capture"))]
const PLAYED_BY_CAPTURE_RUNS: [&str; 2] = ["effect_animation", "ghost_links"];

impl OutOfFrame {
    /// Batch headless declaration. Constant across runs.
    pub(crate) fn headless() -> Self {
        Self {
            // UI trees register, but nothing composes, lays out or drives them.
            absent_headless: names(&["ui"]),
            present_not_dumped: names(&[
                // Not entity components, so the dump does not carry them.
                "collision_geometry",
                "mover_geometry",
                "hit_zones",
                // Installed, but the batch tick loop never runs them: trigger
                // volumes are never evaluated, gameplay events are listed but
                // fire no reaction, player events are never checked, state
                // crossings are never detected, and a reaction's `wait` is
                // refused.
                "trigger_evaluation",
                "event_reactions",
                "player_events",
                "state_crossings",
                "reaction_waits",
                // Script commands no batch stage drains. The last two also
                // stand for the feature's own per-frame work.
                "system_commands",
                "player_respawns",
                "teleporter_commands",
                "level_seams",
                "ghost_links",
                // Armed and counted only with a trigger context.
                "mover_auto_close",
                // Lights, fog volumes, emissive volumes and emitters: the
                // bridges that advance and settle them run in the frame loop.
                "effect_animation",
                // Engine slots `slot_dump` leaves out.
                "engine_slots",
            ]),
        }
    }

    /// Capture-run declaration: the batch one, less what the run plays.
    #[cfg(all(feature = "observability", feature = "capture"))]
    fn capture_run() -> Self {
        let mut declaration = Self::headless();
        declaration
            .present_not_dumped
            .retain(|name| !PLAYED_BY_CAPTURE_RUNS.contains(&name.as_str()));
        declaration
    }

    /// Live declaration. Windowed play runs every stage and holds its map
    /// lights as entities, so this lists only what the document leaves out.
    #[cfg(feature = "observe-live")]
    pub(crate) fn live() -> Self {
        Self {
            absent_headless: Vec::new(),
            present_not_dumped: names(&[
                "collision_geometry",
                "mover_geometry",
                "hit_zones",
                "events",
                // Withheld: the live table holds the session passwords.
                "slots",
                "ui",
            ]),
        }
    }
}

fn names(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| name.to_string()).collect()
}

/// The state slots a batch run can answer for: every mod store slot, and the
/// engine's `player.*` slots, which the driver publishes before it dumps. No
/// other engine slot has a writer in a batch run, so its declared default would
/// read as a real value; `out_of_frame` declares those as `engine_slots`.
#[cfg(feature = "observability")]
pub(crate) fn slot_dump(slots: &SlotTable) -> BTreeMap<String, serde_json::Value> {
    slots
        .iter()
        .filter(|(name, record)| {
            record.schema.ownership == SlotOwnership::Mod || name.starts_with("player.")
        })
        .map(|(name, record)| {
            let value = record
                .value
                .as_ref()
                .map_or(serde_json::Value::Null, slot_value_json);
            (name.to_string(), value)
        })
        .collect()
}

#[cfg(feature = "observability")]
fn slot_value_json(value: &SlotValue) -> serde_json::Value {
    match value {
        SlotValue::Number(number) => (*number).into(),
        SlotValue::Boolean(flag) => (*flag).into(),
        SlotValue::String(text) | SlotValue::Enum(text) => text.as_str().into(),
        SlotValue::Array(numbers) => numbers.clone().into(),
    }
}

/// The entities a [`DumpSpec`] selects out of a registry, plus the count dropped
/// by the entry cap.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct DumpSelection {
    pub records: Vec<EntityRecord>,
    /// Number of matched records omitted by the cap (`0` when nothing dropped).
    pub truncated: usize,
}

/// Apply a dump filter against a live registry, producing the record list and
/// truncation count.
///
/// Selection order: component kinds in `ComponentKind` discriminant order, and
/// within each kind, entities in slot-index order — deterministic across runs.
/// A `None` component filter walks every kind (so an entity carrying several
/// components yields one record per component). The tag filter, entity-id
/// allowlist, and cap all compose.
///
/// `dump.cap: 0` is a valid, distinct-from-default value: it empties `records`
/// and reports the entire matched population as `truncated` (honest — the count
/// is correct — but easy to mistake for the default cap).
pub(crate) fn apply_dump(
    registry: &EntityRegistry,
    dump: &DumpSpec,
) -> Result<DumpSelection, DumpError> {
    let kind_filter = dump.resolve_component()?;
    let id_allow: Option<HashSet<u32>> = dump
        .entities
        .as_ref()
        .map(|ids| ids.iter().copied().collect());
    let tag = dump.tag.as_deref();

    let kinds: Vec<_> = match kind_filter {
        Some(kind) => vec![kind],
        None => ALL_KINDS.to_vec(),
    };

    let mut records = Vec::new();
    for kind in kinds {
        for (id, value) in registry.query_by_component_and_tag(kind, tag) {
            let raw = id.to_raw();
            if let Some(allow) = &id_allow
                && !allow.contains(&raw)
            {
                continue;
            }
            let tags = registry
                .get_tags(id)
                .map(|t| t.to_vec())
                .unwrap_or_default();
            records.push(EntityRecord {
                entity: raw,
                tags,
                component: value.clone(),
            });
        }
    }

    let truncated = records.len().saturating_sub(dump.cap);
    if truncated > 0 {
        records.truncate(dump.cap);
    }

    Ok(DumpSelection { records, truncated })
}

/// Assemble a shared output document from caller-supplied map, tick, event, and
/// player data. Applies the entity filter and the requested sections, and
/// starts with the batch headless out-of-frame declaration. The batch driver
/// adds its slots and marks a capture run's document; live callers pass empty
/// events, then replace the declaration with their own.
pub(crate) fn build_output_document(
    map: impl Into<String>,
    ticks_run: u32,
    registry: &EntityRegistry,
    dump: &DumpSpec,
    world: &LevelWorld,
    events: Vec<TickEventRecord>,
    player: Option<PlayerPawnSummary>,
) -> Result<OutputDocument, DumpError> {
    let selection = apply_dump(registry, dump)?;
    Ok(OutputDocument {
        map: map.into(),
        ticks_run,
        capture: false,
        entities: selection.records,
        truncated: selection.truncated,
        events: if dump.events { events } else { Vec::new() },
        player,
        cell_visibility: dump
            .cell_visibility
            .then(|| build_cell_visibility_dump(world)),
        strikes: dump
            .strikes
            .then(|| strike_records(registry.strike_timings())),
        slots: None,
        cpu_timing: None,
        memory: None,
        transition: None,
        out_of_frame: OutOfFrame::headless(),
    })
}

/// Resolve the pawn summarized by observability.
fn local_pawn(registry: &EntityRegistry) -> Option<EntityId> {
    registry.local_player_movement_pawn()
}

/// Build the curated player-pawn summary from the current registry. `None` when
/// no player pawn exists.
pub(crate) fn build_player_summary(
    registry: &EntityRegistry,
    facing_yaw: f32,
) -> Option<PlayerPawnSummary> {
    let id = local_pawn(registry)?;
    let transform = registry.get_component::<Transform>(id).ok()?;
    let health = registry
        .get_component::<HealthComponent>(id)
        .ok()
        .map(|health| PawnHealth {
            current: health.current,
            max: health.max,
        });
    Some(PlayerPawnSummary {
        entity: id.to_raw(),
        position: transform.position.to_array(),
        facing_yaw,
        health,
    })
}

/// Copy the loaded relation into the tool-facing dump format. A map predating
/// the optional section is one conservative component with no graded pairs.
fn build_cell_visibility_dump(world: &LevelWorld) -> CellVisibilityDump {
    match world.cell_visibility.as_ref() {
        Some(cell_visibility) => loaded_cell_visibility_dump(
            cell_visibility.component_ids(),
            cell_visibility.coupled_pairs(),
        ),
        None => CellVisibilityDump {
            component_ids: vec![0; world.cell_count()],
            coupled_pairs: Vec::new(),
        },
    }
}

fn loaded_cell_visibility_dump<'a>(
    component_ids: &[u32],
    coupled_pairs: impl Iterator<Item = &'a CoupledCellPair>,
) -> CellVisibilityDump {
    CellVisibilityDump {
        component_ids: component_ids.to_vec(),
        coupled_pairs: coupled_pair_records(coupled_pairs),
    }
}

/// Convert the runtime's canonical pairs into JSON records, sorting explicitly
/// because deterministic JSON sorting applies to object keys, not arrays.
fn coupled_pair_records<'a>(
    coupled_pairs: impl Iterator<Item = &'a CoupledCellPair>,
) -> Vec<CoupledCellPairRecord> {
    let mut records: Vec<_> = coupled_pairs
        .filter(|pair| pair.cell_a < pair.cell_b)
        .map(|pair| CoupledCellPairRecord {
            cell_a: pair.cell_a,
            cell_b: pair.cell_b,
            distance: Some(pair.distance),
            aperture: Some(pair.aperture),
        })
        .collect();
    records.sort_by_key(|pair| (pair.cell_a, pair.cell_b));
    records
}

#[cfg(test)]
#[path = "document_tests.rs"]
mod tests;
