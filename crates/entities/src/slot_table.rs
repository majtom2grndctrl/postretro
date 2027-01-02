// Engine-global state-store declarations, values, and reconciliation.
// See: context/lib/scripting.md §5 "Durable State Store"

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use crate::engine_state_catalog::engine_state_catalog;
use postretro_foundation::{IrNode, Seat};

/// Runtime value stored in a state slot.
#[derive(Clone, Debug, PartialEq)]
pub enum SlotValue {
    Number(f32),
    Boolean(bool),
    String(String),
    Enum(String),
    Array(Vec<f32>),
}

/// Declared value type and any type-specific schema metadata.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SlotType {
    Number,
    Boolean,
    String,
    Enum { values: Vec<String> },
    Array,
}

/// Inclusive bounds for a numeric slot.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NumericRange {
    pub min: f32,
    pub max: f32,
}

/// Identifies which side declared and owns a slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlotOwnership {
    Engine,
    Mod,
}

/// How (and to whom) a slot's authoritative value replicates from server to
/// accepted clients (M15 Phase 3.5). `None` is the default: the slot is local-only
/// and receives no `StateSlotId` — it never affects the replicated-slot schema or
/// its fingerprint. The two replicated scopes feed the schema builder.
///
/// The internal enum names are pinned (`SharedGlobal` / `OwnerPrivatePlayer`) — the
/// schema fingerprint and the net descriptor lowering depend on them, and the
/// mod-facing `network: "shared"` authoring surface (Task 5) maps onto them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ReplicationScope {
    /// Local-only. Not replicated; no `StateSlotId`; excluded from the fingerprint.
    #[default]
    None,
    /// Server sends this slot to every accepted client.
    SharedGlobal,
    /// Server sends this slot only to the owning accepted client.
    OwnerPrivatePlayer,
}

/// Immutable declaration metadata for a state slot.
#[derive(Clone, Debug, PartialEq)]
pub struct SlotSchema {
    pub slot_type: SlotType,
    pub default: Option<SlotValue>,
    pub range: Option<NumericRange>,
    pub persist: bool,
    pub readonly: bool,
    pub ownership: SlotOwnership,
    /// Replication scope (M15 Phase 3.5). Defaults to `None` (local-only). Only
    /// `SharedGlobal`/`OwnerPrivatePlayer` slots enter the replicated-slot schema.
    pub network: ReplicationScope,
    /// Whether this mod slot keeps one authoritative value per durable player
    /// seat. Replication remains an independent declaration in `network`.
    pub per_owner: bool,
    /// Optional script-authored per-tick delta expression. The binary binds it
    /// once at level install; entities retains only the VM-free raw IR node.
    pub accumulate: Option<IrNode>,
}

/// A declared slot and its current runtime value.
#[derive(Clone, Debug)]
pub struct SlotRecord {
    pub schema: SlotSchema,
    /// The scalar projection consumed by existing unaddressed readers. On a
    /// host, a per-owner slot keeps each owner's authoritative value in
    /// `per_seat_values`; the local-seat publisher refreshes this scalar
    /// separately. Clients retain their received local projection here.
    pub value: Option<SlotValue>,
    per_seat_values: HashMap<Seat, SlotValue>,
    write_generation: u64,
}

/// One value of a [`SlotRecord`] and the record's write generation, as they
/// stood.
#[derive(Clone, Debug)]
pub struct SlotCheckpoint {
    seat: Option<Seat>,
    value: Option<SlotValue>,
    write_generation: u64,
}

impl SlotRecord {
    pub fn new(schema: SlotSchema) -> Self {
        let value = schema.default.clone();
        Self {
            schema,
            value,
            per_seat_values: HashMap::new(),
            write_generation: 0,
        }
    }

    /// Read this slot's value for one durable player seat.
    ///
    /// An unwritten seat observes the declared default, exactly as a freshly
    /// declared scalar slot does. Owner-addressed callers use this instead of
    /// the scalar projection in `value`.
    pub fn per_seat_value(&self, seat: Seat) -> Option<&SlotValue> {
        self.per_seat_values
            .get(&seat)
            .or(self.schema.default.as_ref())
    }

    /// Set this slot's authoritative value for one durable player seat.
    ///
    /// This deliberately leaves `value` alone: it is the local projection for
    /// unaddressed readers, not a fallback for another owner's value.
    pub fn set_per_seat_value(&mut self, seat: Seat, value: SlotValue) {
        self.per_seat_values.insert(seat, value);
        self.write_generation = self.write_generation.wrapping_add(1);
    }

    /// This seat's own value, with no fallback to the declared default:
    /// `None` when nothing was ever written for it.
    pub fn written_per_seat_value(&self, seat: Seat) -> Option<&SlotValue> {
        self.per_seat_values.get(&seat)
    }

    /// Remove one durable player's authoritative value at seat release.
    pub fn clear_per_seat_value(&mut self, seat: Seat) {
        self.per_seat_values.remove(&seat);
    }

    /// One value to put back with [`Self::restore_checkpoint`]: `seat`'s own, or
    /// without a seat the scalar one.
    pub fn capture_checkpoint(&self, seat: Option<Seat>) -> SlotCheckpoint {
        let value = match seat {
            Some(seat) => self.per_seat_values.get(&seat),
            None => self.value.as_ref(),
        };
        SlotCheckpoint {
            seat,
            value: value.cloned(),
            write_generation: self.write_generation,
        }
    }

    /// Put the value back as it was. Writes undone by this notify nobody, so
    /// every value written since the checkpoint must be put back.
    pub fn restore_checkpoint(&mut self, checkpoint: SlotCheckpoint) {
        let SlotCheckpoint {
            seat,
            value,
            write_generation,
        } = checkpoint;
        match (seat, value) {
            (Some(seat), Some(value)) => {
                self.per_seat_values.insert(seat, value);
            }
            (Some(seat), None) => {
                self.per_seat_values.remove(&seat);
            }
            (None, value) => self.value = value,
        }
        self.write_generation = write_generation;
    }

