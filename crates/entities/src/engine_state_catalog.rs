// Built-in durable engine state catalog.
// See: context/lib/scripting.md §5 "Engine State SDK"

use std::collections::{BTreeMap, BTreeSet};

use crate::components::action_prompt::ACTION_KIND_NAMES;
use crate::components::weapon::MAX_EFFECTIVE_SPREAD_DEGREES;
use crate::components::weapon_resource::WEAPON_FEED_KIND_NAMES;
use crate::engine_state_collections::{
    BUILTIN_ENGINE_STATE_FAMILIES, BUILTIN_ENGINE_STATE_LISTS, EngineStateFamily, EngineStateList,
};
use crate::slot_table::{
    NumericRange, ReplicationScope, SlotOwnership, SlotRecord, SlotSchema, SlotType, SlotValue,
};

/// Script-side write capability for a built-in engine-owned state slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EngineStateCapability {
    Readonly,
    Writable,
}

impl EngineStateCapability {
    pub fn is_writable(self) -> bool {
        matches!(self, Self::Writable)
    }
}

/// Declared SDK value type for a built-in engine-owned state slot.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum EngineStateValueType<'a> {
    Number,
    Boolean,
    String,
    Enum { values: &'a [&'a str] },
    Array,
}

/// `session.waitReason`'s values: empty unless `session.connection` reads
/// `waiting`. Append-only.
/// The engine text-entry slot both text-entry input paths edit, and the
/// slot `createCharacter` names its character from.
pub const TEXT_ENTRY_SLOT: &str = "ui.textEntry";

pub const SESSION_WAIT_REASON_VALUES: &[&str] = &["", "host", "modDiffers", "levelDiffers"];

/// `session.endCause`'s values: empty until a session or attempt ends, and
/// again once the next one starts. Append-only.
pub const SESSION_END_CAUSE_VALUES: &[&str] = &[
    "",
    "sessionEnded",
    "hostLost",
    "connectFailed",
    "refusedMod",
    "refusedPassword",
    "badAddress",
    "hostFailed",
];

/// `session.connection`'s values, in the order a join steps through them.
pub const SESSION_CONNECTION_VALUES: &[&str] = &["offline", "connecting", "waiting", "playing"];

/// Default value metadata for a built-in engine-owned state slot.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum EngineStateDefault<'a> {
    None,
    Number(f32),
    Boolean(bool),
    String(&'a str),
    Enum(&'a str),
    Array(&'a [f32]),
}

/// One engine-owned durable state declaration.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EngineStateCatalogEntry<'a> {
    /// Stable retained wire name used by descriptors, reactions, persistence,
    /// and runtime store access.
    pub wire_name: &'a str,
    /// Explicit generated SDK path segments under `getGameState()`.
    pub sdk_path: &'a [&'a str],
    pub value_type: EngineStateValueType<'a>,
    pub default: EngineStateDefault<'a>,
    pub range: Option<NumericRange>,
    pub persist: bool,
    pub capability: EngineStateCapability,
    /// Replication visibility for this engine slot.
    pub network: ReplicationScope,
}

impl EngineStateCatalogEntry<'_> {
    /// Whether this slot is per-player on the host: an owner-private player
    /// slot, read per pawn through the shared lookup in `scripting-core`
    /// (`player_slots`). Its slot-table value stays the local player's.
    pub fn is_per_player(&self) -> bool {
        self.network == ReplicationScope::OwnerPrivatePlayer
    }

    pub fn slot_record(&self) -> SlotRecord {
        SlotRecord::new(SlotSchema {
            slot_type: self.value_type.slot_type(),
            default: self.default.slot_value(),
            range: self.range,
            persist: self.persist,
            readonly: !self.capability.is_writable(),
            ownership: SlotOwnership::Engine,
            network: self.network,
            per_owner: false,
            accumulate: None,
        })
    }
}

impl EngineStateValueType<'_> {
    pub fn slot_type(self) -> SlotType {
        match self {
            Self::Number => SlotType::Number,
            Self::Boolean => SlotType::Boolean,
            Self::String => SlotType::String,
            Self::Enum { values } => SlotType::Enum {
                values: values.iter().map(|value| (*value).to_string()).collect(),
            },
            Self::Array => SlotType::Array,
        }
    }

    pub fn to_ts(self) -> String {
        match self {
            Self::Number => "number".to_string(),
            Self::Boolean => "boolean".to_string(),
            Self::String => "string".to_string(),
            Self::Enum { values } => values
                .iter()
                .map(|value| format!("\"{value}\""))
                .collect::<Vec<_>>()
                .join(" | "),
            Self::Array => "ReadonlyArray<number>".to_string(),
        }
    }

    pub fn to_luau(self) -> String {
        match self {
            Self::Number => "number".to_string(),
            Self::Boolean => "boolean".to_string(),
            Self::String => "string".to_string(),
            Self::Enum { values } => values
                .iter()
                .map(|value| format!("\"{value}\""))
                .collect::<Vec<_>>()
                .join(" | "),
            Self::Array => "{number}".to_string(),
        }
    }
}

impl EngineStateDefault<'_> {
    pub(crate) fn slot_value(self) -> Option<SlotValue> {
        match self {
            Self::None => None,
            Self::Number(value) => Some(SlotValue::Number(value)),
            Self::Boolean(value) => Some(SlotValue::Boolean(value)),
            Self::String(value) => Some(SlotValue::String(value.to_string())),
            Self::Enum(value) => Some(SlotValue::Enum(value.to_string())),
            Self::Array(values) => Some(SlotValue::Array(values.to_vec())),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum EngineStateCatalogError {
    #[error("engine-state catalog has duplicate wire slot `{wire_name}`")]
    DuplicateWireName { wire_name: String },
    #[error("engine-state catalog has duplicate SDK path `{sdk_path}`")]
    DuplicateSdkPath { sdk_path: String },
    #[error("engine-state catalog uses SDK path `{sdk_path}` as both a leaf and an object")]
    LeafObjectPathCollision { sdk_path: String },
    #[error("engine-state catalog entry `{wire_name}` has invalid SDK path segment `{segment}`")]
    InvalidSdkPathSegment { wire_name: String, segment: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EngineStateTreeNode {
    Object(BTreeMap<String, EngineStateTreeNode>),
    Leaf {
        entry_index: usize,
    },
    /// A node whose accessor reaches a family's members.
    Family {
        family_index: usize,
    },
    /// A list of rows, one per index up to its capacity.
    List {
        list_index: usize,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EngineStateTree {
    root: BTreeMap<String, EngineStateTreeNode>,
}

impl EngineStateTree {
    pub fn root(&self) -> &BTreeMap<String, EngineStateTreeNode> {
        &self.root
    }

    #[cfg(test)]
    fn leaf_paths(&self) -> Vec<String> {
        fn collect(prefix: &mut Vec<String>, node: &EngineStateTreeNode, out: &mut Vec<String>) {
            match node {
                EngineStateTreeNode::Leaf { .. }
                | EngineStateTreeNode::Family { .. }
                | EngineStateTreeNode::List { .. } => out.push(prefix.join(".")),
                EngineStateTreeNode::Object(children) => {
                    for (segment, child) in children {
                        prefix.push(segment.clone());
                        collect(prefix, child, out);
                        prefix.pop();
                    }
                }
            }
        }

        let mut out = Vec::new();
        let mut prefix = Vec::new();
        for (segment, child) in &self.root {
            prefix.push(segment.clone());
            collect(&mut prefix, child, &mut out);
            prefix.pop();
        }
        out
    }
}

#[derive(Clone, Debug)]
pub struct EngineStateCatalog {
    entries: Vec<EngineStateCatalogEntry<'static>>,
    families: &'static [EngineStateFamily<'static>],
    lists: &'static [EngineStateList<'static>],
    tree: EngineStateTree,
}

impl EngineStateCatalog {
    pub fn entries(&self) -> &[EngineStateCatalogEntry<'static>] {
        &self.entries
    }

    pub fn families(&self) -> &'static [EngineStateFamily<'static>] {
        self.families
    }

    pub fn lists(&self) -> &'static [EngineStateList<'static>] {
        self.lists
    }

    pub fn tree(&self) -> &EngineStateTree {
        &self.tree
    }

    pub fn store_declarations(&self) -> Vec<(String, Vec<(String, SlotRecord)>)> {
        let mut namespaces: BTreeMap<String, Vec<(String, SlotRecord)>> = BTreeMap::new();
        for entry in &self.entries {
            let (namespace, slot_name) = entry
                .wire_name
                .split_once('.')
                .expect("built-in wire names must be dotted");
            namespaces
                .entry(namespace.to_string())
                .or_default()
                .push((slot_name.to_string(), entry.slot_record()));
        }
        // List rows exist for the process's life, beside their namespace's
        // entries. Family members are declared at run time instead.
        for list in self.lists {
            namespaces
                .entry(list.sdk_path[0].to_string())
                .or_default()
                .extend(list.namespace_slots());
        }
        namespaces.into_iter().collect()
    }
}

pub fn engine_state_catalog() -> Result<EngineStateCatalog, EngineStateCatalogError> {
    EngineStateCatalog::from_parts(
        BUILTIN_ENGINE_STATE,
        BUILTIN_ENGINE_STATE_FAMILIES,
        BUILTIN_ENGINE_STATE_LISTS,
    )
}

impl EngineStateCatalog {
    pub fn from_entries(
        entries: &[EngineStateCatalogEntry<'static>],
    ) -> Result<Self, EngineStateCatalogError> {
        Self::from_parts(entries, &[], &[])
    }

    pub fn from_parts(
        entries: &[EngineStateCatalogEntry<'static>],
        families: &'static [EngineStateFamily<'static>],
        lists: &'static [EngineStateList<'static>],
    ) -> Result<Self, EngineStateCatalogError> {
        let mut sorted = entries.to_vec();
        sorted.sort_by(|left, right| {
            left.sdk_path
                .cmp(right.sdk_path)
                .then_with(|| left.wire_name.cmp(right.wire_name))
        });
        let mut tree = validate_entries(&sorted)?;
        for (family_index, family) in families.iter().enumerate() {
            insert_collection_node(
                &mut tree.root,
                family.sdk_path,
                EngineStateTreeNode::Family { family_index },
            )?;
        }
        for (list_index, list) in lists.iter().enumerate() {
            insert_collection_node(
                &mut tree.root,
                list.sdk_path,
                EngineStateTreeNode::List { list_index },
            )?;
        }
        Ok(Self {
            entries: sorted,
            families,
            lists,
            tree,
        })
    }
}

fn validate_entries(
    entries: &[EngineStateCatalogEntry<'_>],
) -> Result<EngineStateTree, EngineStateCatalogError> {
    let mut wire_names = BTreeSet::new();
    let mut sdk_paths = BTreeSet::new();
    let mut root = BTreeMap::new();

    for (entry_index, entry) in entries.iter().enumerate() {
        if !wire_names.insert(entry.wire_name) {
            return Err(EngineStateCatalogError::DuplicateWireName {
                wire_name: entry.wire_name.to_string(),
            });
        }

        validate_sdk_path(entry)?;
        let sdk_path = sdk_path_string(entry.sdk_path);
        if !sdk_paths.insert(sdk_path.clone()) {
            return Err(EngineStateCatalogError::DuplicateSdkPath { sdk_path });
        }
        insert_tree_path(&mut root, entry.sdk_path, entry_index)?;
    }

    Ok(EngineStateTree { root })
}

fn validate_sdk_path(entry: &EngineStateCatalogEntry<'_>) -> Result<(), EngineStateCatalogError> {
    if entry.sdk_path.is_empty() {
        return Err(EngineStateCatalogError::InvalidSdkPathSegment {
            wire_name: entry.wire_name.to_string(),
            segment: String::new(),
        });
    }

    for segment in entry.sdk_path {
        if !is_valid_sdk_segment(segment) {
            return Err(EngineStateCatalogError::InvalidSdkPathSegment {
                wire_name: entry.wire_name.to_string(),
                segment: (*segment).to_string(),
            });
        }
    }
    Ok(())
}

fn is_valid_sdk_segment(segment: &str) -> bool {
    if matches!(segment, "__proto__" | "prototype" | "constructor") {
        return false;
    }

    let mut chars = segment.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    (first.is_ascii_alphabetic() || first == '_')
        && chars.all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
}

fn insert_tree_path(
    root: &mut BTreeMap<String, EngineStateTreeNode>,
    path: &[&str],
    entry_index: usize,
) -> Result<(), EngineStateCatalogError> {
    let mut children = root;
    let mut prefix = Vec::new();
    for (index, segment) in path.iter().enumerate() {
        let is_leaf = index == path.len() - 1;
        prefix.push((*segment).to_string());
        if is_leaf {
            match children.get_mut(*segment) {
                Some(EngineStateTreeNode::Object(_)) => {
                    return Err(EngineStateCatalogError::LeafObjectPathCollision {
                        sdk_path: prefix.join("."),
                    });
                }
                Some(
                    EngineStateTreeNode::Leaf { .. }
                    | EngineStateTreeNode::Family { .. }
                    | EngineStateTreeNode::List { .. },
                ) => {
                    return Err(EngineStateCatalogError::DuplicateSdkPath {
                        sdk_path: prefix.join("."),
                    });
                }
                None => {
                    children.insert(
                        segment.to_string(),
                        EngineStateTreeNode::Leaf { entry_index },
                    );
                }
            }
        } else {
            let node = children
                .entry(segment.to_string())
                .or_insert_with(|| EngineStateTreeNode::Object(BTreeMap::new()));
            match node {
                EngineStateTreeNode::Object(next) => children = next,
                EngineStateTreeNode::Leaf { .. }
                | EngineStateTreeNode::Family { .. }
                | EngineStateTreeNode::List { .. } => {
                    return Err(EngineStateCatalogError::LeafObjectPathCollision {
                        sdk_path: prefix.join("."),
                    });
                }
            }
        }
    }
    Ok(())
}

/// Place a family or list node at `path`, which must be free: a collection
/// node owns its whole subtree.
fn insert_collection_node(
    root: &mut BTreeMap<String, EngineStateTreeNode>,
    path: &[&str],
    node: EngineStateTreeNode,
) -> Result<(), EngineStateCatalogError> {
    let sdk_path = path.join(".");
    let Some((last, parents)) = path.split_last() else {
        return Err(EngineStateCatalogError::InvalidSdkPathSegment {
            wire_name: sdk_path,
            segment: String::new(),
        });
    };
    if let Some(segment) = path.iter().find(|segment| !is_valid_sdk_segment(segment)) {
        return Err(EngineStateCatalogError::InvalidSdkPathSegment {
            wire_name: sdk_path,
            segment: (*segment).to_string(),
        });
    }
    let mut children = root;
    for segment in parents {
        let next = children
            .entry((*segment).to_string())
            .or_insert_with(|| EngineStateTreeNode::Object(BTreeMap::new()));
        match next {
            EngineStateTreeNode::Object(grandchildren) => children = grandchildren,
            _ => return Err(EngineStateCatalogError::LeafObjectPathCollision { sdk_path }),
        }
    }
    if children.contains_key(*last) {
        return Err(EngineStateCatalogError::DuplicateSdkPath { sdk_path });
    }
    children.insert((*last).to_string(), node);
    Ok(())
}

fn sdk_path_string(path: &[&str]) -> String {
    path.join(".")
}

const INPUT_MODE_VALUES: &[&str] = &["pointer", "focus"];
const CROUCH_MODE_VALUES: &[&str] = &["hold", "toggle"];
const SPRINT_MODE_VALUES: &[&str] = &["hold", "toggle"];
const QUALITY_VALUES: &[&str] = &["low", "medium", "high"];
/// Surface Depth is off/on, not a low/medium/high ladder: a shorter reach saves
/// almost nothing, and no state changes how deep a height map carves.
/// See `context/lib/player_options.md` §4.
const SURFACE_DEPTH_QUALITY_VALUES: &[&str] = &["off", "on"];
/// Fluid reflections: Off removes both reflection layers, Low keeps the probe
/// term alone, and medium and above add the screen-space layer by each tier's
/// preset. The player picks cost only; the author owns the style.
/// See `context/lib/player_options.md` §4.
const REFLECTION_QUALITY_VALUES: &[&str] = &["off", "low", "medium", "high", "very_high", "ultra"];
/// Scene render resolution: Auto or an integer divisor of the surface. Same
/// names as the `settings.toml` values. See `context/lib/player_options.md` §4.
const RENDER_RESOLUTION_VALUES: &[&str] = &["auto", "native", "half", "third", "quarter"];

/// Seat counts span the monotonic `u16` seat namespace, not the join cap: held
/// seats can outnumber it.
const PLAYER_COUNT_RANGE: NumericRange = NumericRange {
    min: 0.0,
    max: u16::MAX as f32 + 1.0,
};

/// The entries that count the session's players: `connected`, `loading`,
/// `inPlay`, `down` and `reconnecting`, in that order.
pub const PLAYER_COUNT_SLOTS: [&str; 5] = [
    "session.playerCounts.connected",
    "session.playerCounts.loading",
    "session.playerCounts.inPlay",
    "session.playerCounts.down",
    "session.playerCounts.reconnecting",
];

const BUILTIN_ENGINE_STATE: &[EngineStateCatalogEntry<'static>] = &[
    // Accessibility preferences: engine-owned, readonly, always-live resolved
    // values, plus one `…FollowsSystem` source flag per OS-seedable field.
    // Client-local presentation; never replicated.
    // See `context/lib/player_options.md` §5.
    EngineStateCatalogEntry {
        wire_name: "accessibility.reduceMotion",
        sdk_path: &["accessibility", "reduceMotion"],
        value_type: EngineStateValueType::Boolean,
        default: EngineStateDefault::Boolean(false),
        range: None,
        persist: false,
        capability: EngineStateCapability::Readonly,
        network: ReplicationScope::None,
    },
    EngineStateCatalogEntry {
        wire_name: "accessibility.reduceMotionFollowsSystem",
        sdk_path: &["accessibility", "reduceMotionFollowsSystem"],
        value_type: EngineStateValueType::Boolean,
        default: EngineStateDefault::Boolean(true),
        range: None,
        persist: false,
        capability: EngineStateCapability::Readonly,
        network: ReplicationScope::None,
    },
    EngineStateCatalogEntry {
        wire_name: "accessibility.screenShakeScale",
        sdk_path: &["accessibility", "screenShakeScale"],
        value_type: EngineStateValueType::Number,
        default: EngineStateDefault::Number(1.0),
        range: Some(NumericRange { min: 0.0, max: 1.0 }),
        persist: false,
        capability: EngineStateCapability::Readonly,
        network: ReplicationScope::None,
    },
    EngineStateCatalogEntry {
        wire_name: "accessibility.holdTimingScale",
        sdk_path: &["accessibility", "holdTimingScale"],
        value_type: EngineStateValueType::Number,
        default: EngineStateDefault::Number(1.0),
        range: Some(NumericRange { min: 1.0, max: 3.0 }),
        persist: false,
        capability: EngineStateCapability::Readonly,
        network: ReplicationScope::None,
    },
    EngineStateCatalogEntry {
        wire_name: "accessibility.viewFeelScale",
        sdk_path: &["accessibility", "viewFeelScale"],
        value_type: EngineStateValueType::Number,
        default: EngineStateDefault::Number(1.0),
        range: Some(NumericRange { min: 0.0, max: 1.0 }),
        persist: false,
        capability: EngineStateCapability::Readonly,
        network: ReplicationScope::None,
    },
    EngineStateCatalogEntry {
        wire_name: "accessibility.flashLimiter",
        sdk_path: &["accessibility", "flashLimiter"],
        value_type: EngineStateValueType::Boolean,
        default: EngineStateDefault::Boolean(true),
        range: None,
        persist: false,
        capability: EngineStateCapability::Readonly,
        network: ReplicationScope::None,
    },
    EngineStateCatalogEntry {
        wire_name: "accessibility.masterVolume",
        sdk_path: &["accessibility", "masterVolume"],
        value_type: EngineStateValueType::Number,
        default: EngineStateDefault::Number(1.0),
        range: Some(NumericRange { min: 0.0, max: 1.0 }),
        persist: false,
        capability: EngineStateCapability::Readonly,
        network: ReplicationScope::None,
    },
    EngineStateCatalogEntry {
        wire_name: "accessibility.sfxVolume",
        sdk_path: &["accessibility", "sfxVolume"],
        value_type: EngineStateValueType::Number,
        default: EngineStateDefault::Number(1.0),
        range: Some(NumericRange { min: 0.0, max: 1.0 }),
        persist: false,
        capability: EngineStateCapability::Readonly,
        network: ReplicationScope::None,
    },
    EngineStateCatalogEntry {
        wire_name: "accessibility.musicVolume",
        sdk_path: &["accessibility", "musicVolume"],
        value_type: EngineStateValueType::Number,
        default: EngineStateDefault::Number(1.0),
        range: Some(NumericRange { min: 0.0, max: 1.0 }),
        persist: false,
        capability: EngineStateCapability::Readonly,
        network: ReplicationScope::None,
    },
    EngineStateCatalogEntry {
        wire_name: "accessibility.uiVolume",
        sdk_path: &["accessibility", "uiVolume"],
        value_type: EngineStateValueType::Number,
        default: EngineStateDefault::Number(1.0),
        range: Some(NumericRange { min: 0.0, max: 1.0 }),
        persist: false,
        capability: EngineStateCapability::Readonly,
        network: ReplicationScope::None,
    },
    EngineStateCatalogEntry {
        wire_name: "accessibility.monoAudio",
        sdk_path: &["accessibility", "monoAudio"],
        value_type: EngineStateValueType::Boolean,
        default: EngineStateDefault::Boolean(false),
        range: None,
        persist: false,
        capability: EngineStateCapability::Readonly,
        network: ReplicationScope::None,
    },
    EngineStateCatalogEntry {
        wire_name: "player.health",
        sdk_path: &["player", "health"],
        value_type: EngineStateValueType::Number,
        default: EngineStateDefault::None,
        range: None,
        persist: false,
        capability: EngineStateCapability::Readonly,
        // M15 Phase 3.5 Task 4: server-authoritative, sent only to the owning
        // accepted client. The Task 3 production path already projects each owned
        // pawn's `HealthComponent` per `(StateSlotId, owner_client_id)`; this flip
        // makes the slot replicate.
        network: ReplicationScope::OwnerPrivatePlayer,
    },
    EngineStateCatalogEntry {
        wire_name: "player.maxHealth",
        sdk_path: &["player", "maxHealth"],
        value_type: EngineStateValueType::Number,
        default: EngineStateDefault::None,
        range: Some(NumericRange {
            min: 1.0,
            max: f32::INFINITY,
        }),
        persist: false,
        capability: EngineStateCapability::Readonly,
        // M15 Phase 3.5 Task 4: owner-private, paired with `player.health`.
        network: ReplicationScope::OwnerPrivatePlayer,
    },
    EngineStateCatalogEntry {
        wire_name: "player.ammo",
        sdk_path: &["player", "ammo"],
        value_type: EngineStateValueType::Number,
        default: EngineStateDefault::None,
        range: Some(NumericRange {
            min: 0.0,
            max: f32::INFINITY,
        }),
        persist: false,
        capability: EngineStateCapability::Readonly,
        // Magazine state is server-authoritative and projected only to the pawn's owner.
        network: ReplicationScope::OwnerPrivatePlayer,
    },
    EngineStateCatalogEntry {
        wire_name: "player.ammoReserve",
        sdk_path: &["player", "ammoReserve"],
        value_type: EngineStateValueType::Number,
        default: EngineStateDefault::None,
        range: Some(NumericRange {
            min: 0.0,
            max: f32::INFINITY,
        }),
        persist: false,
        capability: EngineStateCapability::Readonly,
        // Reserve state is pawn-owned and projected only to that pawn's owner.
        network: ReplicationScope::OwnerPrivatePlayer,
    },
    EngineStateCatalogEntry {
        wire_name: "player.ammoReserveMax",
        sdk_path: &["player", "ammoReserveMax"],
        value_type: EngineStateValueType::Number,
        default: EngineStateDefault::None,
        range: Some(NumericRange {
            min: 0.0,
            max: f32::INFINITY,
        }),
        persist: false,
        capability: EngineStateCapability::Readonly,
        // Companion max for `player.ammoReserve`.
        network: ReplicationScope::OwnerPrivatePlayer,
    },
    EngineStateCatalogEntry {
        wire_name: "player.weaponFeed",
        sdk_path: &["player", "weaponFeed"],
        value_type: EngineStateValueType::Enum {
            values: WEAPON_FEED_KIND_NAMES,
        },
        default: EngineStateDefault::Enum("none"),
        range: None,
        persist: false,
        capability: EngineStateCapability::Readonly,
        // Which readout the weapon in hand uses; `none` for a resourceless
        // weapon or empty hands. Published locally on every role.
        network: ReplicationScope::None,
    },
    EngineStateCatalogEntry {
        wire_name: "player.action.kind",
        sdk_path: &["player", "action", "kind"],
        value_type: EngineStateValueType::Enum {
            values: ACTION_KIND_NAMES,
        },
        default: EngineStateDefault::Enum("none"),
        range: None,
        persist: false,
        capability: EngineStateCapability::Readonly,
        // What a press of `use` would do for the local player.
        network: ReplicationScope::None,
    },
    EngineStateCatalogEntry {
        wire_name: "player.action.item",
        sdk_path: &["player", "action", "item"],
        value_type: EngineStateValueType::String,
        default: EngineStateDefault::String(""),
        range: None,
        persist: false,
        capability: EngineStateCapability::Readonly,
        // Canonical name of the item that press would take.
        network: ReplicationScope::None,
    },
    EngineStateCatalogEntry {
        wire_name: "player.action.label",
        sdk_path: &["player", "action", "label"],
        value_type: EngineStateValueType::String,
        default: EngineStateDefault::String(""),
        range: None,
        persist: false,
        capability: EngineStateCapability::Readonly,
        // That item's `label`, or else its canonical name.
        network: ReplicationScope::None,
    },
    EngineStateCatalogEntry {
        wire_name: "player.action.trades",
        sdk_path: &["player", "action", "trades"],
        value_type: EngineStateValueType::Boolean,
        default: EngineStateDefault::Boolean(false),
        range: None,
        persist: false,
        capability: EngineStateCapability::Readonly,
        // The press would cost the weapon in hand.
        network: ReplicationScope::None,
    },
    EngineStateCatalogEntry {
        wire_name: "player.action.price",
        sdk_path: &["player", "action", "price"],
        value_type: EngineStateValueType::Number,
        default: EngineStateDefault::Number(0.0),
        range: None,
        persist: false,
        capability: EngineStateCapability::Readonly,
        // What that item costs; 0 when it is free.
        network: ReplicationScope::None,
    },
    EngineStateCatalogEntry {
        wire_name: "player.action.priceResource",
        sdk_path: &["player", "action", "priceResource"],
        value_type: EngineStateValueType::String,
        default: EngineStateDefault::String(""),
        range: None,
        persist: false,
        capability: EngineStateCapability::Readonly,
        // Name of the resource the price is in.
        network: ReplicationScope::None,
    },
    EngineStateCatalogEntry {
        wire_name: "player.trade.available",
        sdk_path: &["player", "trade", "available"],
        value_type: EngineStateValueType::Boolean,
        default: EngineStateDefault::Boolean(false),
        range: None,
        persist: false,
        capability: EngineStateCapability::Readonly,
        // `trade_wieldable` would give up the weapon in hand for another.
        network: ReplicationScope::None,
    },
    EngineStateCatalogEntry {
        wire_name: "player.trade.label",
        sdk_path: &["player", "trade", "label"],
        value_type: EngineStateValueType::String,
        default: EngineStateDefault::String(""),
        range: None,
        persist: false,
        capability: EngineStateCapability::Readonly,
        // That weapon's `label`, or else its canonical name.
        network: ReplicationScope::None,
    },
    EngineStateCatalogEntry {
        wire_name: "player.trade.price",
        sdk_path: &["player", "trade", "price"],
        value_type: EngineStateValueType::Number,
        default: EngineStateDefault::Number(0.0),
        range: None,
        persist: false,
        capability: EngineStateCapability::Readonly,
        // What that weapon costs; 0 when it is free.
        network: ReplicationScope::None,
    },
    EngineStateCatalogEntry {
        wire_name: "player.trade.priceResource",
        sdk_path: &["player", "trade", "priceResource"],
        value_type: EngineStateValueType::String,
        default: EngineStateDefault::String(""),
        range: None,
        persist: false,
        capability: EngineStateCapability::Readonly,
        // Name of the resource the price is in.
        network: ReplicationScope::None,
    },
    EngineStateCatalogEntry {
        wire_name: "player.assistAvailable",
        sdk_path: &["player", "assistAvailable"],
        value_type: EngineStateValueType::Boolean,
        default: EngineStateDefault::Boolean(false),
        range: None,
        persist: false,
        capability: EngineStateCapability::Readonly,
        // A teammate is in reach of the local player to revive.
        network: ReplicationScope::None,
    },
    EngineStateCatalogEntry {
        wire_name: "player.weaponSlots.current",
        sdk_path: &["player", "weaponSlots", "current"],
        value_type: EngineStateValueType::Number,
        default: EngineStateDefault::Number(0.0),
        range: Some(NumericRange {
            min: 0.0,
            max: 64.0,
        }),
        persist: false,
        capability: EngineStateCapability::Readonly,
        // Occupied wieldable slots (excluding quick melee).
        network: ReplicationScope::OwnerPrivatePlayer,
    },
    EngineStateCatalogEntry {
        wire_name: "player.weaponSlots.max",
        sdk_path: &["player", "weaponSlots", "max"],
        value_type: EngineStateValueType::Number,
        default: EngineStateDefault::Number(10.0),
        range: Some(NumericRange {
            min: 1.0,
            max: 64.0,
        }),
        persist: false,
        capability: EngineStateCapability::Readonly,
        // Effective wieldable slot limit (`inventory.slots`).
        network: ReplicationScope::OwnerPrivatePlayer,
    },
    EngineStateCatalogEntry {
        wire_name: "player.heat",
        sdk_path: &["player", "heat"],
        value_type: EngineStateValueType::Number,
        default: EngineStateDefault::None,
        range: Some(NumericRange {
            min: 0.0,
            max: f32::INFINITY,
        }),
        persist: false,
        capability: EngineStateCapability::Readonly,
        // Active heat weapon's heat; absent for any other kind.
        network: ReplicationScope::OwnerPrivatePlayer,
    },
    EngineStateCatalogEntry {
        wire_name: "player.overheatAt",
        sdk_path: &["player", "overheatAt"],
        value_type: EngineStateValueType::Number,
        default: EngineStateDefault::None,
        range: Some(NumericRange {
            min: 0.0,
            max: f32::INFINITY,
        }),
        persist: false,
        capability: EngineStateCapability::Readonly,
        // Companion max for `player.heat`.
        network: ReplicationScope::OwnerPrivatePlayer,
    },
    EngineStateCatalogEntry {
        wire_name: "player.overheated",
        sdk_path: &["player", "overheated"],
        value_type: EngineStateValueType::Boolean,
        default: EngineStateDefault::Boolean(false),
        range: None,
        persist: false,
        capability: EngineStateCapability::Readonly,
        // Overheat latch of the active heat weapon; false for any other kind.
        network: ReplicationScope::OwnerPrivatePlayer,
    },
    EngineStateCatalogEntry {
        wire_name: "player.reloadActive",
        sdk_path: &["player", "reloadActive"],
        value_type: EngineStateValueType::Boolean,
        default: EngineStateDefault::Boolean(false),
        range: None,
        persist: false,
        capability: EngineStateCapability::Readonly,
        // Engine-owned whole-reload activity stays true across per-shell boundaries.
        network: ReplicationScope::OwnerPrivatePlayer,
    },
    EngineStateCatalogEntry {
        wire_name: "player.reloadProgress",
        sdk_path: &["player", "reloadProgress"],
        value_type: EngineStateValueType::Number,
        default: EngineStateDefault::Number(0.0),
        range: Some(NumericRange { min: 0.0, max: 1.0 }),
        persist: false,
        capability: EngineStateCapability::Readonly,
        // Engine-owned progress is the current reload step's meter under the same projection.
        network: ReplicationScope::OwnerPrivatePlayer,
    },
    EngineStateCatalogEntry {
        wire_name: "player.spread",
        sdk_path: &["player", "spread"],
        value_type: EngineStateValueType::Number,
        default: EngineStateDefault::Number(0.0),
        range: Some(NumericRange {
            min: 0.0,
            max: MAX_EFFECTIVE_SPREAD_DEGREES,
        }),
        persist: false,
        capability: EngineStateCapability::Readonly,
        // Each machine predicts and publishes its own active weapon's spread.
        network: ReplicationScope::None,
    },
    EngineStateCatalogEntry {
        wire_name: "player.weaponCharging",
        sdk_path: &["player", "weaponCharging"],
        value_type: EngineStateValueType::Boolean,
        default: EngineStateDefault::Boolean(false),
        range: None,
        persist: false,
        capability: EngineStateCapability::Readonly,
        // Active-instance predicted charge is local presentation on every role.
        network: ReplicationScope::None,
    },
    EngineStateCatalogEntry {
        wire_name: "player.weaponChargeProgress",
        sdk_path: &["player", "weaponChargeProgress"],
        value_type: EngineStateValueType::Number,
        default: EngineStateDefault::Number(0.0),
        range: Some(NumericRange { min: 0.0, max: 1.0 }),
        persist: false,
        capability: EngineStateCapability::Readonly,
        // Normalized fixed-tick progress; independent of cell resource charge.
        network: ReplicationScope::None,
    },
    EngineStateCatalogEntry {
        wire_name: "player.weaponCooldownMs",
        sdk_path: &["player", "weaponCooldownMs"],
        value_type: EngineStateValueType::Number,
        default: EngineStateDefault::None,
        range: Some(NumericRange {
            min: 0.0,
            max: f32::INFINITY,
        }),
        persist: false,
        capability: EngineStateCapability::Readonly,
        // Owner-private cooldown projects the active Inventory sibling's
        // WeaponComponent.
        network: ReplicationScope::OwnerPrivatePlayer,
    },
    EngineStateCatalogEntry {
        wire_name: "player.swimming",
        sdk_path: &["player", "swimming"],
        value_type: EngineStateValueType::Boolean,
        default: EngineStateDefault::Boolean(false),
        range: None,
        persist: false,
        capability: EngineStateCapability::Readonly,
        // Whether the pawn's movement state is `Swim`; host-authoritative.
        network: ReplicationScope::OwnerPrivatePlayer,
    },
    EngineStateCatalogEntry {
        wire_name: "player.immersion",
        sdk_path: &["player", "immersion"],
        value_type: EngineStateValueType::Number,
        default: EngineStateDefault::Number(0.0),
        range: Some(NumericRange { min: 0.0, max: 1.0 }),
        persist: false,
        capability: EngineStateCapability::Readonly,
        // The last authoritative movement tick's resolved immersion, from the
        // pawn's output-only immersion component; 0 when dry.
        network: ReplicationScope::OwnerPrivatePlayer,
    },
    EngineStateCatalogEntry {
        wire_name: "player.lifeStateMs",
        sdk_path: &["player", "lifeStateMs"],
        value_type: EngineStateValueType::Number,
        default: EngineStateDefault::Number(0.0),
        range: Some(NumericRange {
            min: 0.0,
            max: f32::INFINITY,
        }),
        persist: false,
        capability: EngineStateCapability::Readonly,
        network: ReplicationScope::OwnerPrivatePlayer,
    },
    EngineStateCatalogEntry {
        wire_name: "player.assistProgress",
        sdk_path: &["player", "assistProgress"],
        value_type: EngineStateValueType::Number,
        default: EngineStateDefault::Number(0.0),
        range: Some(NumericRange { min: 0.0, max: 1.0 }),
        persist: false,
        capability: EngineStateCapability::Readonly,
        // The pawn's assist progress as helper, written by the host
        // accumulator every tick.
        network: ReplicationScope::OwnerPrivatePlayer,
    },
    EngineStateCatalogEntry {
        wire_name: "player.assistReceivedProgress",
        sdk_path: &["player", "assistReceivedProgress"],
        value_type: EngineStateValueType::Number,
        default: EngineStateDefault::Number(0.0),
        range: Some(NumericRange { min: 0.0, max: 1.0 }),
        persist: false,
        capability: EngineStateCapability::Readonly,
        // The highest progress among the pawn's helpers; 0 while its state
        // declares no `assistable`.
        network: ReplicationScope::OwnerPrivatePlayer,
    },
    EngineStateCatalogEntry {
        wire_name: "player.attackMode",
        sdk_path: &["player", "attackMode"],
        value_type: EngineStateValueType::Number,
        default: EngineStateDefault::Number(0.0),
        range: None,
        persist: false,
        capability: EngineStateCapability::Readonly,
        // The active weapon's applied mode as its game-wide interned number;
        // 0 for an empty hand or a modeless weapon. Opaque: compare through
        // `attackMode.is(mode)`.
        network: ReplicationScope::OwnerPrivatePlayer,
    },
    EngineStateCatalogEntry {
        wire_name: "player.lifeState",
        sdk_path: &["player", "lifeState"],
        value_type: EngineStateValueType::String,
        default: EngineStateDefault::String(""),
        range: None,
        persist: false,
        capability: EngineStateCapability::Readonly,
        network: ReplicationScope::None,
    },
    EngineStateCatalogEntry {
        wire_name: "player.weapon.current",
        sdk_path: &["player", "weapon", "current"],
        value_type: EngineStateValueType::String,
        default: EngineStateDefault::String(""),
        range: None,
        persist: false,
        capability: EngineStateCapability::Readonly,
        // The locally-owned inventory is authoritative for switching on every role.
        network: ReplicationScope::None,
    },
    EngineStateCatalogEntry {
        wire_name: "player.weapon.pending",
        sdk_path: &["player", "weapon", "pending"],
        value_type: EngineStateValueType::String,
        // Task 7 supplies the input-cursor producer. Keep the display value empty
        // until that local producer is attached.
        default: EngineStateDefault::String(""),
        range: None,
        persist: false,
        capability: EngineStateCapability::Readonly,
        network: ReplicationScope::None,
    },
    EngineStateCatalogEntry {
        wire_name: "player.weapon.switching",
        sdk_path: &["player", "weapon", "switching"],
        value_type: EngineStateValueType::Boolean,
        default: EngineStateDefault::Boolean(false),
        range: None,
        persist: false,
        capability: EngineStateCapability::Readonly,
        network: ReplicationScope::None,
    },
    // The active weapon's applied attack mode as local facts: its name, its
    // 1-based list position (0 with none) and its label. Derived on every role
    // from the local instance, so the owner sees its prediction at once.
    EngineStateCatalogEntry {
        wire_name: "player.weapon.mode",
        sdk_path: &["player", "weapon", "mode"],
        value_type: EngineStateValueType::String,
        default: EngineStateDefault::String(""),
        range: None,
        persist: false,
        capability: EngineStateCapability::Readonly,
        network: ReplicationScope::None,
    },
    EngineStateCatalogEntry {
        wire_name: "player.weapon.modeIndex",
        sdk_path: &["player", "weapon", "modeIndex"],
        value_type: EngineStateValueType::Number,
        default: EngineStateDefault::Number(0.0),
        range: None,
        persist: false,
        capability: EngineStateCapability::Readonly,
        network: ReplicationScope::None,
    },
    EngineStateCatalogEntry {
        wire_name: "player.weapon.modeLabel",
        sdk_path: &["player", "weapon", "modeLabel"],
        value_type: EngineStateValueType::String,
        default: EngineStateDefault::String(""),
        range: None,
        persist: false,
        capability: EngineStateCapability::Readonly,
        network: ReplicationScope::None,
    },
    EngineStateCatalogEntry {
        wire_name: "saves.character",
        sdk_path: &["saves", "character"],
        value_type: EngineStateValueType::Number,
        // The selected character slot, or -1 for none. Engine-written from
        // the mod's save directory, never from player options.
        default: EngineStateDefault::Number(-1.0),
        range: Some(NumericRange {
            min: -1.0,
            max: crate::engine_state_collections::SAVE_SLOT_CAPACITY as f32 - 1.0,
        }),
        persist: false,
        capability: EngineStateCapability::Readonly,
        network: ReplicationScope::None,
    },
    EngineStateCatalogEntry {
        wire_name: "saves.run",
        sdk_path: &["saves", "run"],
        value_type: EngineStateValueType::Number,
        // The selected run slot, or -1 for none.
        default: EngineStateDefault::Number(-1.0),
        range: Some(NumericRange {
            min: -1.0,
            max: crate::engine_state_collections::SAVE_SLOT_CAPACITY as f32 - 1.0,
        }),
        persist: false,
        capability: EngineStateCapability::Readonly,
        network: ReplicationScope::None,
    },
    EngineStateCatalogEntry {
        wire_name: "session.openSeats",
        sdk_path: &["session", "openSeats"],
        value_type: EngineStateValueType::Number,
        // Absence keeps the presentation hidden until an admitted client receives
        // its first roster publication.
        default: EngineStateDefault::None,
        range: Some(NumericRange {
            min: 0.0,
            max: u16::MAX as f32 + 1.0,
        }),
        persist: false,
        capability: EngineStateCapability::Readonly,
        // Control-message intake owns this client-local projection. Replicating it
        // as a state slot would create a second roster transport path.
        network: ReplicationScope::None,
    },
    EngineStateCatalogEntry {
        wire_name: "session.hostAddress",
        sdk_path: &["session", "hostAddress"],
        value_type: EngineStateValueType::String,
        // `ip:port` a player dials to join this listen host; empty unless
        // `session.hosting`. Data, not copy: content supplies the wording.
        default: EngineStateDefault::String(""),
        range: None,
        persist: false,
        capability: EngineStateCapability::Readonly,
        // Clients already know the address they dialed, so it never replicates.
        network: ReplicationScope::None,
    },
    EngineStateCatalogEntry {
        wire_name: "session.hosting",
        sdk_path: &["session", "hosting"],
        value_type: EngineStateValueType::Boolean,
        // True only on a live listen host; the predicate a host-address row
        // shows under.
        default: EngineStateDefault::Boolean(false),
        range: None,
        persist: false,
        capability: EngineStateCapability::Readonly,
        network: ReplicationScope::None,
    },
    EngineStateCatalogEntry {
        wire_name: "session.passwordProtected",
        sdk_path: &["session", "passwordProtected"],
        value_type: EngineStateValueType::Boolean,
        // True only on a live listen host whose run challenges joiners for a
        // password, since `session.hostPassword` empties once hosting starts.
        default: EngineStateDefault::Boolean(false),
        range: None,
        persist: false,
        capability: EngineStateCapability::Readonly,
        network: ReplicationScope::None,
    },
    EngineStateCatalogEntry {
        wire_name: "session.joinAddress",
        sdk_path: &["session", "joinAddress"],
        value_type: EngineStateValueType::String,
        // The address the next `joinSession` dials: IPv4, port optional.
        // Seeded at boot from the address last admitted.
        default: EngineStateDefault::String(""),
        range: None,
        persist: false,
        capability: EngineStateCapability::Writable,
        network: ReplicationScope::None,
    },
    EngineStateCatalogEntry {
        wire_name: "session.hostPassword",
        sdk_path: &["session", "hostPassword"],
        value_type: EngineStateValueType::String,
        // The password the next `hostSession` challenges joiners for; empty
        // hosts without one. Never replicated, persisted or logged; cleared
        // once hosting starts.
        default: EngineStateDefault::String(""),
        range: None,
        persist: false,
        capability: EngineStateCapability::Writable,
        network: ReplicationScope::None,
    },
    EngineStateCatalogEntry {
        wire_name: "session.joinPassword",
        sdk_path: &["session", "joinPassword"],
        value_type: EngineStateValueType::String,
        // The password the next `joinSession` answers a challenge with. Never
        // replicated, persisted or logged; cleared once a host admits the
        // join, kept through every ending before that.
        default: EngineStateDefault::String(""),
        range: None,
        persist: false,
        capability: EngineStateCapability::Writable,
        network: ReplicationScope::None,
    },
    EngineStateCatalogEntry {
        wire_name: "session.connection",
        sdk_path: &["session", "connection"],
        value_type: EngineStateValueType::Enum {
            values: SESSION_CONNECTION_VALUES,
        },
        // This machine's place in a session it joins. A host reads
        // `session.hosting`.
        default: EngineStateDefault::Enum("offline"),
        range: None,
        persist: false,
        capability: EngineStateCapability::Readonly,
        network: ReplicationScope::None,
    },
    EngineStateCatalogEntry {
        wire_name: "session.waitReason",
        sdk_path: &["session", "waitReason"],
        value_type: EngineStateValueType::Enum {
            values: SESSION_WAIT_REASON_VALUES,
        },
        // While `waiting`: `host`, `modDiffers` or `levelDiffers`; else empty.
        // Append-only data; content supplies the wording.
        default: EngineStateDefault::Enum(""),
        range: None,
        persist: false,
        capability: EngineStateCapability::Readonly,
        network: ReplicationScope::None,
    },
    EngineStateCatalogEntry {
        wire_name: "session.endCause",
        sdk_path: &["session", "endCause"],
        value_type: EngineStateValueType::Enum {
            values: SESSION_END_CAUSE_VALUES,
        },
        // Why the last session or attempt ended; empty until one does and
        // again once the next host or join starts. Append-only data.
        default: EngineStateDefault::Enum(""),
        range: None,
        persist: false,
        capability: EngineStateCapability::Readonly,
        network: ReplicationScope::None,
    },
    EngineStateCatalogEntry {
        wire_name: "session.playerCounts.connected",
        sdk_path: &["session", "playerCounts", "connected"],
        value_type: EngineStateValueType::Number,
        // Seats loading, in play or down: every connected seat.
        // Host-computed each authoritative tick; 0 with no session level.
        default: EngineStateDefault::Number(0.0),
        range: Some(PLAYER_COUNT_RANGE),
        persist: false,
        capability: EngineStateCapability::Readonly,
        network: ReplicationScope::SharedGlobal,
    },
    EngineStateCatalogEntry {
        wire_name: "session.playerCounts.loading",
        sdk_path: &["session", "playerCounts", "loading"],
        value_type: EngineStateValueType::Number,
        // Connected seats with no live pawn a trigger stage has captured.
        // Host-computed each authoritative tick; 0 with no session level.
        default: EngineStateDefault::Number(0.0),
        range: Some(PLAYER_COUNT_RANGE),
        persist: false,
        capability: EngineStateCapability::Readonly,
        network: ReplicationScope::SharedGlobal,
    },
    EngineStateCatalogEntry {
        wire_name: "session.playerCounts.inPlay",
        sdk_path: &["session", "playerCounts", "inPlay"],
        value_type: EngineStateValueType::Number,
        // Seats whose live pawn the effective occupancy rule counts.
        // Host-computed each authoritative tick; 0 with no session level.
        default: EngineStateDefault::Number(0.0),
        range: Some(PLAYER_COUNT_RANGE),
        persist: false,
        capability: EngineStateCapability::Readonly,
        network: ReplicationScope::SharedGlobal,
    },
    EngineStateCatalogEntry {
        wire_name: "session.playerCounts.down",
        sdk_path: &["session", "playerCounts", "down"],
        value_type: EngineStateValueType::Number,
        // Seats whose live pawn the effective occupancy rule does not count.
        // Host-computed each authoritative tick; 0 with no session level.
        default: EngineStateDefault::Number(0.0),
        range: Some(PLAYER_COUNT_RANGE),
        persist: false,
        capability: EngineStateCapability::Readonly,
        network: ReplicationScope::SharedGlobal,
    },
    EngineStateCatalogEntry {
        wire_name: "session.playerCounts.reconnecting",
        sdk_path: &["session", "playerCounts", "reconnecting"],
        value_type: EngineStateValueType::Number,
        // Remote seats held after a disconnect.
        // Host-computed each authoritative tick; 0 with no session level.
        default: EngineStateDefault::Number(0.0),
        range: Some(PLAYER_COUNT_RANGE),
        persist: false,
        capability: EngineStateCapability::Readonly,
        network: ReplicationScope::SharedGlobal,
    },
    EngineStateCatalogEntry {
        wire_name: "screen.flash",
        sdk_path: &["screen", "flash"],
        value_type: EngineStateValueType::Array,
        default: EngineStateDefault::Array(&[0.0, 0.0, 0.0, 0.0]),
        range: None,
        persist: false,
        capability: EngineStateCapability::Readonly,
        network: ReplicationScope::None,
    },
    EngineStateCatalogEntry {
        wire_name: "screen.vignette",
        sdk_path: &["screen", "vignette"],
        value_type: EngineStateValueType::Array,
        default: EngineStateDefault::Array(&[0.0, 0.0, 0.0, 0.0]),
        range: None,
        persist: false,
        capability: EngineStateCapability::Readonly,
        network: ReplicationScope::None,
    },
    EngineStateCatalogEntry {
        wire_name: "screen.shake",
        sdk_path: &["screen", "shake"],
        value_type: EngineStateValueType::Array,
        default: EngineStateDefault::Array(&[0.0, 0.0]),
        range: None,
        persist: false,
        capability: EngineStateCapability::Readonly,
        network: ReplicationScope::None,
    },
    EngineStateCatalogEntry {
        wire_name: "input.mode",
        sdk_path: &["input", "mode"],
        value_type: EngineStateValueType::Enum {
            values: INPUT_MODE_VALUES,
        },
        default: EngineStateDefault::Enum("focus"),
        range: None,
        persist: false,
        capability: EngineStateCapability::Readonly,
        network: ReplicationScope::None,
    },
    EngineStateCatalogEntry {
        wire_name: "options.mouseSensitivity",
        sdk_path: &["options", "mouseSensitivity"],
        value_type: EngineStateValueType::Number,
        default: EngineStateDefault::Number(0.002),
        range: Some(NumericRange {
            min: f32::MIN_POSITIVE,
            max: f32::MAX,
        }),
        persist: false,
        capability: EngineStateCapability::Writable,
        network: ReplicationScope::None,
    },
    EngineStateCatalogEntry {
        wire_name: "options.invertY",
        sdk_path: &["options", "invertY"],
        value_type: EngineStateValueType::Boolean,
        default: EngineStateDefault::Boolean(false),
        range: None,
        persist: false,
        capability: EngineStateCapability::Writable,
        network: ReplicationScope::None,
    },
    EngineStateCatalogEntry {
        wire_name: "options.viewFeelScale",
        sdk_path: &["options", "viewFeelScale"],
        value_type: EngineStateValueType::Number,
        default: EngineStateDefault::Number(1.0),
        range: Some(NumericRange { min: 0.0, max: 1.0 }),
        persist: false,
        capability: EngineStateCapability::Writable,
        network: ReplicationScope::None,
    },
    EngineStateCatalogEntry {
        wire_name: "options.crouchMode",
        sdk_path: &["options", "crouchMode"],
        value_type: EngineStateValueType::Enum {
            values: CROUCH_MODE_VALUES,
        },
        default: EngineStateDefault::Enum("hold"),
        range: None,
        persist: false,
        capability: EngineStateCapability::Writable,
        network: ReplicationScope::None,
    },
    EngineStateCatalogEntry {
        wire_name: "options.sprintMode",
        sdk_path: &["options", "sprintMode"],
        value_type: EngineStateValueType::Enum {
            values: SPRINT_MODE_VALUES,
        },
        default: EngineStateDefault::Enum("hold"),
        range: None,
        persist: false,
        capability: EngineStateCapability::Writable,
        network: ReplicationScope::None,
    },
    EngineStateCatalogEntry {
        wire_name: "options.gamepadLookSensitivity",
        sdk_path: &["options", "gamepadLookSensitivity"],
        value_type: EngineStateValueType::Number,
        default: EngineStateDefault::Number(2.5),
        range: Some(NumericRange { min: 0.5, max: 8.0 }),
        persist: false,
        capability: EngineStateCapability::Writable,
        network: ReplicationScope::None,
    },
    EngineStateCatalogEntry {
        wire_name: "options.gamepadLookDeadZone",
        sdk_path: &["options", "gamepadLookDeadZone"],
        value_type: EngineStateValueType::Number,
        default: EngineStateDefault::Number(0.15),
        range: Some(NumericRange { min: 0.0, max: 0.5 }),
        persist: false,
        capability: EngineStateCapability::Writable,
        network: ReplicationScope::None,
    },
    EngineStateCatalogEntry {
        wire_name: "options.gamepadInvertY",
        sdk_path: &["options", "gamepadInvertY"],
        value_type: EngineStateValueType::Boolean,
        default: EngineStateDefault::Boolean(false),
        range: None,
        persist: false,
        capability: EngineStateCapability::Writable,
        network: ReplicationScope::None,
    },
    EngineStateCatalogEntry {
        wire_name: "options.swapConfirmCancel",
        sdk_path: &["options", "swapConfirmCancel"],
        value_type: EngineStateValueType::Boolean,
        default: EngineStateDefault::Boolean(false),
        range: None,
        persist: false,
        capability: EngineStateCapability::Writable,
        network: ReplicationScope::None,
    },
    EngineStateCatalogEntry {
        wire_name: "options.shadowQuality",
        sdk_path: &["options", "shadowQuality"],
        value_type: EngineStateValueType::Enum {
            values: QUALITY_VALUES,
        },
        default: EngineStateDefault::Enum("high"),
        range: None,
        persist: false,
        capability: EngineStateCapability::Writable,
        network: ReplicationScope::None,
    },
    EngineStateCatalogEntry {
        wire_name: "options.fogQuality",
        sdk_path: &["options", "fogQuality"],
        value_type: EngineStateValueType::Enum {
            values: QUALITY_VALUES,
        },
        default: EngineStateDefault::Enum("medium"),
        range: None,
        persist: false,
        capability: EngineStateCapability::Writable,
        network: ReplicationScope::None,
    },
    EngineStateCatalogEntry {
        wire_name: "options.surfaceDepthQuality",
        sdk_path: &["options", "surfaceDepthQuality"],
        value_type: EngineStateValueType::Enum {
            values: SURFACE_DEPTH_QUALITY_VALUES,
        },
        default: EngineStateDefault::Enum("on"),
        range: None,
        persist: false,
        capability: EngineStateCapability::Writable,
        network: ReplicationScope::None,
    },
    EngineStateCatalogEntry {
        wire_name: "options.reflectionQuality",
        sdk_path: &["options", "reflectionQuality"],
        value_type: EngineStateValueType::Enum {
            values: REFLECTION_QUALITY_VALUES,
        },
        default: EngineStateDefault::Enum("high"),
        range: None,
        persist: false,
        capability: EngineStateCapability::Writable,
        network: ReplicationScope::None,
    },
    EngineStateCatalogEntry {
        wire_name: "options.particleQuality",
        sdk_path: &["options", "particleQuality"],
        value_type: EngineStateValueType::Enum {
            values: QUALITY_VALUES,
        },
        default: EngineStateDefault::Enum("high"),
        range: None,
        persist: false,
        capability: EngineStateCapability::Writable,
        network: ReplicationScope::None,
    },
    EngineStateCatalogEntry {
        wire_name: "options.windowMode",
        sdk_path: &["options", "windowMode"],
        value_type: EngineStateValueType::Enum {
            values: &["windowed", "borderless", "exclusive"],
        },
        default: EngineStateDefault::Enum("windowed"),
        range: None,
        persist: false,
        capability: EngineStateCapability::Writable,
        network: ReplicationScope::None,
    },
    EngineStateCatalogEntry {
        wire_name: "window.displayModeCanApply",
        sdk_path: &["window", "displayModeCanApply"],
        value_type: EngineStateValueType::Boolean,
        default: EngineStateDefault::Boolean(false),
        range: None,
        persist: false,
        capability: EngineStateCapability::Readonly,
        network: ReplicationScope::None,
    },
    EngineStateCatalogEntry {
        wire_name: "window.displayModeWidth",
        sdk_path: &["window", "displayModeWidth"],
        value_type: EngineStateValueType::Number,
        default: EngineStateDefault::Number(0.0),
        range: None,
        persist: false,
        capability: EngineStateCapability::Readonly,
        network: ReplicationScope::None,
    },
    EngineStateCatalogEntry {
        wire_name: "window.displayModeHeight",
        sdk_path: &["window", "displayModeHeight"],
        value_type: EngineStateValueType::Number,
        default: EngineStateDefault::Number(0.0),
        range: None,
        persist: false,
        capability: EngineStateCapability::Readonly,
        network: ReplicationScope::None,
    },
    EngineStateCatalogEntry {
        wire_name: "window.displayModeRefreshHz",
        sdk_path: &["window", "displayModeRefreshHz"],
        value_type: EngineStateValueType::Number,
        default: EngineStateDefault::Number(0.0),
        range: None,
        persist: false,
        capability: EngineStateCapability::Readonly,
        network: ReplicationScope::None,
    },
    EngineStateCatalogEntry {
        wire_name: "window.displayModeBitDepth",
        sdk_path: &["window", "displayModeBitDepth"],
        value_type: EngineStateValueType::Number,
        default: EngineStateDefault::Number(0.0),
        range: None,
        persist: false,
        capability: EngineStateCapability::Readonly,
        network: ReplicationScope::None,
    },
    EngineStateCatalogEntry {
        wire_name: "window.displayModeMonitor",
        sdk_path: &["window", "displayModeMonitor"],
        value_type: EngineStateValueType::String,
        default: EngineStateDefault::String(""),
        range: None,
        persist: false,
        capability: EngineStateCapability::Readonly,
        network: ReplicationScope::None,
    },
    EngineStateCatalogEntry {
        wire_name: "window.displayModeRevertSeconds",
        sdk_path: &["window", "displayModeRevertSeconds"],
        value_type: EngineStateValueType::Number,
        default: EngineStateDefault::Number(0.0),
        range: None,
        persist: false,
        capability: EngineStateCapability::Readonly,
        network: ReplicationScope::None,
    },
    EngineStateCatalogEntry {
        wire_name: "options.renderResolution",
        sdk_path: &["options", "renderResolution"],
        value_type: EngineStateValueType::Enum {
            values: RENDER_RESOLUTION_VALUES,
        },
        default: EngineStateDefault::Enum("auto"),
        range: None,
        persist: false,
        capability: EngineStateCapability::Writable,
        network: ReplicationScope::None,
    },
    // Accessibility working copies. The flash limiter has none: only the
    // engine panel changes it.
    EngineStateCatalogEntry {
        wire_name: "options.reduceMotion",
        sdk_path: &["options", "reduceMotion"],
        value_type: EngineStateValueType::Boolean,
        default: EngineStateDefault::Boolean(false),
        range: None,
        persist: false,
        capability: EngineStateCapability::Writable,
        network: ReplicationScope::None,
    },
    EngineStateCatalogEntry {
        wire_name: "options.screenShakeScale",
        sdk_path: &["options", "screenShakeScale"],
        value_type: EngineStateValueType::Number,
        default: EngineStateDefault::Number(1.0),
        range: Some(NumericRange { min: 0.0, max: 1.0 }),
        persist: false,
        capability: EngineStateCapability::Writable,
        network: ReplicationScope::None,
    },
    EngineStateCatalogEntry {
        wire_name: "options.holdTimingScale",
        sdk_path: &["options", "holdTimingScale"],
        value_type: EngineStateValueType::Number,
        default: EngineStateDefault::Number(1.0),
        range: Some(NumericRange { min: 1.0, max: 3.0 }),
        persist: false,
        capability: EngineStateCapability::Writable,
        network: ReplicationScope::None,
    },
    EngineStateCatalogEntry {
        wire_name: "options.masterVolume",
        sdk_path: &["options", "masterVolume"],
        value_type: EngineStateValueType::Number,
        default: EngineStateDefault::Number(1.0),
        range: Some(NumericRange { min: 0.0, max: 1.0 }),
        persist: false,
        capability: EngineStateCapability::Writable,
        network: ReplicationScope::None,
    },
    EngineStateCatalogEntry {
        wire_name: "options.sfxVolume",
        sdk_path: &["options", "sfxVolume"],
        value_type: EngineStateValueType::Number,
        default: EngineStateDefault::Number(1.0),
        range: Some(NumericRange { min: 0.0, max: 1.0 }),
        persist: false,
        capability: EngineStateCapability::Writable,
        network: ReplicationScope::None,
    },
    EngineStateCatalogEntry {
        wire_name: "options.musicVolume",
        sdk_path: &["options", "musicVolume"],
        value_type: EngineStateValueType::Number,
        default: EngineStateDefault::Number(1.0),
        range: Some(NumericRange { min: 0.0, max: 1.0 }),
        persist: false,
        capability: EngineStateCapability::Writable,
        network: ReplicationScope::None,
    },
    EngineStateCatalogEntry {
        wire_name: "options.uiVolume",
        sdk_path: &["options", "uiVolume"],
        value_type: EngineStateValueType::Number,
        default: EngineStateDefault::Number(1.0),
        range: Some(NumericRange { min: 0.0, max: 1.0 }),
        persist: false,
        capability: EngineStateCapability::Writable,
        network: ReplicationScope::None,
    },
    EngineStateCatalogEntry {
        wire_name: "options.monoAudio",
        sdk_path: &["options", "monoAudio"],
        value_type: EngineStateValueType::Boolean,
        default: EngineStateDefault::Boolean(false),
        range: None,
        persist: false,
        capability: EngineStateCapability::Writable,
        network: ReplicationScope::None,
    },
    // Level-load presentation: written by the app while a level loads and
    // reset to these defaults when the load ends. Client-local; never
    // replicated or persisted.
    EngineStateCatalogEntry {
        wire_name: "loading.progress",
        sdk_path: &["loading", "progress"],
        value_type: EngineStateValueType::Number,
        default: EngineStateDefault::Number(0.0),
        range: Some(NumericRange { min: 0.0, max: 1.0 }),
        persist: false,
        capability: EngineStateCapability::Readonly,
        network: ReplicationScope::None,
    },
    EngineStateCatalogEntry {
        wire_name: "loading.levelName",
        sdk_path: &["loading", "levelName"],
        value_type: EngineStateValueType::String,
        default: EngineStateDefault::String(""),
        range: None,
        persist: false,
        capability: EngineStateCapability::Readonly,
        network: ReplicationScope::None,
    },
    EngineStateCatalogEntry {
        wire_name: TEXT_ENTRY_SLOT,
        sdk_path: &["ui", "textEntry"],
        value_type: EngineStateValueType::String,
        default: EngineStateDefault::String(""),
        range: None,
        persist: false,
        capability: EngineStateCapability::Writable,
        network: ReplicationScope::None,
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: EngineStateCatalogEntry<'static> = EngineStateCatalogEntry {
        wire_name: "alpha.value",
        sdk_path: &["alpha", "value"],
        value_type: EngineStateValueType::Number,
        default: EngineStateDefault::None,
        range: None,
        persist: false,
        capability: EngineStateCapability::Readonly,
        network: ReplicationScope::None,
    };

    fn entry(
        wire_name: &'static str,
        sdk_path: &'static [&'static str],
    ) -> EngineStateCatalogEntry<'static> {
        EngineStateCatalogEntry {
            wire_name,
            sdk_path,
            ..BASE
        }
    }

    #[test]
    fn catalog_entries_are_sorted_by_sdk_path() {
        let catalog = EngineStateCatalog::from_entries(&[
            entry("zeta.value", &["zeta", "value"]),
            entry("alpha.value", &["alpha", "value"]),
            entry("alpha.other", &["alpha", "other"]),
        ])
        .unwrap();

        let paths = catalog
            .entries()
            .iter()
            .map(|entry| entry.sdk_path.join("."))
            .collect::<Vec<_>>();
        assert_eq!(paths, vec!["alpha.other", "alpha.value", "zeta.value"]);
        assert_eq!(
            catalog.tree().leaf_paths(),
            vec!["alpha.other", "alpha.value", "zeta.value"]
        );
    }

    #[test]
    fn catalog_rejects_duplicate_wire_names() {
        let err = EngineStateCatalog::from_entries(&[
            entry("alpha.value", &["alpha", "value"]),
            entry("alpha.value", &["alpha", "other"]),
        ])
        .unwrap_err();

        assert_eq!(
            err,
            EngineStateCatalogError::DuplicateWireName {
                wire_name: "alpha.value".to_string()
            }
        );
    }

    #[test]
    fn catalog_rejects_duplicate_sdk_paths() {
        let err = EngineStateCatalog::from_entries(&[
            entry("alpha.value", &["alpha", "value"]),
            entry("beta.value", &["alpha", "value"]),
        ])
        .unwrap_err();

        assert_eq!(
            err,
            EngineStateCatalogError::DuplicateSdkPath {
                sdk_path: "alpha.value".to_string()
            }
        );
    }

    #[test]
    fn catalog_rejects_leaf_object_path_collisions() {
        let err = EngineStateCatalog::from_entries(&[
            entry("alpha.value", &["alpha", "value"]),
            entry("alpha.value.current", &["alpha", "value", "current"]),
        ])
        .unwrap_err();

        assert_eq!(
            err,
            EngineStateCatalogError::LeafObjectPathCollision {
                sdk_path: "alpha.value".to_string()
            }
        );
    }

    #[test]
    fn catalog_rejects_empty_sdk_paths_and_segments() {
        let empty_path =
            EngineStateCatalog::from_entries(&[entry("alpha.value", &[])]).unwrap_err();
        assert_eq!(
            empty_path,
            EngineStateCatalogError::InvalidSdkPathSegment {
                wire_name: "alpha.value".to_string(),
                segment: String::new()
            }
        );

        let empty_segment =
            EngineStateCatalog::from_entries(&[entry("alpha.value", &["alpha", ""])]).unwrap_err();
        assert_eq!(
            empty_segment,
            EngineStateCatalogError::InvalidSdkPathSegment {
                wire_name: "alpha.value".to_string(),
                segment: String::new()
            }
        );
    }

    #[test]
    fn catalog_rejects_invalid_sdk_path_segments() {
        let err = EngineStateCatalog::from_entries(&[entry("alpha.value", &["alpha", "bad-name"])])
            .unwrap_err();

        assert_eq!(
            err,
            EngineStateCatalogError::InvalidSdkPathSegment {
                wire_name: "alpha.value".to_string(),
                segment: "bad-name".to_string()
            }
        );
    }

    #[test]
    fn catalog_rejects_js_magic_sdk_path_segments() {
        const CASES: &[(&str, &[&str])] = &[
            ("__proto__", &["alpha", "__proto__"]),
            ("prototype", &["alpha", "prototype"]),
            ("constructor", &["alpha", "constructor"]),
        ];

        for (segment, path) in CASES {
            let err = EngineStateCatalog::from_entries(&[entry("alpha.value", path)]).unwrap_err();

            assert_eq!(
                err,
                EngineStateCatalogError::InvalidSdkPathSegment {
                    wire_name: "alpha.value".to_string(),
                    segment: (*segment).to_string()
                }
            );
        }
    }

    #[test]
    fn built_in_loading_slots_are_readonly_client_local_presentation() {
        let catalog = engine_state_catalog().unwrap();
        let entry = |wire_name: &str| {
            *catalog
                .entries()
                .iter()
                .find(|entry| entry.wire_name == wire_name)
                .unwrap_or_else(|| panic!("{wire_name} must be declared"))
        };

        let progress = entry("loading.progress");
        assert_eq!(progress.sdk_path, &["loading", "progress"]);
        assert_eq!(progress.value_type, EngineStateValueType::Number);
        assert_eq!(progress.default, EngineStateDefault::Number(0.0));
        assert_eq!(progress.range, Some(NumericRange { min: 0.0, max: 1.0 }));

        let level_name = entry("loading.levelName");
        assert_eq!(level_name.sdk_path, &["loading", "levelName"]);
        assert_eq!(level_name.value_type, EngineStateValueType::String);
        assert_eq!(level_name.default, EngineStateDefault::String(""));
        assert_eq!(level_name.range, None);

        for slot in [progress, level_name] {
            assert_eq!(slot.capability, EngineStateCapability::Readonly);
            assert_eq!(slot.network, ReplicationScope::None);
            assert!(!slot.persist);
        }
    }

    #[test]
    fn the_player_count_slots_are_the_catalogs_player_counts() {
        let catalog = engine_state_catalog().unwrap();
        let counts = catalog.entries().iter();
        let counts =
            counts.filter(|entry| entry.sdk_path.starts_with(&["session", "playerCounts"]));
        let names: BTreeSet<_> = counts.map(|entry| entry.wire_name).collect();
        assert_eq!(names, PLAYER_COUNT_SLOTS.into());
    }

    #[test]
    fn built_in_catalog_preserves_wire_names_and_capabilities() {
        let catalog = engine_state_catalog().unwrap();
        let entries = catalog.entries();
        let wire_names = entries
            .iter()
            .map(|entry| entry.wire_name)
            .collect::<Vec<_>>();

        assert_eq!(
            wire_names,
            vec![
                "accessibility.flashLimiter",
                "accessibility.holdTimingScale",
                "accessibility.masterVolume",
                "accessibility.monoAudio",
                "accessibility.musicVolume",
                "accessibility.reduceMotion",
                "accessibility.reduceMotionFollowsSystem",
                "accessibility.screenShakeScale",
                "accessibility.sfxVolume",
                "accessibility.uiVolume",
                "accessibility.viewFeelScale",
                "input.mode",
                "loading.levelName",
                "loading.progress",
                "options.crouchMode",
                "options.fogQuality",
                "options.gamepadInvertY",
                "options.gamepadLookDeadZone",
                "options.gamepadLookSensitivity",
                "options.holdTimingScale",
                "options.invertY",
                "options.masterVolume",
                "options.monoAudio",
                "options.mouseSensitivity",
                "options.musicVolume",
                "options.particleQuality",
                "options.reduceMotion",
                "options.reflectionQuality",
                "options.renderResolution",
                "options.screenShakeScale",
                "options.sfxVolume",
                "options.shadowQuality",
                "options.sprintMode",
                "options.surfaceDepthQuality",
                "options.swapConfirmCancel",
                "options.uiVolume",
                "options.viewFeelScale",
                "options.windowMode",
                "player.action.item",
                "player.action.kind",
                "player.action.label",
                "player.action.price",
                "player.action.priceResource",
                "player.action.trades",
                "player.ammo",
                "player.ammoReserve",
                "player.ammoReserveMax",
                "player.assistAvailable",
                "player.assistProgress",
                "player.assistReceivedProgress",
                "player.attackMode",
                "player.health",
                "player.heat",
                "player.immersion",
                "player.lifeState",
                "player.lifeStateMs",
                "player.maxHealth",
                "player.overheatAt",
                "player.overheated",
                "player.reloadActive",
                "player.reloadProgress",
                "player.spread",
                "player.swimming",
                "player.trade.available",
                "player.trade.label",
                "player.trade.price",
                "player.trade.priceResource",
                "player.weapon.current",
                "player.weapon.mode",
                "player.weapon.modeIndex",
                "player.weapon.modeLabel",
                "player.weapon.pending",
                "player.weapon.switching",
                "player.weaponChargeProgress",
                "player.weaponCharging",
                "player.weaponCooldownMs",
                "player.weaponFeed",
                "player.weaponSlots.current",
                "player.weaponSlots.max",
                "saves.character",
                "saves.run",
                "screen.flash",
                "screen.shake",
                "screen.vignette",
                "session.connection",
                "session.endCause",
                "session.hostAddress",
                "session.hostPassword",
                "session.hosting",
                "session.joinAddress",
                "session.joinPassword",
                "session.openSeats",
                "session.passwordProtected",
                "session.playerCounts.connected",
                "session.playerCounts.down",
                "session.playerCounts.inPlay",
                "session.playerCounts.loading",
                "session.playerCounts.reconnecting",
                "session.waitReason",
                "ui.textEntry",
                "window.displayModeBitDepth",
                "window.displayModeCanApply",
                "window.displayModeHeight",
                "window.displayModeMonitor",
                "window.displayModeRefreshHz",
                "window.displayModeRevertSeconds",
                "window.displayModeWidth",
            ]
        );

        let ui_text_entry = entries
            .iter()
            .find(|entry| entry.wire_name == "ui.textEntry")
            .unwrap();
        assert_eq!(ui_text_entry.sdk_path, &["ui", "textEntry"]);
        assert_eq!(ui_text_entry.capability, EngineStateCapability::Writable);

        for wire_name in [
            "options.mouseSensitivity",
            "options.invertY",
            "options.viewFeelScale",
            "options.crouchMode",
            "options.shadowQuality",
            "options.fogQuality",
            "options.surfaceDepthQuality",
            "options.reflectionQuality",
            "options.particleQuality",
            "options.renderResolution",
            "options.reduceMotion",
            "options.screenShakeScale",
            "options.masterVolume",
            "options.sfxVolume",
            "options.musicVolume",
            "options.uiVolume",
            "options.monoAudio",
            "options.windowMode",
            "options.sprintMode",
            "options.gamepadLookSensitivity",
            "options.gamepadLookDeadZone",
            "options.gamepadInvertY",
            "options.swapConfirmCancel",
            "options.holdTimingScale",
        ] {
            let entry = entries
                .iter()
                .find(|entry| entry.wire_name == wire_name)
                .unwrap();
            assert_eq!(entry.capability, EngineStateCapability::Writable);
            assert_eq!(entry.network, ReplicationScope::None);
            assert!(!entry.persist, "PlayerOptions owns settings persistence");
        }

        let window_mode = entries
            .iter()
            .find(|entry| entry.wire_name == "options.windowMode")
            .unwrap();
        assert_eq!(window_mode.sdk_path, &["options", "windowMode"]);
        assert_eq!(
            window_mode.value_type,
            EngineStateValueType::Enum {
                values: &["windowed", "borderless", "exclusive"]
            }
        );
        assert_eq!(window_mode.default, EngineStateDefault::Enum("windowed"));
        assert_eq!(window_mode.range, None);
        assert_eq!(window_mode.capability, EngineStateCapability::Writable);
        assert_eq!(window_mode.network, ReplicationScope::None);
        assert!(!window_mode.persist);

        for (wire_name, sdk_path, value_type, default) in [
            (
                "window.displayModeCanApply",
                &["window", "displayModeCanApply"][..],
                EngineStateValueType::Boolean,
                EngineStateDefault::Boolean(false),
            ),
            (
                "window.displayModeWidth",
                &["window", "displayModeWidth"][..],
                EngineStateValueType::Number,
                EngineStateDefault::Number(0.0),
            ),
            (
                "window.displayModeHeight",
                &["window", "displayModeHeight"][..],
                EngineStateValueType::Number,
                EngineStateDefault::Number(0.0),
            ),
            (
                "window.displayModeRefreshHz",
                &["window", "displayModeRefreshHz"][..],
                EngineStateValueType::Number,
                EngineStateDefault::Number(0.0),
            ),
            (
                "window.displayModeBitDepth",
                &["window", "displayModeBitDepth"][..],
                EngineStateValueType::Number,
                EngineStateDefault::Number(0.0),
            ),
            (
                "window.displayModeMonitor",
                &["window", "displayModeMonitor"][..],
                EngineStateValueType::String,
                EngineStateDefault::String(""),
            ),
            (
                "window.displayModeRevertSeconds",
                &["window", "displayModeRevertSeconds"][..],
                EngineStateValueType::Number,
                EngineStateDefault::Number(0.0),
            ),
        ] {
            let entry = entries
                .iter()
                .find(|entry| entry.wire_name == wire_name)
                .unwrap();
            assert_eq!(entry.sdk_path, sdk_path);
            assert_eq!(entry.value_type, value_type);
            assert_eq!(entry.default, default);
            assert_eq!(entry.range, None);
            assert!(!entry.persist, "{wire_name} is transient engine UI state");
            assert_eq!(entry.capability, EngineStateCapability::Readonly);
            assert_eq!(entry.network, ReplicationScope::None);
        }

        let player_max_health = entries
            .iter()
            .find(|entry| entry.wire_name == "player.maxHealth")
            .unwrap();
        assert_eq!(player_max_health.sdk_path, &["player", "maxHealth"]);
        assert_eq!(player_max_health.value_type, EngineStateValueType::Number);
        assert_eq!(player_max_health.default, EngineStateDefault::None);
        assert_eq!(
            player_max_health.range,
            Some(NumericRange {
                min: 1.0,
                max: f32::INFINITY,
            })
        );
        assert_eq!(
            player_max_health.capability,
            EngineStateCapability::Readonly
        );

        let session_open_seats = entries
            .iter()
            .find(|entry| entry.wire_name == "session.openSeats")
            .unwrap();
        assert_eq!(session_open_seats.sdk_path, &["session", "openSeats"]);
        assert_eq!(session_open_seats.value_type, EngineStateValueType::Number);
        assert_eq!(session_open_seats.default, EngineStateDefault::None);
        assert_eq!(
            session_open_seats.capability,
            EngineStateCapability::Readonly
        );
        assert_eq!(session_open_seats.network, ReplicationScope::None);

        let session_host_address = entries
            .iter()
            .find(|entry| entry.wire_name == "session.hostAddress")
            .unwrap();
        assert_eq!(session_host_address.sdk_path, &["session", "hostAddress"]);
        assert_eq!(
            session_host_address.value_type,
            EngineStateValueType::String
        );
        assert_eq!(session_host_address.default, EngineStateDefault::String(""));
        assert_eq!(
            session_host_address.capability,
            EngineStateCapability::Readonly
        );
        assert_eq!(session_host_address.network, ReplicationScope::None);
        assert!(!session_host_address.persist);

        let session_hosting = entries
            .iter()
            .find(|entry| entry.wire_name == "session.hosting")
            .unwrap();
        assert_eq!(session_hosting.sdk_path, &["session", "hosting"]);
        assert_eq!(session_hosting.value_type, EngineStateValueType::Boolean);
        assert_eq!(session_hosting.default, EngineStateDefault::Boolean(false));
        assert_eq!(session_hosting.capability, EngineStateCapability::Readonly);
        assert_eq!(session_hosting.network, ReplicationScope::None);
        assert!(!session_hosting.persist);

        // The player counts are the catalog's host-computed shared entries:
        // every machine reads the host's values, 0 with no session level.
        for name in ["connected", "loading", "inPlay", "down", "reconnecting"] {
            let wire_name = format!("session.playerCounts.{name}");
            let count = entries
                .iter()
                .find(|entry| entry.wire_name == wire_name)
                .unwrap();
            assert_eq!(count.sdk_path, &["session", "playerCounts", name]);
            assert_eq!(count.value_type, EngineStateValueType::Number);
            assert_eq!(count.default, EngineStateDefault::Number(0.0));
            assert_eq!(count.capability, EngineStateCapability::Readonly);
            assert_eq!(count.network, ReplicationScope::SharedGlobal);
            assert!(!count.persist);
        }

        let reload_active = entries
            .iter()
            .find(|entry| entry.wire_name == "player.reloadActive")
            .unwrap();
        assert_eq!(reload_active.sdk_path, &["player", "reloadActive"]);
        assert_eq!(reload_active.value_type, EngineStateValueType::Boolean);
        assert_eq!(reload_active.default, EngineStateDefault::Boolean(false));
        assert_eq!(reload_active.range, None);
        assert!(!reload_active.persist);
        assert_eq!(reload_active.capability, EngineStateCapability::Readonly);
        assert_eq!(reload_active.network, ReplicationScope::OwnerPrivatePlayer);

        let reload_progress = entries
            .iter()
            .find(|entry| entry.wire_name == "player.reloadProgress")
            .unwrap();
        assert_eq!(reload_progress.sdk_path, &["player", "reloadProgress"]);
        assert_eq!(reload_progress.value_type, EngineStateValueType::Number);
        assert_eq!(reload_progress.default, EngineStateDefault::Number(0.0));
        assert_eq!(
            reload_progress.range,
            Some(NumericRange { min: 0.0, max: 1.0 })
        );
        assert_eq!(reload_progress.capability, EngineStateCapability::Readonly);
        assert_eq!(
            reload_progress.network,
            ReplicationScope::OwnerPrivatePlayer
        );

        let player_spread = entries
            .iter()
            .find(|entry| entry.wire_name == "player.spread")
            .unwrap();
        assert_eq!(player_spread.sdk_path, &["player", "spread"]);
        assert_eq!(player_spread.value_type, EngineStateValueType::Number);
        assert_eq!(player_spread.default, EngineStateDefault::Number(0.0));
        assert_eq!(
            player_spread.range,
            Some(NumericRange {
                min: 0.0,
                max: MAX_EFFECTIVE_SPREAD_DEGREES,
            })
        );
        assert!(!player_spread.persist);
        assert_eq!(player_spread.capability, EngineStateCapability::Readonly);
        assert_eq!(player_spread.network, ReplicationScope::None);

        let weapon_cooldown = entries
            .iter()
            .find(|entry| entry.wire_name == "player.weaponCooldownMs")
            .unwrap();
        assert_eq!(weapon_cooldown.sdk_path, &["player", "weaponCooldownMs"]);
        assert_eq!(weapon_cooldown.value_type, EngineStateValueType::Number);
        assert_eq!(weapon_cooldown.default, EngineStateDefault::None);
        assert_eq!(
            weapon_cooldown.range,
            Some(NumericRange {
                min: 0.0,
                max: f32::INFINITY,
            })
        );
        assert_eq!(weapon_cooldown.capability, EngineStateCapability::Readonly);

        for (wire_name, path, value_type, default) in [
            (
                "player.weapon.current",
                &["player", "weapon", "current"][..],
                EngineStateValueType::String,
                EngineStateDefault::String(""),
            ),
            (
                "player.weapon.pending",
                &["player", "weapon", "pending"][..],
                EngineStateValueType::String,
                EngineStateDefault::String(""),
            ),
            (
                "player.weapon.switching",
                &["player", "weapon", "switching"][..],
                EngineStateValueType::Boolean,
                EngineStateDefault::Boolean(false),
            ),
        ] {
            let entry = entries
                .iter()
                .find(|entry| entry.wire_name == wire_name)
                .unwrap();
            assert_eq!(entry.sdk_path, path);
            assert_eq!(entry.value_type, value_type);
            assert_eq!(entry.default, default);
            assert_eq!(entry.network, ReplicationScope::None);
        }
    }

    /// Accessibility preferences are client-local presentation: every
    /// `accessibility.*` slot, and every `options.*` working copy of one, stays
    /// unreplicated. Derived from the catalog, so a later field is covered too.
    #[test]
    fn accessibility_slots_and_their_working_copies_never_replicate() {
        let catalog = engine_state_catalog().unwrap();
        let entries = catalog.entries();
        let accessibility: Vec<_> = entries
            .iter()
            .filter(|entry| entry.wire_name.starts_with("accessibility."))
            .collect();
        assert!(!accessibility.is_empty());
        for entry in &accessibility {
            assert_eq!(entry.network, ReplicationScope::None, "{}", entry.wire_name);
            assert_eq!(
                entry.capability,
                EngineStateCapability::Readonly,
                "{} is engine-owned and readonly",
                entry.wire_name
            );
            let suffix = entry.wire_name.trim_start_matches("accessibility.");
            let working_copy = format!("options.{suffix}");
            if let Some(copy) = entries.iter().find(|e| e.wire_name == working_copy) {
                assert_eq!(copy.network, ReplicationScope::None, "{working_copy}");
            }
        }
        assert!(
            !entries
                .iter()
                .any(|e| e.wire_name == "options.flashLimiter"),
            "the flash limiter has no script-writable working copy"
        );
    }

    #[test]
    fn weapon_charge_hud_slots_are_local_readonly_and_normalized() {
        let catalog = engine_state_catalog().unwrap();
        for (wire_name, value_type, default, range) in [
            (
                "player.weaponCharging",
                EngineStateValueType::Boolean,
                EngineStateDefault::Boolean(false),
                None,
            ),
            (
                "player.weaponChargeProgress",
                EngineStateValueType::Number,
                EngineStateDefault::Number(0.0),
                Some(NumericRange { min: 0.0, max: 1.0 }),
            ),
        ] {
            let entry = catalog
                .entries()
                .iter()
                .find(|entry| entry.wire_name == wire_name)
                .unwrap();
            assert_eq!(entry.sdk_path.join("."), wire_name);
            assert_eq!(entry.value_type, value_type);
            assert_eq!(entry.default, default);
            assert_eq!(entry.range, range);
            assert_eq!(entry.capability, EngineStateCapability::Readonly);
            assert_eq!(entry.network, ReplicationScope::None);
            assert!(!entry.persist);
        }
    }

    #[test]
    fn player_owner_private_slots_are_replicated_except_local_presentation_slots() {
        // Server-authoritative player facts replicate owner-private (server sends
        // each only to the owning client); every other built-in slot stays
        // local-only (`None`).
        let catalog = engine_state_catalog().unwrap();
        let entries = catalog.entries();

        for wire_name in [
            "player.health",
            "player.maxHealth",
            "player.ammo",
            "player.ammoReserve",
            "player.ammoReserveMax",
            "player.reloadActive",
            "player.reloadProgress",
            "player.weaponCooldownMs",
            "player.heat",
            "player.overheatAt",
            "player.overheated",
            "player.swimming",
            "player.immersion",
            "player.assistProgress",
            "player.assistReceivedProgress",
            "player.attackMode",
            "player.weaponSlots.current",
            "player.weaponSlots.max",
        ] {
            let entry = entries
                .iter()
                .find(|entry| entry.wire_name == wire_name)
                .unwrap();
            assert_eq!(
                entry.network,
                ReplicationScope::OwnerPrivatePlayer,
                "{wire_name} must be owner-private replicated"
            );
        }

        for wire_name in [
            "player.spread",
            "player.weaponFeed",
            "player.action.kind",
            "player.action.item",
            "player.action.label",
            "player.action.trades",
            "player.action.price",
            "player.action.priceResource",
            "player.trade.available",
            "player.trade.label",
            "player.trade.price",
            "player.trade.priceResource",
            "player.assistAvailable",
            "player.weapon.current",
            "player.weapon.pending",
            "player.weapon.switching",
            "player.weapon.mode",
            "player.weapon.modeIndex",
            "player.weapon.modeLabel",
            "player.weaponCharging",
            "player.weaponChargeProgress",
        ] {
            let entry = entries
                .iter()
                .find(|entry| entry.wire_name == wire_name)
                .unwrap();
            assert_eq!(
                entry.network,
                ReplicationScope::None,
                "{wire_name} is local presentation state, never an owner-private projection"
            );
        }

        for entry in entries {
            if ![
                "player.health",
                "player.maxHealth",
                "player.ammo",
                "player.ammoReserve",
                "player.ammoReserveMax",
                "player.reloadActive",
                "player.reloadProgress",
                "player.weaponCooldownMs",
                "player.heat",
                "player.overheatAt",
                "player.overheated",
                "player.swimming",
                "player.immersion",
                "player.lifeState",
                "player.lifeStateMs",
                "player.assistProgress",
                "player.assistReceivedProgress",
                "player.attackMode",
                "player.weaponSlots.current",
                "player.weaponSlots.max",
            ]
            .contains(&entry.wire_name)
            {
                // The host computes these and every machine reads its values.
                let expected = if HOST_COMPUTED_SHARED.contains(&entry.wire_name) {
                    ReplicationScope::SharedGlobal
                } else {
                    ReplicationScope::None
                };
                assert_eq!(
                    entry.network, expected,
                    "{} has the wrong replication scope",
                    entry.wire_name
                );
            }
        }
    }

    const HOST_COMPUTED_SHARED: &[&str] = &[
        "session.playerCounts.connected",
        "session.playerCounts.loading",
        "session.playerCounts.inPlay",
        "session.playerCounts.down",
        "session.playerCounts.reconnecting",
    ];

    #[test]
    fn swim_slots_are_readonly_per_player_and_read_dry_by_default() {
        let catalog = engine_state_catalog().unwrap();
        let find = |wire_name: &str| {
            *catalog
                .entries()
                .iter()
                .find(|entry| entry.wire_name == wire_name)
                .unwrap_or_else(|| panic!("{wire_name} declared"))
        };
        let swimming = find("player.swimming");
        assert_eq!(swimming.value_type, EngineStateValueType::Boolean);
        assert_eq!(swimming.default, EngineStateDefault::Boolean(false));
        assert_eq!(swimming.range, None);
        let immersion = find("player.immersion");
        assert_eq!(immersion.value_type, EngineStateValueType::Number);
        assert_eq!(immersion.default, EngineStateDefault::Number(0.0));
        assert_eq!(immersion.range, Some(NumericRange { min: 0.0, max: 1.0 }));
        for entry in [swimming, immersion] {
            assert_eq!(entry.sdk_path.join("."), entry.wire_name);
            assert_eq!(entry.capability, EngineStateCapability::Readonly);
            assert!(!entry.persist, "{}", entry.wire_name);
            assert!(entry.is_per_player(), "{}", entry.wire_name);
        }
    }

    #[test]
    fn weapon_feed_and_heat_slots_are_readonly_with_health_style_defaults_and_a_local_feed() {
        let catalog = engine_state_catalog().unwrap();
        let find = |wire_name: &str| {
            *catalog
                .entries()
                .iter()
                .find(|entry| entry.wire_name == wire_name)
                .unwrap_or_else(|| panic!("{wire_name} declared"))
        };
        let unbounded = Some(NumericRange {
            min: 0.0,
            max: f32::INFINITY,
        });
        let kind = find("player.weaponFeed");
        assert_eq!(
            kind.value_type,
            EngineStateValueType::Enum {
                values: &["none", "magazine", "direct", "heat"]
            }
        );
        assert_eq!(kind.default, EngineStateDefault::Enum("none"));
        assert_eq!(kind.range, None);
        let overheated = find("player.overheated");
        assert_eq!(overheated.value_type, EngineStateValueType::Boolean);
        assert_eq!(overheated.default, EngineStateDefault::Boolean(false));
        for wire_name in ["player.heat", "player.overheatAt", "player.ammoReserveMax"] {
            let entry = find(wire_name);
            assert_eq!(
                entry.value_type,
                EngineStateValueType::Number,
                "{wire_name}"
            );
            assert_eq!(entry.default, EngineStateDefault::None, "{wire_name}");
            assert_eq!(entry.range, unbounded, "{wire_name}");
        }
        for wire_name in [
            "player.weaponFeed",
            "player.heat",
            "player.overheatAt",
            "player.overheated",
            "player.ammoReserveMax",
        ] {
            let entry = find(wire_name);
            assert_eq!(entry.sdk_path.join("."), wire_name);
            assert_eq!(entry.capability, EngineStateCapability::Readonly);
            assert!(!entry.persist, "{wire_name}");
            let expected = if wire_name == "player.weaponFeed" {
                // Published locally on every role from its own active weapon.
                ReplicationScope::None
            } else {
                ReplicationScope::OwnerPrivatePlayer
            };
            assert_eq!(entry.network, expected, "{wire_name}");
        }
    }
}