    /// Generation of the latest accepted authoritative write.
    ///
    /// Equal-value writes advance the generation. Runtime consumers can use it
    /// as a write notification without changing the slot's visible value.
    pub fn write_generation(&self) -> u64 {
        self.write_generation
    }

    /// Replace the runtime value and notify generation-aware consumers.
    pub fn write_value(&mut self, value: Option<SlotValue>) {
        self.value = value;
        // Equality checks only compare generations observed across adjacent
        // ticks. Wrapping keeps notifications live indefinitely; aliasing would
        // require 2^64 writes between two observations.
        self.write_generation = self.write_generation.wrapping_add(1);
    }
}

impl PartialEq for SlotRecord {
    fn eq(&self, other: &Self) -> bool {
        // Write generations are runtime notifications, not declaration or
        // visible-value semantics.
        self.schema == other.schema
            && self.value == other.value
            && self.per_seat_values == other.per_seat_values
    }
}

/// One validated namespace declaration, owned independently of a script VM.
#[derive(Clone, Debug, PartialEq)]
pub struct StoreDeclaration {
    pub namespace: String,
    pub records: Vec<(String, SlotRecord)>,
    /// Slot names (keys of `records`) declared `persist: "run"`. Their
    /// `SlotSchema.persist` is true like a `persist: true` slot's; this set is
    /// what routes them to the run save instead of the world file. A scope
    /// change on a live namespace is a changed schema.
    pub run_scoped: BTreeSet<String>,
}

/// Declarations collected during one mod-init or staged-build attempt.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StoreDeclarationSet {
    declarations: BTreeMap<String, StoreDeclaration>,
}

impl StoreDeclarationSet {
    pub fn add(&mut self, declaration: StoreDeclaration) -> Result<(), NamespaceInsertError> {
        validate_namespace_records(&declaration.namespace, &declaration.records)?;
        reject_engine_reserved_namespace(&declaration.namespace)?;

        if let Some(existing) = self
            .declarations
            .keys()
            .find(|existing| namespaces_overlap(&declaration.namespace, existing))
        {
            return Err(NamespaceInsertError::NamespaceCollision {
                namespace: declaration.namespace,
                existing: existing.clone(),
            });
        }

        self.declarations
            .insert(declaration.namespace.clone(), declaration);
        Ok(())
    }

    pub fn iter(&self) -> impl Iterator<Item = &StoreDeclaration> {
        self.declarations.values()
    }

    pub fn len(&self) -> usize {
        self.declarations.len()
    }

    pub fn is_empty(&self) -> bool {
        self.declarations.is_empty()
    }
}

/// A prevalidated live-table update. Applying it cannot encounter collisions.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StoreReconcilePlan {
    new_declarations: Vec<StoreDeclaration>,
}

impl StoreReconcilePlan {
    pub fn added_namespace_count(&self) -> usize {
        self.new_declarations.len()
    }
}

/// Engine-global state slots keyed by stable dotted names.
///
/// This table intentionally has no clear or teardown API. It lives on
/// `ScriptCtx` for the process lifetime.
#[derive(Debug, Clone)]
pub struct SlotTable {
    slots: HashMap<String, SlotRecord>,
    namespaces: HashSet<String>,
    /// Dotted names of committed mod slots declared `persist: "run"`.
    /// `SlotSchema` carries no scope, so reconcile compares this beside it.
    run_scoped: HashSet<String>,
    /// `player.resource.<name>` and its `.max` by resource name, for a reader
    /// that may neither build a string nor walk every slot.
    resource_slots: HashMap<String, [String; 2]>,
    /// The family members' slots that hold each player's own value.
    family_player_slots: Vec<String>,
}

impl Default for SlotTable {
    fn default() -> Self {
        let mut table = Self {
            slots: HashMap::new(),
            namespaces: HashSet::new(),
            run_scoped: HashSet::new(),
            resource_slots: HashMap::new(),
            family_player_slots: Vec::new(),
        };
        let catalog = engine_state_catalog().expect("built-in engine-state catalog must be valid");
        for (namespace, records) in catalog.store_declarations() {
            table
                .insert_namespace(&namespace, records)
                .expect("built-in engine-state store schema must be valid");
        }
        table
    }
}

impl SlotTable {
    pub fn new() -> Self {
        Self::default()
    }

    /// Atomically inserts every slot in a namespace.
    ///
    /// Namespace equality and dotted-prefix overlap both count as collisions:
    /// registering `player.stats` cannot partially extend the engine-owned
    /// `player` namespace, and registering `player` cannot absorb an existing
    /// `player.stats` namespace.
    pub fn insert_namespace(
        &mut self,
        namespace: &str,
        records: Vec<(String, SlotRecord)>,
    ) -> Result<(), NamespaceInsertError> {
        validate_namespace_records(namespace, &records)?;

        if let Some(existing) = self
            .namespaces
            .iter()
            .find(|existing| namespaces_overlap(namespace, existing))
        {
            return Err(NamespaceInsertError::NamespaceCollision {
                namespace: namespace.to_string(),
                existing: existing.clone(),
            });
        }

        let full_names = records
            .iter()
            .map(|(slot_name, _)| format!("{namespace}.{slot_name}"))
            .collect::<Vec<_>>();
        for full_name in &full_names {
            if self.slots.contains_key(full_name) {
                return Err(NamespaceInsertError::SlotCollision {
                    name: full_name.clone(),
                });
            }
        }

        self.namespaces.insert(namespace.to_string());
        for ((_, record), full_name) in records.into_iter().zip(full_names) {
            self.slots.insert(full_name, record);
        }
        Ok(())
    }

    /// Validate a complete declaration attempt without mutating live values.
    ///
    /// Identical schemas are compatible and become no-ops. New namespaces are
    /// added by the returned plan. Changed schemas and namespace overlap are
    /// rejected before any live mutation.
    pub fn plan_reconcile(
        &self,
        declarations: &StoreDeclarationSet,
    ) -> Result<StoreReconcilePlan, NamespaceInsertError> {
        let mut new_declarations = Vec::new();

        for declaration in declarations.iter() {
            validate_namespace_records(&declaration.namespace, &declaration.records)?;
            reject_engine_reserved_namespace(&declaration.namespace)?;

            if self.namespaces.contains(&declaration.namespace) {
                if !self.namespace_schema_matches(declaration) {
                    return Err(NamespaceInsertError::IncompatibleSchema {
                        namespace: declaration.namespace.clone(),
                    });
                }
                continue;
            }

            if let Some(existing) = self
                .namespaces
                .iter()
                .find(|existing| namespaces_overlap(&declaration.namespace, existing))
            {
                return Err(NamespaceInsertError::NamespaceCollision {
                    namespace: declaration.namespace.clone(),
                    existing: existing.clone(),
                });
            }

            for (slot_name, _) in &declaration.records {
                let full_name = format!("{}.{}", declaration.namespace, slot_name);
                if self.slots.contains_key(&full_name) {
                    return Err(NamespaceInsertError::SlotCollision { name: full_name });
                }
            }
            new_declarations.push(declaration.clone());
        }

        Ok(StoreReconcilePlan { new_declarations })
    }

    pub fn apply_reconcile_plan(&mut self, plan: StoreReconcilePlan) {
        for declaration in plan.new_declarations {
            self.namespaces.insert(declaration.namespace.clone());
            for slot_name in &declaration.run_scoped {
                self.run_scoped
                    .insert(format!("{}.{}", declaration.namespace, slot_name));
            }
            for (slot_name, record) in declaration.records {
                self.slots
                    .insert(format!("{}.{}", declaration.namespace, slot_name), record);
            }
        }
    }

    /// Inserts a new stable name without replacing an existing declaration.
    pub fn insert(&mut self, name: String, record: SlotRecord) -> Result<(), SlotInsertError> {
        if self.slots.contains_key(&name) {
            return Err(SlotInsertError { name });
        }
        self.slots.insert(name, record);
        Ok(())
    }

    /// Attach (or replace) the inclusive numeric range on an engine-owned
    /// number slot, re-clamping any current value into the new bounds.
    ///
    /// Engine-only by contract: the slot must be `SlotOwnership::Engine` and
    /// `SlotType::Number`. This exists because some engine ranges are mod data
    /// (e.g. `player.health`'s `[0, max]`, where `max` is an authored health
    /// descriptor) and so cannot be declared at `SlotTable` construction — they
    /// attach when the producing component materializes, and re-attach on hot
    /// reload. Subsequent `write_store_slot` calls enforce the range via the
    /// existing validation/clamp path; this mutation only installs it (and
    /// re-clamps the value already present, if any).
    pub fn set_engine_numeric_range(
        &mut self,
        name: &str,
        range: NumericRange,
    ) -> Result<(), SlotRangeError> {
        let record = self
            .slots
            .get_mut(name)
            .ok_or_else(|| SlotRangeError::UnknownSlot {
                name: name.to_string(),
            })?;
        if record.schema.ownership != SlotOwnership::Engine {
            return Err(SlotRangeError::NotEngineOwned {
                name: name.to_string(),
            });
        }
        if record.schema.slot_type != SlotType::Number {
            return Err(SlotRangeError::NotNumeric {
                name: name.to_string(),
            });
        }
        record.schema.range = Some(range);
        // Re-clamp an already-published value so the table never holds a value
        // outside the freshly-installed bounds (e.g. an authored `max`
        // reduction on hot reload that drops below the live HP read last frame).
        if let Some(SlotValue::Number(value)) = record.value {
            let clamped = value.clamp(range.min, range.max);
            if clamped != value {
                record.write_value(Some(SlotValue::Number(clamped)));
            }
        }
        Ok(())
    }

    pub fn get(&self, name: &str) -> Option<&SlotRecord> {
        self.slots.get(name)
    }

    /// The `player.resource.<name>` slot of `resource`. Allocates nothing.
    pub fn player_resource(&self, resource: &str) -> Option<&SlotRecord> {
        let [count, _] = self.resource_slots.get(resource)?;
        self.slots.get(count)
    }

    /// Visit every `player.resource.*` slot, and no other. Allocates nothing.
    pub fn for_each_player_resource_mut(&mut self, visit: impl FnMut(&str, &mut SlotRecord)) {
        visit_named(
            &mut self.slots,
            self.resource_slots.values().flatten(),
            visit,
        );
    }

    /// As [`Self::for_each_player_resource_mut`], for the slots of engine
    /// families that hold each player's own value.
    pub fn for_each_family_player_slot_mut(&mut self, visit: impl FnMut(&str, &mut SlotRecord)) {
        visit_named(&mut self.slots, &self.family_player_slots, visit);
    }

    /// Replace the owner-private defense-layer slots with one
    /// `player.defense.<name>` and `player.defense.<name>.capacity` pair per
    /// registered layer. Engine-owned and readonly; each pawn's value comes
    /// from its layer component, so a removed layer's slots go with it.
    pub fn replace_player_defense_slots(&mut self, layer_names: &[String]) {
        use postretro_foundation::defense::{DEFENSE_CAPACITY_SUFFIX, PLAYER_DEFENSE_SLOT_PREFIX};
        self.slots
            .retain(|name, _| !name.starts_with(PLAYER_DEFENSE_SLOT_PREFIX));
        for layer in layer_names {
            let current = format!("{PLAYER_DEFENSE_SLOT_PREFIX}{layer}");
            let capacity = format!("{current}{DEFENSE_CAPACITY_SUFFIX}");
            for name in [current, capacity] {
                self.slots.insert(
                    name,
                    SlotRecord::new(SlotSchema {
                        slot_type: SlotType::Number,
                        default: None,
                        range: None,
                        persist: false,
                        readonly: true,
                        ownership: SlotOwnership::Engine,
                        network: ReplicationScope::OwnerPrivatePlayer,
                        per_owner: false,
                        accumulate: None,
                    }),
                );
            }
        }
    }

    /// Replace the owner-private resource slots with one
    /// `player.resource.<name>` and `player.resource.<name>.max` pair per
    /// registered resource. Engine-owned and readonly; each pawn's value comes
    /// from its [`crate::components::ammo_reserve::AmmoReserve`].
    pub fn replace_player_resource_slots(&mut self, resource_names: &[String]) {
        use postretro_foundation::resources::{PLAYER_RESOURCE_SLOT_PREFIX, RESOURCE_MAX_SUFFIX};
        self.slots
            .retain(|name, _| !name.starts_with(PLAYER_RESOURCE_SLOT_PREFIX));
        self.resource_slots.clear();
        for resource in resource_names {
            let current = format!("{PLAYER_RESOURCE_SLOT_PREFIX}{resource}");
            let max = format!("{current}{RESOURCE_MAX_SUFFIX}");
            let names = [current, max];
            self.resource_slots.insert(resource.clone(), names.clone());
            for name in names {
                self.slots.insert(
                    name,
                    SlotRecord::new(SlotSchema {
                        slot_type: SlotType::Number,
                        default: None,
                        range: None,
                        persist: false,
                        readonly: true,
                        ownership: SlotOwnership::Engine,
                        network: ReplicationScope::OwnerPrivatePlayer,
                        per_owner: false,
                        accumulate: None,
                    }),
                );
            }
        }
    }

    /// Replace the local-only `player.status.<name>` Bool family with one slot
    /// per registered status. Local-only (never replicated, outside the
    /// state-schema fingerprint): each machine fills it from its own pawn's
    /// status presence.
    pub fn replace_player_status_slots(&mut self, status_names: &[String]) {
        use postretro_foundation::status::PLAYER_STATUS_SLOT_PREFIX;
        self.slots
            .retain(|name, _| !name.starts_with(PLAYER_STATUS_SLOT_PREFIX));
        for status in status_names {
            self.slots.insert(
                format!("{PLAYER_STATUS_SLOT_PREFIX}{status}"),
                SlotRecord::new(SlotSchema {
                    slot_type: SlotType::Boolean,
                    default: Some(SlotValue::Boolean(false)),
                    range: None,
                    persist: false,
                    readonly: true,
                    ownership: SlotOwnership::Engine,
                    network: ReplicationScope::None,
                    per_owner: false,
                    accumulate: None,
                }),
            );
        }
    }

    pub fn get_mut(&mut self, name: &str) -> Option<&mut SlotRecord> {
        self.slots.get_mut(name)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &SlotRecord)> {
        self.slots
            .iter()
            .map(|(name, record)| (name.as_str(), record))
    }

    /// Iterate every slot record mutably.
    ///
    /// The HUD publisher uses this to refresh the scalar projection for the
    /// local seat without exposing another owner's per-seat value to an
    /// unaddressed reader.
    pub fn iter_mut(&mut self) -> impl Iterator<Item = (&str, &mut SlotRecord)> {
        self.slots
            .iter_mut()
            .map(|(name, record)| (name.as_str(), record))
    }

    /// Clear all authoritative per-seat values when a durable seat is released.
    ///
    /// The table contains every mod store, so the app can keep the seat-table
    /// lifecycle and store cleanup separate while still clearing every store at
    /// the one release seam.
    pub fn clear_per_seat_values(&mut self, seat: Seat) {
        for record in self.slots.values_mut() {
            record.clear_per_seat_value(seat);
        }
    }

    pub fn len(&self) -> usize {
        self.slots.len()
    }

    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    fn namespace_schema_matches(&self, declaration: &StoreDeclaration) -> bool {
        let prefix = format!("{}.", declaration.namespace);
        let existing = self
            .slots
            .iter()
            .filter_map(|(name, record)| {
                name.strip_prefix(&prefix)
                    .map(|slot_name| (slot_name, &record.schema))
            })
            .collect::<HashMap<_, _>>();

        existing.len() == declaration.records.len()
            && declaration.records.iter().all(|(slot_name, record)| {
                existing.get(slot_name.as_str()) == Some(&&record.schema)
                    && declaration.run_scoped.contains(slot_name)
                        == self.run_scoped.contains(&format!("{prefix}{slot_name}"))
            })
    }
}

fn visit_named<'n>(
    slots: &mut HashMap<String, SlotRecord>,
    names: impl IntoIterator<Item = &'n String>,
    mut visit: impl FnMut(&str, &mut SlotRecord),
) {
    for name in names {
        if let Some(record) = slots.get_mut(name) {
            visit(name, record);
        }
    }
}

fn validate_namespace_records(
    namespace: &str,
    records: &[(String, SlotRecord)],
) -> Result<(), NamespaceInsertError> {
    if namespace.is_empty() {
        return Err(NamespaceInsertError::InvalidNamespace);
    }
    if namespace.starts_with('@') {
        return Err(NamespaceInsertError::ReservedNamespace {
            namespace: namespace.to_string(),
        });
    }
    if namespace.contains(':') {
        return Err(NamespaceInsertError::NamespaceContainsColon {
            namespace: namespace.to_string(),
        });
    }

    let mut pending = HashSet::with_capacity(records.len());
    for (slot_name, _) in records {
        if slot_name.is_empty() {
            return Err(NamespaceInsertError::InvalidSlotName);
        }
        if slot_name.contains(':') {
            return Err(NamespaceInsertError::SlotNameContainsColon {
                slot_name: slot_name.to_string(),
            });
        }
        let full_name = format!("{namespace}.{slot_name}");
        if !pending.insert(full_name.clone()) {
            return Err(NamespaceInsertError::SlotCollision { name: full_name });
        }
    }
    Ok(())
}

fn namespaces_overlap(left: &str, right: &str) -> bool {
    left == right
        || left
            .strip_prefix(right)
            .is_some_and(|suffix| suffix.starts_with('.'))
        || right
            .strip_prefix(left)
            .is_some_and(|suffix| suffix.starts_with('.'))
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("state slot `{name}` is already defined")]
pub struct SlotInsertError {
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SlotRangeError {
    #[error("state slot `{name}` is not declared")]
    UnknownSlot { name: String },
    #[error("state slot `{name}` is not engine-owned; range mutation is engine-only")]
    NotEngineOwned { name: String },
    #[error("state slot `{name}` is not a number slot; only numeric slots carry a range")]
    NotNumeric { name: String },
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum NamespaceInsertError {
    #[error("state-store namespace must not be empty")]
    InvalidNamespace,
    #[error("state-store namespace `{namespace}` must not start with reserved `@`")]
    ReservedNamespace { namespace: String },
    #[error("state-store namespace `{namespace}` must not contain `:`")]
    NamespaceContainsColon { namespace: String },
    #[error("state-store slot name must not be empty")]
    InvalidSlotName,
    #[error("state-store slot name `{slot_name}` must not contain `:`")]
    SlotNameContainsColon { slot_name: String },
    #[error("state-store namespace `{namespace}` collides with registered namespace `{existing}`")]
    NamespaceCollision { namespace: String, existing: String },
    #[error("state slot `{name}` is already defined")]
    SlotCollision { name: String },
    #[error("state-store namespace `{namespace}` changes an already committed schema")]
    IncompatibleSchema { namespace: String },
    #[error(
        "state-store namespace `{namespace}` is reserved: the engine declares `{reserved}` at run time"
    )]
    EngineReservedNamespace { namespace: String, reserved: String },
}

/// Reject a mod declaration of an engine namespace declared at run time, or
/// one overlapping it. Engine inserts never pass through here.
fn reject_engine_reserved_namespace(namespace: &str) -> Result<(), NamespaceInsertError> {
    match crate::engine_state_collections::RESERVED_ENGINE_NAMESPACES
        .iter()
        .find(|reserved| namespaces_overlap(namespace, reserved))
    {
        Some(reserved) => Err(NamespaceInsertError::EngineReservedNamespace {
            namespace: namespace.to_string(),
            reserved: (*reserved).to_string(),
        }),
        None => Ok(()),
    }
}

#[path = "slot_table_families.rs"]
mod families;
pub use families::FamilyMembersChange;

#[cfg(test)]
mod tests {
    use super::*;

    fn number_slot(value: f32) -> SlotRecord {
        SlotRecord::new(SlotSchema {
            slot_type: SlotType::Number,
            default: Some(SlotValue::Number(value)),
            range: None,
            persist: false,
            readonly: false,
            ownership: SlotOwnership::Mod,
            network: ReplicationScope::None,
            per_owner: false,
            accumulate: None,
        })
    }

    fn per_owner_number_slot(value: f32) -> SlotRecord {
        let mut record = number_slot(value);
        record.schema.per_owner = true;
        record
    }

    fn assert_slot_number_eq(value: Option<&SlotValue>, expected: f32) {
        let Some(SlotValue::Number(actual)) = value else {
            panic!("expected numeric slot value");
        };
        assert!(
            (*actual - expected).abs() < 1e-6,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn write_generation_advances_for_equal_values_without_affecting_equality() {
        let mut written = number_slot(1.0);
        let original = written.clone();

        written.write_value(Some(SlotValue::Number(1.0)));

        assert_eq!(written.write_generation(), 1);
        assert_eq!(written, original);
    }

    #[test]
    fn per_seat_values_are_isolated_and_unwritten_seats_use_the_declared_default() {
        let mut record = per_owner_number_slot(5.0);

        assert!(record.schema.per_owner);
        assert_slot_number_eq(record.per_seat_value(Seat(1)), 5.0);

        record.set_per_seat_value(Seat(1), SlotValue::Number(17.0));
        record.set_per_seat_value(Seat(2), SlotValue::Number(31.0));

        assert_slot_number_eq(record.per_seat_value(Seat(1)), 17.0);
        assert_slot_number_eq(record.per_seat_value(Seat(2)), 31.0);
        assert_slot_number_eq(record.per_seat_value(Seat(3)), 5.0);

        record.clear_per_seat_value(Seat(1));

        assert_slot_number_eq(record.per_seat_value(Seat(1)), 5.0);
        assert_slot_number_eq(record.per_seat_value(Seat(2)), 31.0);
    }

    #[test]
    fn resource_slots_are_visited_alone_and_as_last_registered() {
        let mut table = SlotTable::new();
        let visited = |table: &mut SlotTable| {
            let mut names = Vec::new();
            table.for_each_player_resource_mut(|name, _| names.push(name.to_string()));
            names.sort_unstable();
            names
        };
        assert!(visited(&mut table).is_empty());
        table.replace_player_resource_slots(&["shells".to_string(), "cash".to_string()]);
        table.replace_player_resource_slots(&["cash".to_string()]);
        assert_eq!(
            visited(&mut table),
            ["player.resource.cash", "player.resource.cash.max"]
        );
    }

    #[test]
    fn a_checkpoint_puts_back_its_own_value_and_the_generation_alone() {
        let mut record = per_owner_number_slot(5.0);
        record.set_per_seat_value(Seat(1), SlotValue::Number(17.0));
        record.write_value(Some(SlotValue::Number(1.0)));
        let before = record.clone();
        let written = record.capture_checkpoint(Some(Seat(1)));
        let unwritten = record.capture_checkpoint(Some(Seat(2)));
        let scalar = record.capture_checkpoint(None);

        for seat in [Seat(1), Seat(2)] {
            record.set_per_seat_value(seat, SlotValue::Number(40.0));
        }
        record.write_value(Some(SlotValue::Number(2.0)));
        for checkpoint in [written, unwritten] {
            record.restore_checkpoint(checkpoint);
        }
        assert_slot_number_eq(record.value.as_ref(), 2.0);
        assert_slot_number_eq(record.per_seat_value(Seat(1)), 17.0);
        assert!(record.written_per_seat_value(Seat(2)).is_none());

        record.restore_checkpoint(scalar);
        assert_eq!(record, before);
        assert_eq!(record.write_generation(), before.write_generation());
    }

    #[test]
    fn table_clear_per_seat_values_clears_each_store_without_changing_scalars() {
        let mut table = SlotTable::new();
        table
            .insert_namespace(
                "currency",
                vec![
                    ("xp".to_string(), per_owner_number_slot(0.0)),
                    ("tokens".to_string(), per_owner_number_slot(10.0)),
                ],
            )
            .unwrap();
        assert!(table.get("currency.xp").unwrap().schema.per_owner);
        assert!(table.get("currency.tokens").unwrap().schema.per_owner);
        table
            .get_mut("currency.xp")
            .unwrap()
            .set_per_seat_value(Seat(7), SlotValue::Number(100.0));
        table
            .get_mut("currency.tokens")
            .unwrap()
            .set_per_seat_value(Seat(7), SlotValue::Number(50.0));

        table.clear_per_seat_values(Seat(7));

        assert_slot_number_eq(
            table.get("currency.xp").unwrap().per_seat_value(Seat(7)),
            0.0,
        );
        assert_slot_number_eq(
            table
                .get("currency.tokens")
                .unwrap()
                .per_seat_value(Seat(7)),
            10.0,
        );
        assert_slot_number_eq(table.get("currency.xp").unwrap().value.as_ref(), 0.0);
    }

    #[test]
    fn new_registers_engine_player_namespace() {
        let table = SlotTable::new();
        for name in [
            "player.ammo",
            "player.ammoReserve",
            "player.health",
            "player.maxHealth",
            "player.weaponCooldownMs",
        ] {
            let slot = table.get(name).expect("engine slot should exist");
            assert_eq!(slot.schema.slot_type, SlotType::Number);
            assert_eq!(slot.schema.ownership, SlotOwnership::Engine);
            assert!(slot.schema.readonly);
            assert_eq!(slot.schema.default, None);
            assert_eq!(slot.value, None);
        }
        assert_eq!(
            table.get("player.health").unwrap().schema.range,
            None,
            "current health range is attached dynamically when the pawn materializes",
        );
        assert_eq!(
            table.get("player.maxHealth").unwrap().schema.range,
            Some(NumericRange {
                min: 1.0,
                max: f32::INFINITY,
            }),
            "max health carries static finite-number validation",
        );
        assert_eq!(
            table.get("player.weaponCooldownMs").unwrap().schema.range,
            Some(NumericRange {
                min: 0.0,
                max: f32::INFINITY,
            }),
            "weapon cooldown carries a non-negative millisecond range",
        );
        assert!(table.get("player.ammo").is_some());
        assert!(table.get("player.ammoReserve").is_some());
        for (name, slot_type, default) in [
            (
                "player.weapon.current",
                SlotType::String,
                SlotValue::String(String::new()),
            ),
            (
                "player.weapon.pending",
                SlotType::String,
                SlotValue::String(String::new()),
            ),
            (
                "player.weapon.switching",
                SlotType::Boolean,
                SlotValue::Boolean(false),
            ),
        ] {
            let slot = table
                .get(name)
                .expect("local weapon display slot should exist");
            assert_eq!(slot.schema.slot_type, slot_type);
            assert_eq!(slot.schema.default, Some(default.clone()));
            assert_eq!(slot.value, Some(default));
            assert_eq!(slot.schema.network, ReplicationScope::None);
            assert_eq!(slot.schema.ownership, SlotOwnership::Engine);
            assert!(slot.schema.readonly);
        }
    }

    #[test]
    fn new_registers_engine_screen_flash_slot() {
        // `screen.flash` is the engine-owned, engine-decayed flash surface: a
        // readonly (to scripts) Array slot defaulting to transparent so the
        // bound full-screen panel renders nothing until a flash fires.
        let table = SlotTable::new();
        let slot = table
            .get("screen.flash")
            .expect("engine screen.flash slot exists");
        assert_eq!(slot.schema.slot_type, SlotType::Array);
        assert_eq!(slot.schema.ownership, SlotOwnership::Engine);
        assert!(slot.schema.readonly);
        assert!(!slot.schema.persist);
        assert_eq!(slot.value, Some(SlotValue::Array(vec![0.0, 0.0, 0.0, 0.0])));
    }

    #[test]
    fn new_registers_engine_screen_vignette_slot() {
        // `screen.vignette` is the engine-owned vignette surface (SE): a readonly
        // (to scripts) RGBA Array slot (`a` = strength) defaulting to all-zero so
        // the later GPU consumer collapses to identity until a vignette fires.
        let table = SlotTable::new();
        let slot = table
            .get("screen.vignette")
            .expect("engine screen.vignette slot exists");
        assert_eq!(slot.schema.slot_type, SlotType::Array);
        assert_eq!(slot.schema.ownership, SlotOwnership::Engine);
        assert!(slot.schema.readonly);
        assert!(!slot.schema.persist);
        assert_eq!(slot.value, Some(SlotValue::Array(vec![0.0, 0.0, 0.0, 0.0])));
    }

    #[test]
    fn new_registers_engine_screen_shake_slot() {
        // `screen.shake` is the engine-owned screen-shake offset surface (SE): a
        // readonly (to scripts) `[dx, dy]` Array slot defaulting to exact zero so
        // there is no displacement at rest.
        let table = SlotTable::new();
        let slot = table
            .get("screen.shake")
            .expect("engine screen.shake slot exists");
        assert_eq!(slot.schema.slot_type, SlotType::Array);
        assert_eq!(slot.schema.ownership, SlotOwnership::Engine);
        assert!(slot.schema.readonly);
        assert!(!slot.schema.persist);
        assert_eq!(slot.value, Some(SlotValue::Array(vec![0.0, 0.0])));
    }

    #[test]
    fn new_registers_engine_input_mode_slot() {
        // `input.mode` is the engine-owned pointer-vs-focus interaction mode: a
        // readonly (to scripts) Enum slot constrained to `"pointer"`/`"focus"`,
        // defaulting to `"focus"`. App-side input-phase composition writes it.
        let table = SlotTable::new();
        let slot = table
            .get("input.mode")
            .expect("engine input.mode slot exists");
        assert_eq!(
            slot.schema.slot_type,
            SlotType::Enum {
                values: vec!["pointer".to_string(), "focus".to_string()],
            }
        );
        assert_eq!(slot.schema.ownership, SlotOwnership::Engine);
        assert!(slot.schema.readonly);
        assert!(!slot.schema.persist);
        assert_eq!(slot.value, Some(SlotValue::Enum("focus".to_string())));
    }

    #[test]
    fn new_registers_engine_ui_text_entry_slot_writable() {
        // `ui.textEntry` is the engine-owned WRITABLE String surface the
        // text-edit reactions mutate. Unlike the readonly engine proxies, it is
        // a valid setState / text-edit write target. Defaults to empty.
        let table = SlotTable::new();
        let slot = table
            .get("ui.textEntry")
            .expect("engine ui.textEntry slot exists");
        assert_eq!(slot.schema.slot_type, SlotType::String);
        assert_eq!(slot.schema.ownership, SlotOwnership::Engine);
        assert!(!slot.schema.readonly, "ui.textEntry must be writable");
        assert!(!slot.schema.persist);
        assert_eq!(slot.value, Some(SlotValue::String(String::new())));
    }

    #[test]
    fn new_registers_writable_engine_option_slots() {
        let table = SlotTable::new();

        for name in [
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
        ] {
            let slot = table.get(name).expect("engine option slot exists");
            assert_eq!(slot.schema.ownership, SlotOwnership::Engine);
            assert!(!slot.schema.readonly, "{name} must be writable");
            assert!(!slot.schema.persist, "PlayerOptions persists {name}");
            assert_eq!(slot.schema.network, ReplicationScope::None);
        }

        assert_eq!(
            table.get("options.crouchMode").unwrap().schema.slot_type,
            SlotType::Enum {
                values: vec!["hold".into(), "toggle".into()]
            }
        );
        assert_eq!(
            table.get("options.shadowQuality").unwrap().schema.slot_type,
            SlotType::Enum {
                values: vec!["low".into(), "medium".into(), "high".into()]
            }
        );
        // Surface Depth's vocabulary is deliberately off/on, not the
        // low/medium/high the other graphics tiers use: it is a cost lever.
        assert_eq!(
            table
                .get("options.surfaceDepthQuality")
                .unwrap()
                .schema
                .slot_type,
            SlotType::Enum {
                values: vec!["off".into(), "on".into()]
            }
        );
        assert_eq!(
            table.get("options.surfaceDepthQuality").unwrap().value,
            Some(SlotValue::Enum("on".into())),
            "the feature ships on; Off is an escape hatch",
        );
        // Reflections put Off and the probe-only Low below the screen-space
        // tiers and default to High; the player picks cost, never the
        // author's style.
        assert_eq!(
            table
                .get("options.reflectionQuality")
                .unwrap()
                .schema
                .slot_type,
            SlotType::Enum {
                values: vec![
                    "off".into(),
                    "low".into(),
                    "medium".into(),
                    "high".into(),
                    "very_high".into(),
                    "ultra".into(),
                ]
            }
        );
        assert_eq!(
            table.get("options.reflectionQuality").unwrap().value,
            Some(SlotValue::Enum("high".into())),
        );
        assert_eq!(
            table
                .get("options.renderResolution")
                .unwrap()
                .schema
                .slot_type,
            SlotType::Enum {
                values: vec![
                    "auto".into(),
                    "native".into(),
                    "half".into(),
                    "third".into(),
                    "quarter".into(),
                ]
            }
        );
        assert_eq!(
            table.get("options.renderResolution").unwrap().value,
            Some(SlotValue::Enum("auto".into())),
        );
    }

    #[test]
    fn namespace_insert_is_atomic_on_slot_collision() {
        let mut table = SlotTable::new();
        table
            .insert("audio.music".to_string(), number_slot(0.5))
            .unwrap();

        let before = table.len();
        let err = table
            .insert_namespace(
                "audio",
                vec![
                    ("master".to_string(), number_slot(1.0)),
                    ("music".to_string(), number_slot(1.0)),
                ],
            )
            .unwrap_err();

        assert_eq!(
            err,
            NamespaceInsertError::SlotCollision {
                name: "audio.music".to_string()
            }
        );
        assert_eq!(table.len(), before);
        assert!(table.get("audio.master").is_none());
    }

    #[test]
    fn namespace_insert_rejects_dotted_prefix_collisions() {
        let mut table = SlotTable::new();
        for namespace in ["player", "player.stats"] {
            let err = table
                .insert_namespace(namespace, vec![("shield".to_string(), number_slot(100.0))])
                .unwrap_err();
            assert!(matches!(
                err,
                NamespaceInsertError::NamespaceCollision { .. }
            ));
        }
        assert!(table.get("player.shield").is_none());
        assert!(table.get("player.stats.shield").is_none());
    }

    #[test]
    fn namespace_insert_rejects_reserved_dispatch_prefix() {
        let mut table = SlotTable::new();
        let error = table
            .insert_namespace("@tick", vec![("value".to_string(), number_slot(0.0))])
            .unwrap_err();
        assert_eq!(
            error,
            NamespaceInsertError::ReservedNamespace {
                namespace: "@tick".to_string()
            }
        );
        assert!(table.get("@tick.value").is_none());
    }

    #[test]
    fn namespace_insert_rejects_colons_in_authored_names() {
        let mut table = SlotTable::new();

        let namespace_error = table
            .insert_namespace("mod:state", vec![("value".to_string(), number_slot(0.0))])
            .expect_err("a namespace colon must be rejected");
        assert_eq!(
            namespace_error,
            NamespaceInsertError::NamespaceContainsColon {
                namespace: "mod:state".to_string(),
            }
        );

        let slot_error = table
            .insert_namespace("mod", vec![("state:value".to_string(), number_slot(0.0))])
            .expect_err("a slot-name colon must be rejected");
        assert_eq!(
            slot_error,
            NamespaceInsertError::SlotNameContainsColon {
                slot_name: "state:value".to_string(),
            }
        );
    }

    #[test]
    fn reconcile_identical_schema_preserves_current_value() {
        let mut table = SlotTable::new();
        let declaration = StoreDeclaration {
            namespace: "audio".to_string(),
            records: vec![("master".to_string(), number_slot(1.0))],
            run_scoped: BTreeSet::new(),
        };
        let mut first = StoreDeclarationSet::default();
        first.add(declaration.clone()).unwrap();
        let plan = table.plan_reconcile(&first).unwrap();
        table.apply_reconcile_plan(plan);
        table.get_mut("audio.master").unwrap().value = Some(SlotValue::Number(0.25));

        let mut repeated = StoreDeclarationSet::default();
        repeated.add(declaration).unwrap();
        let plan = table.plan_reconcile(&repeated).unwrap();
        assert_eq!(plan.added_namespace_count(), 0);
        table.apply_reconcile_plan(plan);

        assert_eq!(
            table
                .get("audio.master")
                .and_then(|slot| slot.value.as_ref()),
            Some(&SlotValue::Number(0.25))
        );
    }

    #[test]
    fn set_engine_numeric_range_installs_range_and_reclamps_current_value() {
        // The `player.health` model: an engine-owned readonly number slot gains
        // its `[0, max]` range only when the producer materializes. Installing
        // the range must re-clamp a value already present (here, above the new
        // max) so the table never holds an out-of-range value.
        let mut table = SlotTable::new();
        table.get_mut("player.health").unwrap().value = Some(SlotValue::Number(150.0));

        table
            .set_engine_numeric_range(
                "player.health",
                NumericRange {
                    min: 0.0,
                    max: 100.0,
                },
            )
            .unwrap();

        let slot = table.get("player.health").unwrap();
        assert_eq!(
            slot.schema.range,
            Some(NumericRange {
                min: 0.0,
                max: 100.0
            })
        );
        assert_eq!(
            slot.value,
            Some(SlotValue::Number(100.0)),
            "current value re-clamps into the freshly-installed range"
        );
    }

    #[test]
    fn set_engine_numeric_range_rejects_non_engine_and_non_numeric_slots() {
        let mut table = SlotTable::new();
        // Mod-owned slot: range mutation is engine-only.
        table
            .insert("audio.master".to_string(), number_slot(0.5))
            .unwrap();
        assert!(matches!(
            table
                .set_engine_numeric_range("audio.master", NumericRange { min: 0.0, max: 1.0 })
                .unwrap_err(),
            SlotRangeError::NotEngineOwned { .. }
        ));
        // Unknown slot.
        assert!(matches!(
            table
                .set_engine_numeric_range("player.missing", NumericRange { min: 0.0, max: 1.0 })
                .unwrap_err(),
            SlotRangeError::UnknownSlot { .. }
        ));
        // Engine-owned but non-numeric slot: range mutation requires a number type.
        table
            .insert(
                "engine.flag".to_string(),
                SlotRecord::new(SlotSchema {
                    slot_type: SlotType::Boolean,
                    default: Some(SlotValue::Boolean(false)),
                    range: None,
                    persist: false,
                    readonly: true,
                    ownership: SlotOwnership::Engine,
                    network: ReplicationScope::None,
                    per_owner: false,
                    accumulate: None,
                }),
            )
            .unwrap();
        assert!(matches!(
            table
                .set_engine_numeric_range("engine.flag", NumericRange { min: 0.0, max: 1.0 })
                .unwrap_err(),
            SlotRangeError::NotNumeric { .. }
        ));
    }

    #[test]
    fn reconcile_rejects_changed_schema_without_partial_commit() {
        let mut table = SlotTable::new();
        table
            .insert_namespace("audio", vec![("master".to_string(), number_slot(1.0))])
            .unwrap();

        let mut declarations = StoreDeclarationSet::default();
        declarations
            .add(StoreDeclaration {
                namespace: "video".to_string(),
                records: vec![("gamma".to_string(), number_slot(1.0))],
                run_scoped: BTreeSet::new(),
            })
            .unwrap();
        declarations
            .add(StoreDeclaration {
                namespace: "audio".to_string(),
                records: vec![
                    ("master".to_string(), number_slot(1.0)),
                    ("music".to_string(), number_slot(0.5)),
                ],
                run_scoped: BTreeSet::new(),
            })
            .unwrap();

        let err = table.plan_reconcile(&declarations).unwrap_err();
        assert_eq!(
            err,
            NamespaceInsertError::IncompatibleSchema {
                namespace: "audio".to_string()
            }
        );
        assert!(table.get("video.gamma").is_none());
    }

    // A `persist: true` → `persist: "run"` edit leaves `SlotSchema` equal, so
    // the live table's run-scope membership is what makes it a changed schema.
    #[test]
    fn reconcile_rejects_changed_persist_scope_and_accepts_the_same_scope() {
        let persisted = || {
            let mut record = number_slot(0.0);
            record.schema.persist = true;
            record
        };
        let declaration = |run_scoped: &[&str]| {
            let mut set = StoreDeclarationSet::default();
            set.add(StoreDeclaration {
                namespace: "run".to_string(),
                records: vec![("generator".to_string(), persisted())],
                run_scoped: run_scoped.iter().map(|name| name.to_string()).collect(),
            })
            .unwrap();
            set
        };
        let mut table = SlotTable::new();
        let plan = table.plan_reconcile(&declaration(&["generator"])).unwrap();
        table.apply_reconcile_plan(plan);

        let same = table.plan_reconcile(&declaration(&["generator"])).unwrap();
        assert_eq!(same.added_namespace_count(), 0);
        assert_eq!(
            table.plan_reconcile(&declaration(&[])).unwrap_err(),
            NamespaceInsertError::IncompatibleSchema {
                namespace: "run".to_string()
            }
        );
    }
}
