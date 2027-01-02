// Runtime `BindingScope` adapters for store-backed state and ephemeral dispatch inputs.
// Governing contract: `context/lib/scripting.md` §§11–12.

// `StoreScope` bridges the IR evaluator to the live `SlotTable` through a
// captured `ScriptCtx`; it projects `Number`/`Boolean` slots into the IR value
// model and gates writes by a capability `mode` mirroring the engine-bypass vs
// script-gated split in `primitives::store`.

use std::cell::RefCell;
use std::collections::HashMap;

use crate::attack_mode_inputs::{
    ATTACK_MODE_INPUT_PREFIX, LOCAL_ATTACK_MODE_SLOT, resolve_attack_mode_number,
};
use crate::components::entity_state::EntityStateComponent;
use crate::components::health::{IMPACT_DISPATCH_INPUTS, IMPACT_SOURCE_TOKEN, ImpactDispatch};
use crate::ctx::ScriptCtx;
use crate::group_resolution::is_player_pawn;
use crate::ir::scope::{BindingScope, ResolvedInput, ResolvedOutput};
use crate::ir::{IrType, IrValue};
use crate::life_state_inputs::{
    LIFE_STATE_INPUT_PREFIX, life_state_name_declared, player_life_state, resolve_life_state_id,
};
use crate::player_event_scope::EVENT_PLAYER_TOKEN;
use crate::player_slots::{PlayerSlot, player_limit_now, player_slot_value};
use crate::registry::{EntityId, EntityRegistry};
use crate::slot_table::{SlotType, SlotValue};
use crate::store_bridge::write_store_slot;
use postretro_foundation::Seat;

/// Write-capability mode for a [`StoreScope`]. Mirrors the two write paths in
/// `primitives::store`: an engine-policy program bypasses the readonly flag
/// (engine systems own those slots), while a script-authored program is gated
/// by it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StoreCapability {
    /// Engine-policy IR (e.g. shield recharge). `resolve_output` grants a write
    /// handle for *any* projectable slot, readonly included; `write` delegates
    /// to the validated engine-bypass path.
    Engine,
    /// Script-authored IR (the deferred UI `setState`). `resolve_output` grants
    /// a handle only for non-readonly projectable slots; a readonly slot is
    /// denied at bind.
    Script,
}

/// A resolved store handle: the slot's stable dotted name plus its projected IR
/// type. Owning the name keeps the handle valid for the program's lifetime
/// without borrowing the table; the type is cached so `read` need not re-derive
/// it from the live slot.
#[derive(Clone, Debug)]
pub struct StoreHandle {
    name: String,
    ir_type: IrType,
    /// A name test over a local string fact: true while the slot holds the
    /// name (`inLifeState`, `attackMode.is`).
    equals: Option<(&'static str, String)>,
}

impl StoreHandle {
    pub(crate) fn name(&self) -> &str {
        &self.name
    }

    pub(crate) fn ir_type(&self) -> IrType {
        self.ir_type
    }

    /// This handle's value in a snapshot of slot values, `None` where the
    /// snapshot holds none.
    pub(crate) fn sample(&self, slots: &HashMap<String, SlotValue>) -> Option<IrValue> {
        if let Some((slot, expected)) = &self.equals {
            return match slots.get(*slot)? {
                SlotValue::String(current) => Some(IrValue::Bool(current == expected)),
                _ => None,
            };
        }
        StoreScope::project_slot_value(self.ir_type, slots.get(&self.name))
    }
}

/// Binds and evaluates IR against the engine-global [`SlotTable`] via a captured
/// [`ScriptCtx`]. Cloning the ctx is cheap (it bumps `Rc`s); the scope owns its
/// clone so it can read and write the live table without an external borrow.
///
/// Bound directly, it is the local crossing scope, so it resolves
/// `inLifeState` against this machine's own state. [`DispatchScope`] refuses
/// that read before delegating here, and [`PlayerConditionScope`] binds it to
/// the evaluated player first.
///
/// [`PlayerConditionScope`]: crate::ir_player_scope::PlayerConditionScope
pub struct StoreScope {
    ctx: ScriptCtx,
    mode: StoreCapability,
}

impl StoreScope {
    /// Whether the committed vocabulary declares layer kind `name`: a layer
    /// read of any other name fails its bind.
    pub fn declares_defense_layer(&self, name: &str) -> bool {
        self.ctx
            .registry
            .borrow()
            .defense_vocabulary()
            .layer_index(name)
            .is_some()
    }

    /// Whether the committed vocabulary declares resource `name`: a resource
    /// read of any other name fails its bind.
    pub fn declares_resource(&self, name: &str) -> bool {
        self.ctx
            .registry
            .borrow()
            .resources()
            .index_of(name)
            .is_some()
    }

    /// An engine-policy scope: writes bypass the readonly flag through the
    /// validated engine path.
    pub fn engine(ctx: ScriptCtx) -> Self {
        Self {
            ctx,
            mode: StoreCapability::Engine,
        }
    }

    /// A script-capability scope: readonly slots are denied a write handle at
    /// bind; granted writes flow through the same validated engine write path.
    pub fn script(ctx: ScriptCtx) -> Self {
        Self {
            ctx,
            mode: StoreCapability::Script,
        }
    }

    /// Project a slot's declared type into the IR value model, or `None` for the
    /// non-projectable kinds (`String`/`Enum`/`Array`).
    pub fn project(slot_type: &SlotType) -> Option<IrType> {
        match slot_type {
            SlotType::Number => Some(IrType::Number),
            SlotType::Boolean => Some(IrType::Bool),
            SlotType::String | SlotType::Enum { .. } | SlotType::Array => None,
        }
    }

    /// Project a present value of the declared type; `None` when absent or of
    /// another type.
    pub(crate) fn project_slot_value(
        ir_type: IrType,
        value: Option<&SlotValue>,
    ) -> Option<IrValue> {
        match (ir_type, value?) {
            (IrType::Number, SlotValue::Number(value)) => Some(IrValue::Number(*value)),
            (IrType::Bool, SlotValue::Boolean(value)) => Some(IrValue::Bool(*value)),
            _ => None,
        }
    }

    pub(crate) fn project_value(ir_type: IrType, value: Option<&SlotValue>) -> IrValue {
        match (ir_type, value) {
            (IrType::Number, Some(SlotValue::Number(value))) => IrValue::Number(*value),
            (IrType::Bool, Some(SlotValue::Boolean(value))) => IrValue::Bool(*value),
            // An absent value or a slot whose declaration changed after bind
            // is still total under the evaluator contract.
            (IrType::Number, _) => IrValue::Number(0.0),
            (IrType::Bool, _) => IrValue::Bool(false),
        }
    }

    pub(crate) fn life_state_id(&self, name: &str) -> Option<u8> {
        resolve_life_state_id(&self.ctx, name)
    }

    /// The interned number of a listed attack mode, at bind.
    pub(crate) fn attack_mode_number(&self, name: &str) -> Option<u32> {
        resolve_attack_mode_number(&self.ctx, name)
    }

    /// Resolve the addressable half of an owner store. Only a scope that
    /// publishes an owner — the impact source, the evaluated or event player —
    /// exposes this handle after it validates the owner token.
    pub(crate) fn resolve_owner_input(&self, name: &str) -> Option<ResolvedInput<StoreHandle>> {
        let table = self.ctx.slot_table.borrow();
        let record = table.get(name)?;
        if !record.schema.per_owner {
            return None;
        }
        let ir_type = Self::project(&record.schema.slot_type)?;
        Some(ResolvedInput {
            handle: StoreHandle {
                name: name.to_string(),
                ir_type,
                equals: None,
            },
            ir_type,
        })
    }

    /// A record's projected IR type and per-owner flag, for the pair read
    /// table (`ir/pair_scope.rs`).
    pub(crate) fn store_record(&self, name: &str) -> Option<(Option<IrType>, bool)> {
        let table = self.ctx.slot_table.borrow();
        let record = table.get(name)?;
        Some((
            Self::project(&record.schema.slot_type),
            record.schema.per_owner,
        ))
    }

    fn per_owner_slot(&self, name: &str) -> Option<bool> {
        self.ctx
            .slot_table
            .borrow()
            .get(name)
            .map(|record| record.schema.per_owner)
    }
}

/// A resolved input in a [`DispatchScope`]: either an index into its ephemeral
/// value snapshot or a handle delegated to its ambient [`StoreScope`].
#[derive(Clone, Debug)]
pub enum DispatchInputHandle {
    Dispatch(usize),
    Store(StoreHandle),
    /// `byPlayer(on.player)`: the event player's value. Self-describing, so a
    /// program bound against one player-event scope reads correctly through
    /// another.
    EventPlayer(EventPlayerHandle),
}

#[derive(Clone, Debug)]
pub enum EventPlayerHandle {
    /// An engine per-player slot, read from the fire's pawn snapshot.
    Engine(PlayerSlot),
    /// A mod per-owner slot, read for the fire's seat.
    Store(StoreHandle),
    /// A layer read, `player.defense.<name>[.capacity]`, by bound index. A
    /// pawn without that layer reads absent, as any event-player value with no
    /// source does: the read marks the fire missing and the caller warns and
    /// skips the write.
    Defense(usize),
    /// A resource read, `player.resource.<name>[.max]`, by bound index.
    Resource(usize),
    /// `occupancy.<tag>.inside`, by bound index.
    Inside(usize),
}

/// The event player a player-event fire seeds: their engine per-player values,
/// snapshotted so evaluation never borrows the registry the tick holds, and
/// their seat.
#[derive(Debug, Default)]
struct EventPlayerSnapshot {
    seat: Option<Seat>,
    engine: [Option<IrValue>; PlayerSlot::ALL.len()],
    /// The event player's layer reads.
    defense: crate::components::defense_layers::DefenseReads,
    /// The event player's resource reads.
    resource: crate::components::ammo_reserve::ResourceReads,
    /// Where the event player's body is.
    inside: crate::registry::InsideReads,
    /// Set when a read found no value; the caller skips the write.
    missing: std::cell::Cell<bool>,
}

/// Why an ephemeral dispatch input could not be seeded for an evaluation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DispatchSeedError {
    /// The name is not part of this dispatch source's fixed vocabulary.
    UnknownInput { name: String },
    /// The runtime value disagrees with the type projected when the program was
    /// bound. Callers should warn and skip evaluation rather than coercing it.
    TypeMismatch {
        name: &'static str,
        expected: IrType,
        actual: IrType,
    },
}

/// Layers per-dispatch ephemeral inputs over the ambient store namespace.
///
/// The vocabulary is fixed for the scope's lifetime, so bound dispatch handles
/// remain stable. Values are seeded in place before each evaluation; programs
/// bind once and observe the refreshed snapshot on every fire.
pub struct DispatchScope {
    store: StoreScope,
    inputs: &'static [(&'static str, IrType)],
    values: Box<[IrValue]>,
    /// `Some` only for a player-event scope: the one source that publishes
    /// `@player` as a read owner.
    event_player: Option<EventPlayerSnapshot>,
}

impl DispatchScope {
    /// An engine-policy dispatch scope whose delegated store writes bypass
    /// readonly through the validated engine path.
    pub fn engine(ctx: ScriptCtx, inputs: &'static [(&'static str, IrType)]) -> Self {
        Self::new(StoreScope::engine(ctx), inputs)
    }

    /// A script-capability dispatch scope whose delegated store writes are
    /// readonly-gated at bind.
    pub fn script(ctx: ScriptCtx, inputs: &'static [(&'static str, IrType)]) -> Self {
        Self::new(StoreScope::script(ctx), inputs)
    }

    /// A script-capability scope for player-event fires: it also resolves
    /// `byPlayer(on.player)` reads, against the player
    /// [`Self::seed_event_player`] names.
    pub fn player_event(ctx: ScriptCtx, inputs: &'static [(&'static str, IrType)]) -> Self {
        let mut scope = Self::new(StoreScope::script(ctx), inputs);
        scope.event_player = Some(EventPlayerSnapshot::default());
        scope
    }

    /// Name the event player for the next evaluations. `pawn` is read through
    /// the shared per-pawn lookup now, each limit as its expression reads now: the
    /// sale this answers may have raised one. A missing value stays missing.
    pub fn seed_event_player(&mut self, registry: &EntityRegistry, pawn: Option<EntityId>) {
        let Some(snapshot) = self.event_player.as_mut() else {
            return;
        };
        snapshot.seat = pawn.and_then(|pawn| registry.seat_for_pawn(pawn));
        for slot in PlayerSlot::ALL {
            snapshot.engine[slot.index()] = pawn.and_then(|pawn| {
                if let Some(limit) = player_limit_now(registry, *slot, pawn) {
                    return Some(IrValue::Number(limit));
                }
                StoreScope::project_slot_value(
                    slot.ir_type(),
                    player_slot_value(registry, *slot, pawn).as_ref(),
                )
            });
        }
        snapshot.defense.seed_now(registry, pawn);
        snapshot.resource.seed_now(registry, pawn);
        snapshot.inside.seed(registry, pawn);
        snapshot.missing.set(false);
    }

    /// Whether an evaluation since the last seed read an event-player value
    /// that does not exist, clearing the flag. The caller warn-skips rather
    /// than writing a value built from a default.
    pub fn take_missing_event_player_value(&self) -> bool {
        self.event_player
            .as_ref()
            .is_some_and(|snapshot| snapshot.missing.replace(false))
    }

    fn read_event_player(&self, handle: &EventPlayerHandle) -> IrValue {
        let (ir_type, value) = match handle {
            EventPlayerHandle::Engine(slot) => (
                slot.ir_type(),
                self.event_player
                    .as_ref()
                    .and_then(|snapshot| snapshot.engine[slot.index()]),
            ),
            EventPlayerHandle::Defense(index) => (
                IrType::Number,
                self.event_player
                    .as_ref()
                    .and_then(|snapshot| snapshot.defense.get(*index).map(IrValue::Number)),
            ),
            EventPlayerHandle::Resource(index) => (
                IrType::Number,
                self.event_player
                    .as_ref()
                    .and_then(|snapshot| snapshot.resource.get(*index).map(IrValue::Number)),
            ),
            EventPlayerHandle::Inside(index) => (
                IrType::Bool,
                self.event_player
                    .as_ref()
                    .and_then(|snapshot| snapshot.inside.get(*index).map(IrValue::Bool)),
            ),
            EventPlayerHandle::Store(handle) => {
                let seat = self
                    .event_player
                    .as_ref()
                    .and_then(|snapshot| snapshot.seat);
                let table = self.store.ctx.slot_table.borrow();
                let value = seat.and_then(|seat| {
                    StoreScope::project_slot_value(
                        handle.ir_type,
                        table.get(&handle.name)?.per_seat_value(seat),
                    )
                });
                (handle.ir_type, value)
            }
        };
        value.unwrap_or_else(|| {
            if let Some(snapshot) = self.event_player.as_ref() {
                snapshot.missing.set(true);
            }
            ir_type.zero()
        })
    }

    fn new(store: StoreScope, inputs: &'static [(&'static str, IrType)]) -> Self {
        let values = inputs
            .iter()
            .map(|(_, ir_type)| match ir_type {
                IrType::Number => IrValue::Number(0.0),
                IrType::Bool => IrValue::Bool(false),
            })
            .collect();
        Self {
            store,
            inputs,
            values,
            event_player: None,
        }
    }

    /// Seed one ephemeral input for the next evaluation.
    ///
    /// A mismatched type or a name outside the fixed vocabulary is refused and
    /// leaves the snapshot unchanged.
    pub fn seed(&mut self, name: &str, value: IrValue) -> Result<(), DispatchSeedError> {
        let Some(index) = self
            .inputs
            .iter()
            .position(|(input_name, _)| *input_name == name)
        else {
            return Err(DispatchSeedError::UnknownInput {
                name: name.to_string(),
            });
        };
        let (input_name, expected) = self.inputs[index];
        let actual = value.ir_type();
        if actual != expected {
            return Err(DispatchSeedError::TypeMismatch {
                name: input_name,
                expected,
                actual,
            });
        }
        self.values[index] = value;
        Ok(())
    }
}

impl BindingScope for DispatchScope {
    type InputHandle = DispatchInputHandle;
    type OutputHandle = StoreHandle;

    fn resolve_input(&self, name: &str) -> Option<ResolvedInput<Self::InputHandle>> {
        // The ambient store answers `inLifeState` with this machine's own
        // state. That is a local crossing's meaning; in an impact, trigger,
        // system or player-event body it would silently test the host.
        if name.starts_with(LIFE_STATE_INPUT_PREFIX) {
            log::error!(
                "[Scripting] cannot bind `{name}`: inLifeState reads only in player-event conditions (the evaluated player) and onStateCrossing predicates (this machine's player)"
            );
            return None;
        }
        if name.starts_with(ATTACK_MODE_INPUT_PREFIX) {
            log::error!(
                "[Scripting] cannot bind `{name}`: attackMode.is reads only in player-event conditions (the evaluated player) and local reads such as onStateCrossing predicates and HUD bindings (this machine's player)"
            );
            return None;
        }
        if name.starts_with('@') {
            let handle = self
                .inputs
                .iter()
                .position(|(input_name, _)| *input_name == name)?;
            return Some(ResolvedInput {
                handle: DispatchInputHandle::Dispatch(handle),
                ir_type: self.inputs[handle].1,
            });
        }

        self.store
            .resolve_input(name)
            .map(|resolved| ResolvedInput {
                handle: DispatchInputHandle::Store(resolved.handle),
                ir_type: resolved.ir_type,
            })
    }

    fn resolve_owned_input(
        &self,
        name: &str,
        owner: &str,
    ) -> Option<ResolvedInput<Self::InputHandle>> {
        if self.event_player.is_none() || owner != EVENT_PLAYER_TOKEN {
            return None;
        }
        if let Some(slot) = PlayerSlot::from_name(name) {
            return Some(ResolvedInput {
                handle: DispatchInputHandle::EventPlayer(EventPlayerHandle::Engine(slot)),
                ir_type: slot.ir_type(),
            });
        }
        if let Some((layer, capacity)) = crate::player_slots::defense_slot(name) {
            if !self.store.declares_defense_layer(layer) {
                return None;
            }
            let snapshot = self.event_player.as_ref()?;
            return Some(ResolvedInput {
                handle: DispatchInputHandle::EventPlayer(EventPlayerHandle::Defense(
                    snapshot.defense.bind(layer, capacity),
                )),
                ir_type: IrType::Number,
            });
        }
        if let Some((resource, max)) = crate::player_slots::resource_slot(name) {
            if !self.store.declares_resource(resource) {
                return None;
            }
            let snapshot = self.event_player.as_ref()?;
            return Some(ResolvedInput {
                handle: DispatchInputHandle::EventPlayer(EventPlayerHandle::Resource(
                    snapshot.resource.bind(resource, max),
                )),
                ir_type: IrType::Number,
            });
        }
        if let Some(tag) = crate::player_slots::inside_slot(name) {
            let snapshot = self.event_player.as_ref()?;
            return Some(ResolvedInput {
                handle: DispatchInputHandle::EventPlayer(EventPlayerHandle::Inside(
                    snapshot.inside.bind(tag),
                )),
                ir_type: IrType::Bool,
            });
        }
        self.store
            .resolve_owner_input(name)
            .map(|resolved| ResolvedInput {
                handle: DispatchInputHandle::EventPlayer(EventPlayerHandle::Store(resolved.handle)),
                ir_type: resolved.ir_type,
            })
    }

    fn resolve_output(&self, name: &str) -> Option<ResolvedOutput<Self::OutputHandle>> {
        self.store.resolve_output(name)
    }

    fn read(&self, handle: &Self::InputHandle) -> IrValue {
        match handle {
            DispatchInputHandle::Dispatch(index) => self.values[*index],
            DispatchInputHandle::Store(handle) => self.store.read(handle),
            DispatchInputHandle::EventPlayer(handle) => self.read_event_player(handle),
        }
    }

    fn write(&mut self, handle: &Self::OutputHandle, value: IrValue) {
        self.store.write(handle, value);
    }
}

#[path = "entity_scope.rs"]
mod entity_scope;
pub use entity_scope::{
    ENTITY_STATE_INPUT_PREFIX, EntityInputHandle, EntityOutputHandle, EntityScope,
};

impl BindingScope for StoreScope {
    type InputHandle = StoreHandle;
    type OutputHandle = StoreHandle;

    fn resolve_input(&self, name: &str) -> Option<ResolvedInput<StoreHandle>> {
        if let Some(mode) = name.strip_prefix(ATTACK_MODE_INPUT_PREFIX) {
            resolve_attack_mode_number(&self.ctx, mode)?;
            return Some(ResolvedInput {
                handle: StoreHandle {
                    name: name.to_string(),
                    ir_type: IrType::Bool,
                    equals: Some((LOCAL_ATTACK_MODE_SLOT, mode.to_string())),
                },
                ir_type: IrType::Bool,
            });
        }
        if let Some(state) = name.strip_prefix(LIFE_STATE_INPUT_PREFIX) {
            self.life_state_id(state)?;
            return Some(ResolvedInput {
                handle: StoreHandle {
                    name: name.to_string(),
                    ir_type: IrType::Bool,
                    equals: Some(("player.lifeState", state.to_string())),
                },
                ir_type: IrType::Bool,
            });
        }
        let table = self.ctx.slot_table.borrow();
        let record = table.get(name)?;
        // Bare reads are scalar projections. A per-owner slot has no
        // meaningful scalar owner here, so only the impact scope's explicit
        // owner resolver may bind it.
        if record.schema.per_owner {
            return None;
        }
        let ir_type = Self::project(&record.schema.slot_type)?;
        Some(ResolvedInput {
            handle: StoreHandle {
                name: name.to_string(),
                ir_type,
                equals: None,
            },
            ir_type,
        })
    }

    fn resolve_output(&self, name: &str) -> Option<ResolvedOutput<StoreHandle>> {
        let table = self.ctx.slot_table.borrow();
        let record = table.get(name)?;
        // A per-owner value must travel through an owner-addressed command.
        // Returning no ordinary output handle rejects a bare `slot.set` at
        // bind, before it could silently overwrite the scalar projection.
        if record.schema.per_owner {
            return None;
        }
        let ir_type = Self::project(&record.schema.slot_type)?;
        // Script-capability scopes cannot write readonly slots — deny the handle
        // at bind so the write path is never reached for them. Engine scopes
        // bypass readonly, matching `write_store_slot`'s engine-bypass policy.
        if self.mode == StoreCapability::Script && record.schema.readonly {
            return None;
        }
        Some(ResolvedOutput {
            handle: StoreHandle {
                name: name.to_string(),
                ir_type,
                equals: None,
            },
            ir_type,
        })
    }

    fn read(&self, handle: &StoreHandle) -> IrValue {
        // Alloc-free re-hash through the existing `get(&str)`; no new store API.
        let table = self.ctx.slot_table.borrow();
        if let Some((slot, expected)) = &handle.equals {
            let matches = table.get(slot).is_some_and(|record| {
                matches!(&record.value, Some(SlotValue::String(current)) if current == expected)
            });
            return IrValue::Bool(matches);
        }
        let value = table
            .get(&handle.name)
            .and_then(|record| record.value.as_ref());
        Self::project_value(handle.ir_type, value)
    }

    fn write(&mut self, handle: &StoreHandle, value: IrValue) {
        // Both modes funnel the engine-validated `write_store_slot` (type/range
        // validation, clamp-with-warning). The capability difference is enforced
        // at bind: Script mode never resolves a readonly output, so reaching
        // here means the write is permitted. We deliberately do not duplicate
        // the script-gated readonly *re-check* — bind already denied it, and the
        // typed (Number/Bool) values eval produces are never the non-projectable
        // kinds the script path additionally guards.
        let slot_value = match value {
            IrValue::Number(n) => SlotValue::Number(n),
            IrValue::Bool(b) => SlotValue::Boolean(b),
        };
        // A failed write (unknown slot / type mismatch) cannot arise for a
        // bound handle against a stable table; if it somehow does, the engine
        // path logs and we drop the error rather than panicking per-tick.
        let _ = write_store_slot(&self.ctx, &handle.name, slot_value);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::eval::{eval_and_write, eval_value};
    use crate::ir::test_scope::{StubScope, StubWrite};
    use crate::ir::{BakedIr, BindError, CURRENT_IR_VERSION, IrNode, bind};
    use crate::slot_table::{
        NumericRange, SlotOwnership, SlotRecord, SlotSchema, SlotType, SlotValue,
    };
    use log::Level;
    use postretro_test_log_capture::LogCapture;

    const EPSILON: f32 = 1e-6;
    const TEST_DISPATCH_INPUTS: [(&str, IrType); 2] =
        [("@rising", IrType::Bool), ("@dt", IrType::Number)];

    fn num(v: f32) -> Box<IrNode> {
        Box::new(IrNode::Const {
            value: IrValue::Number(v),
        })
    }

    fn input(name: &str) -> Box<IrNode> {
        Box::new(IrNode::Input {
            name: name.to_string(),
            owner: None,
        })
    }

    fn owned_input(name: &str) -> Box<IrNode> {
        Box::new(IrNode::Input {
            name: name.to_string(),
            owner: Some(IMPACT_SOURCE_TOKEN.to_string()),
        })
    }

    fn read_only(root: IrNode) -> BakedIr {
        BakedIr {
            version: CURRENT_IR_VERSION,
            output: None,
            root,
        }
    }

    fn assert_number(value: IrValue, expected: f32) {
        match value {
            IrValue::Number(actual) => assert!(
                (actual - expected).abs() <= EPSILON,
                "expected {expected}, got {actual}"
            ),
            other => panic!("expected a number, got {other:?}"),
        }
    }

    fn number_slot(value: f32, readonly: bool) -> SlotRecord {
        SlotRecord::new(SlotSchema {
            slot_type: SlotType::Number,
            default: Some(SlotValue::Number(value)),
            range: Some(NumericRange {
                min: 0.0,
                max: 100.0,
            }),
            persist: false,
            readonly,
            ownership: if readonly {
                SlotOwnership::Engine
            } else {
                SlotOwnership::Mod
            },
            network: crate::slot_table::ReplicationScope::None,
            per_owner: false,
            accumulate: None,
        })
    }

    fn per_owner_number_slot(value: f32) -> SlotRecord {
        let mut record = number_slot(value, false);
        record.schema.per_owner = true;
        record
    }

    fn bool_slot(value: bool) -> SlotRecord {
        SlotRecord::new(SlotSchema {
            slot_type: SlotType::Boolean,
            default: Some(SlotValue::Boolean(value)),
            range: None,
            persist: false,
            readonly: false,
            ownership: SlotOwnership::Mod,
            network: crate::slot_table::ReplicationScope::None,
            per_owner: false,
            accumulate: None,
        })
    }

    fn string_slot() -> SlotRecord {
        SlotRecord::new(SlotSchema {
            slot_type: SlotType::String,
            default: Some(SlotValue::String("x".to_string())),
            range: None,
            persist: false,
            readonly: false,
            ownership: SlotOwnership::Mod,
            network: crate::slot_table::ReplicationScope::None,
            per_owner: false,
            accumulate: None,
        })
    }

    /// A ctx seeded with: `test.number` (writable, value 25), `test.flag`
    /// (bool true), `test.label` (string — non-projectable), and the built-in
    /// readonly `player.health`.
    fn seeded_ctx() -> ScriptCtx {
        let ctx = ScriptCtx::new();
        {
            let mut table = ctx.slot_table.borrow_mut();
            table
                .insert("test.number".to_string(), number_slot(25.0, false))
                .unwrap();
            table
                .insert("test.flag".to_string(), bool_slot(true))
                .unwrap();
            table
                .insert("test.label".to_string(), string_slot())
                .unwrap();
        }
        // Give the readonly engine slot a current value so reads/writes are
        // observable.
        write_store_slot(&ctx, "player.health", SlotValue::Number(50.0)).unwrap();
        ctx
    }

    #[test]
    fn store_scope_projects_number_and_bool_inputs_and_reads_them() {
        let ctx = seeded_ctx();
        let scope = StoreScope::engine(ctx);

        let program = bind(&read_only(*input("test.number")), &scope).expect("number projects");
        assert_eq!(program.root_type, IrType::Number);
        assert_number(eval_value(&program, &scope), 25.0);

        let program = bind(&read_only(*input("test.flag")), &scope).expect("bool projects");
        assert_eq!(eval_value(&program, &scope), IrValue::Bool(true));
    }

    #[test]
    fn store_scope_denies_non_projectable_and_unknown_inputs() {
        let ctx = seeded_ctx();
        let scope = StoreScope::engine(ctx);
        for name in ["test.label", "test.missing"] {
            assert_eq!(
                bind(&read_only(*input(name)), &scope).unwrap_err(),
                BindError::UnknownInput {
                    name: name.to_string()
                }
            );
        }
    }

    #[test]
    fn store_scope_reads_absent_value_as_type_zero() {
        let ctx = ScriptCtx::new();
        let scope = StoreScope::engine(ctx);
        // `player.health` is readonly with no default/value → reads 0.0.
        let program = bind(&read_only(*input("player.health")), &scope).expect("projects");
        assert_number(eval_value(&program, &scope), 0.0);
    }

    #[test]
    fn engine_mode_writes_readonly_slot_through_validated_path() {
        // Engine policy bypasses readonly: it resolves a write handle for a
        // readonly engine-owned slot and writes through the validated path,
        // which range-clamps. The slot carries a known [0, 100] range so the
        // clamp is asserted against a pinned bound.
        let ctx = ScriptCtx::new();
        ctx.slot_table
            .borrow_mut()
            .insert("engine.shield".to_string(), number_slot(50.0, true))
            .unwrap();
        let mut scope = StoreScope::engine(ctx.clone());
        let baked = BakedIr {
            version: CURRENT_IR_VERSION,
            output: Some("engine.shield".to_string()),
            // 200 exceeds the slot range [0, 100]; the validated path clamps.
            root: *num(200.0),
        };
        let program = bind(&baked, &scope).expect("engine grants readonly write handle");
        eval_and_write(&program, &mut scope);
        assert_eq!(
            ctx.slot_table
                .borrow()
                .get("engine.shield")
                .and_then(|r| r.value.clone()),
            Some(SlotValue::Number(100.0)),
            "engine write is validated and range-clamped"
        );
    }

    #[test]
    fn script_mode_denies_readonly_output_at_bind() {
        let ctx = seeded_ctx();
        let scope = StoreScope::script(ctx);
        let baked = BakedIr {
            version: CURRENT_IR_VERSION,
            output: Some("player.health".to_string()),
            root: *num(10.0),
        };
        assert_eq!(
            bind(&baked, &scope).unwrap_err(),
            BindError::UnknownOutput {
                name: "player.health".to_string()
            },
            "script capability must not grant a readonly write handle"
        );
    }

    #[test]
    fn script_mode_writes_writable_slot() {
        let ctx = seeded_ctx();
        let mut scope = StoreScope::script(ctx.clone());
        let baked = BakedIr {
            version: CURRENT_IR_VERSION,
            output: Some("test.number".to_string()),
            root: *num(42.0),
        };
        let program = bind(&baked, &scope).expect("writable slot binds in script mode");
        eval_and_write(&program, &mut scope);
        assert_eq!(
            ctx.slot_table
                .borrow()
                .get("test.number")
                .and_then(|r| r.value.clone()),
            Some(SlotValue::Number(42.0))
        );
    }

    #[test]
    fn stub_scope_grants_writes_only_for_declared_outputs() {
        // An envelope targeting a granted output binds and writes; one targeting
        // an ungranted output fails to bind (write capability is a bind-time grant).
        let mut scope = StubScope::with_writes(&[("out_number", StubWrite::Number)]);
        let granted = BakedIr {
            version: CURRENT_IR_VERSION,
            output: Some("out_number".to_string()),
            root: IrNode::Add {
                a: num(1.0),
                b: input("speed"),
            },
        };
        let program = bind(&granted, &scope).expect("granted output binds");
        eval_and_write(&program, &mut scope);
        assert_number(scope.written("out_number").expect("written"), 5.0);

        let denied = BakedIr {
            version: CURRENT_IR_VERSION,
            output: Some("not_declared".to_string()),
            root: *num(1.0),
        };
        assert_eq!(
            bind(&denied, &scope).unwrap_err(),
            BindError::UnknownOutput {
                name: "not_declared".to_string()
            }
        );
    }

    #[test]
    fn same_tree_binds_against_store_and_stub_scopes() {
        // One IR tree, two scopes with distinct handle types (owned-name vs
        // index), each reading its own `speed` value. The slot table imposes no
        // dotted-name requirement, so inserting under the plain name "speed"
        // makes both scopes resolvable from the identical tree.
        let tree = read_only(IrNode::Add {
            a: input("speed"),
            b: num(1.0),
        });

        // Store scope: declare a `speed` number slot at value 10.
        let ctx = ScriptCtx::new();
        ctx.slot_table
            .borrow_mut()
            .insert("speed".to_string(), number_slot(10.0, false))
            .unwrap();
        let store_scope = StoreScope::engine(ctx);
        let store_program = bind(&tree, &store_scope).expect("store binds");
        assert_number(eval_value(&store_program, &store_scope), 11.0);

        // Stub scope: `speed` is 4.0 by construction — same tree, different scope.
        let stub_scope = StubScope::new();
        let stub_program = bind(&tree, &stub_scope).expect("stub binds");
        assert_number(eval_value(&stub_program, &stub_scope), 5.0);
    }

    #[test]
    fn stub_set_input_drives_reads() {
        let mut scope = StubScope::new();
        scope.set_input("speed", IrValue::Number(9.0));
        let program = bind(&read_only(*input("speed")), &scope).expect("binds");
        assert_number(eval_value(&program, &scope), 9.0);
    }

    #[test]
    fn dispatch_scope_binds_reserved_inputs_with_projected_types() {
        let scope = DispatchScope::script(ScriptCtx::new(), &TEST_DISPATCH_INPUTS);

        let rising = bind(&read_only(*input("@rising")), &scope).expect("bool input binds");
        assert_eq!(rising.root_type, IrType::Bool);

        let dt = bind(&read_only(*input("@dt")), &scope).expect("number input binds");
        assert_eq!(dt.root_type, IrType::Number);
    }

    #[test]
    fn dispatch_scope_rejects_unknown_reserved_input_at_bind() {
        let scope = DispatchScope::script(ScriptCtx::new(), &TEST_DISPATCH_INPUTS);

        assert_eq!(
            bind(&read_only(*input("@missing")), &scope).unwrap_err(),
            BindError::UnknownInput {
                name: "@missing".to_string()
            }
        );
    }

    #[test]
    fn dispatch_scope_delegates_ambient_store_reads_and_writes() {
        let ctx = seeded_ctx();
        let mut scope = DispatchScope::script(ctx.clone(), &TEST_DISPATCH_INPUTS);
        scope.seed("@dt", IrValue::Number(2.0)).unwrap();
        let baked = BakedIr {
            version: CURRENT_IR_VERSION,
            output: Some("test.number".to_string()),
            root: IrNode::Add {
                a: input("test.number"),
                b: input("@dt"),
            },
        };

        let program = bind(&baked, &scope).expect("dispatch and ambient inputs bind");
        eval_and_write(&program, &mut scope);

        assert_eq!(
            ctx.slot_table
                .borrow()
                .get("test.number")
                .and_then(|record| record.value.clone()),
            Some(SlotValue::Number(27.0))
        );
    }

    #[test]
    fn dispatch_scope_seed_updates_are_observed_without_rebind() {
        let mut scope = DispatchScope::script(ScriptCtx::new(), &TEST_DISPATCH_INPUTS);
        let program = bind(&read_only(*input("@dt")), &scope).expect("binds once");

        scope.seed("@dt", IrValue::Number(0.25)).unwrap();
        assert_number(eval_value(&program, &scope), 0.25);

        scope.seed("@dt", IrValue::Number(0.5)).unwrap();
        assert_number(eval_value(&program, &scope), 0.5);
    }

    #[test]
    fn dispatch_scope_refuses_mismatched_seed_type() {
        let mut scope = DispatchScope::script(ScriptCtx::new(), &TEST_DISPATCH_INPUTS);
        let program = bind(&read_only(*input("@dt")), &scope).expect("binds");
        scope.seed("@dt", IrValue::Number(0.25)).unwrap();

        assert_eq!(
            scope.seed("@dt", IrValue::Bool(true)),
            Err(DispatchSeedError::TypeMismatch {
                name: "@dt",
                expected: IrType::Number,
                actual: IrType::Bool,
            })
        );
        assert_number(eval_value(&program, &scope), 0.25);
    }

    fn set_entity_state(ctx: &ScriptCtx, entity: EntityId, name: &str, value: f32) {
        let mut registry = ctx.registry.borrow_mut();
        let mut state = registry
            .get_component::<EntityStateComponent>(entity)
            .expect("spawned entity carries state")
            .clone();
        state.set(name, value);
        registry
            .set_component(entity, state)
            .expect("entity remains live during test setup");
    }

    fn impact(target: EntityId, amount: f32) -> ImpactDispatch {
        ImpactDispatch {
            amount,
            raw: amount,
            absorbed: 0.0,
            broke: false,
            damage_type: None,
            damage_scale: 1.0,
            health_before: 10.0,
            health_after: 5.0,
            max_health: 10.0,
            target,
            source: None,
            source_id: String::new(),
            status: None,
            stamp: None,
            producer: crate::components::health::DamageProducer::InTick,
            point: None,
            facing: Default::default(),
        }
    }

    fn impact_from(target: EntityId, source: EntityId) -> ImpactDispatch {
        ImpactDispatch {
            source: Some(source),
            ..impact(target, 1.0)
        }
    }

    #[test]
    fn entity_scope_routes_exact_prefixes_without_store_collision() {
        let ctx = ScriptCtx::new();
        ctx.slot_table
            .borrow_mut()
            .insert("hits".to_string(), number_slot(40.0, false))
            .expect("test store slot is new");
        let target = ctx
            .registry
            .borrow_mut()
            .spawn(crate::registry::Transform::default());
        set_entity_state(&ctx, target, "hits", 3.0);

        let mut scope = EntityScope::impact(ctx);
        let state = bind(&read_only(*input("@state.hits")), &scope).expect("state binds");
        let store = bind(&read_only(*input("hits")), &scope).expect("store binds");
        let amount = bind(&read_only(*input("@impact.amount")), &scope).expect("fact binds");

        assert_eq!(
            bind(&read_only(*input("@stateful.hits")), &scope).unwrap_err(),
            BindError::UnknownInput {
                name: "@stateful.hits".to_string()
            },
            "only the exact @state. prefix belongs to entity state"
        );
        for name in ["@impact.target", "@impact.source"] {
            assert_eq!(
                bind(&read_only(*input(name)), &scope).unwrap_err(),
                BindError::UnknownInput {
                    name: name.to_string()
                },
                "command-target tokens never become numeric leaves"
            );
        }

        scope
            .seed_impact(&impact(target, 7.0))
            .expect("fixed facts seed");
        assert_number(eval_value(&state, &scope), 3.0);
        assert_number(eval_value(&store, &scope), 40.0);
        assert_number(eval_value(&amount, &scope), 7.0);
    }

    // Faction is written once, at spawn: no impact `setState` retargets the
    // friendly-fire rows an entity's hits and stamps read.
    #[test]
    fn entity_scope_reads_faction_but_refuses_it_as_an_output() {
        let ctx = ScriptCtx::new();
        let target = ctx
            .registry
            .borrow_mut()
            .spawn(crate::registry::Transform::default());
        set_entity_state(&ctx, target, postretro_foundation::FACTION_STATE_FIELD, 4.0);
        let mut scope = EntityScope::impact(ctx);
        let name = format!("@state.{}", postretro_foundation::FACTION_STATE_FIELD);

        let write = BakedIr {
            version: CURRENT_IR_VERSION,
            output: Some(name.clone()),
            root: *num(2.0),
        };
        assert_eq!(
            bind(&write, &scope).unwrap_err(),
            BindError::UnknownOutput { name: name.clone() }
        );
        let read = bind(&read_only(*input(&name)), &scope).expect("faction reads bind");
        scope.seed_impact(&impact(target, 1.0)).expect("fire seeds");
        assert_number(eval_value(&read, &scope), 4.0);
    }

    #[test]
    fn entity_scope_refreshes_bound_state_handle_for_each_impact_target() {
        let ctx = ScriptCtx::new();
        let (first, second) = {
            let mut registry = ctx.registry.borrow_mut();
            (
                registry.spawn(crate::registry::Transform::default()),
                registry.spawn(crate::registry::Transform::default()),
            )
        };
        set_entity_state(&ctx, first, "hits", 2.0);

        let mut scope = EntityScope::impact(ctx);
        let program = bind(&read_only(*input("@state.hits")), &scope).expect("state binds once");

        scope
            .seed_impact(&impact(first, 1.0))
            .expect("first fire seeds");
        assert_number(eval_value(&program, &scope), 2.0);

        scope
            .seed_impact(&impact(second, 1.0))
            .expect("second fire seeds");
        assert_number(eval_value(&program, &scope), 0.0);
    }

    #[test]
    fn entity_scope_reads_the_pre_write_state_snapshot_until_the_next_fire() {
        let ctx = ScriptCtx::new();
        let target = ctx
            .registry
            .borrow_mut()
            .spawn(crate::registry::Transform::default());
        set_entity_state(&ctx, target, "hits", 2.0);

        let mut scope = EntityScope::impact(ctx.clone());
        let increment = BakedIr {
            version: CURRENT_IR_VERSION,
            output: Some("@state.hits".to_string()),
            root: IrNode::Add {
                a: input("@state.hits"),
                b: num(1.0),
            },
        };
        let writer = bind(&increment, &scope).expect("state output binds");
        let reader = bind(&read_only(*input("@state.hits")), &scope).expect("state read binds");

        scope.seed_impact(&impact(target, 1.0)).expect("fire seeds");
        assert_number(eval_and_write(&writer, &mut scope), 3.0);
        assert_number(eval_value(&reader, &scope), 2.0);
        assert_number(
            IrValue::Number(
                ctx.registry
                    .borrow()
                    .get_component::<EntityStateComponent>(target)
                    .expect("target remains live")
                    .get("hits"),
            ),
            3.0,
        );

        scope
            .seed_impact(&impact(target, 1.0))
            .expect("next fire seeds");
        assert_number(eval_value(&reader, &scope), 3.0);
    }

    #[test]
    fn entity_scope_reads_store_snapshot_until_the_next_fire() {
        let ctx = ScriptCtx::new();
        ctx.slot_table
            .borrow_mut()
            .insert("impact.counter".to_string(), number_slot(2.0, false))
            .expect("test store slot is new");
        let target = ctx
            .registry
            .borrow_mut()
            .spawn(crate::registry::Transform::default());

        let mut scope = EntityScope::impact(ctx.clone());
        let reader = bind(&read_only(*input("impact.counter")), &scope).expect("store binds");

        scope.seed_impact(&impact(target, 1.0)).expect("fire seeds");
        ctx.slot_table
            .borrow_mut()
            .get_mut("impact.counter")
            .expect("test store slot remains present")
            .value = Some(SlotValue::Number(3.0));
        assert_number(eval_value(&reader, &scope), 2.0);

        scope
            .seed_impact(&impact(target, 1.0))
            .expect("next fire seeds");
        assert_number(eval_value(&reader, &scope), 3.0);
    }

    #[test]
    fn entity_scope_reads_owned_store_from_the_source_seat_live_value() {
        let ctx = ScriptCtx::new();
        let mut record = per_owner_number_slot(5.0);
        record.value = Some(SlotValue::Number(91.0));
        record.set_per_seat_value(Seat(1), SlotValue::Number(17.0));
        record.set_per_seat_value(Seat(2), SlotValue::Number(31.0));
        ctx.slot_table
            .borrow_mut()
            .insert("currency.xp".to_string(), record)
            .expect("test store slot is new");

        let (target, source) = {
            let mut registry = ctx.registry.borrow_mut();
            let target = registry.spawn(crate::registry::Transform::default());
            let source = registry.spawn(crate::registry::Transform::default());
            registry.bind_pawn_seat(source, Seat(1));
            (target, source)
        };

        let mut scope = EntityScope::impact(ctx.clone());
        let reader = bind(&read_only(*owned_input("currency.xp")), &scope)
            .expect("impact source owns a per-owner input");
        scope
            .seed_impact(&impact_from(target, source))
            .expect("impact fire seeds");

        assert_number(eval_value(&reader, &scope), 17.0);
        ctx.slot_table
            .borrow_mut()
            .get_mut("currency.xp")
            .expect("slot remains present")
            .set_per_seat_value(Seat(1), SlotValue::Number(23.0));
        assert_number(eval_value(&reader, &scope), 23.0);
    }

    #[test]
    fn entity_scope_owner_read_without_a_source_seat_uses_default_and_warns() {
        let ctx = ScriptCtx::new();
        ctx.slot_table
            .borrow_mut()
            .insert("currency.xp".to_string(), per_owner_number_slot(5.0))
            .expect("test store slot is new");
        let (target, source) = {
            let mut registry = ctx.registry.borrow_mut();
            (
                registry.spawn(crate::registry::Transform::default()),
                registry.spawn(crate::registry::Transform::default()),
            )
        };
        let mut scope = EntityScope::impact(ctx);
        let reader = bind(&read_only(*owned_input("currency.xp")), &scope)
            .expect("per-owner input binds in impact scope");
        scope
            .seed_impact(&impact_from(target, source))
            .expect("impact fire seeds");

        let capture = LogCapture::start();
        assert_number(eval_value(&reader, &scope), 5.0);
        capture.assert_logged_once(
            Level::Warn,
            "owner read for slot `currency.xp` resolved no seat; using declared default",
        );
    }

    #[test]
    fn store_read_binders_reject_unaddressed_per_owner_and_addressed_global_slots() {
        let ctx = ScriptCtx::new();
        {
            let mut table = ctx.slot_table.borrow_mut();
            table
                .insert("currency.xp".to_string(), per_owner_number_slot(0.0))
                .expect("per-owner slot is new");
            table
                .insert("currency.team".to_string(), number_slot(0.0, false))
                .expect("global slot is new");
        }
        let impact_scope = EntityScope::impact(ctx.clone());

        assert_eq!(
            bind(&read_only(*input("currency.xp")), &impact_scope).unwrap_err(),
            BindError::UnknownInput {
                name: "currency.xp".to_string(),
            },
            "a bare read must name no implicit owner"
        );
        assert_eq!(
            bind(&read_only(*owned_input("currency.team")), &impact_scope).unwrap_err(),
            BindError::UnknownInput {
                name: "currency.team".to_string(),
            },
            "an owner token cannot address a global slot"
        );
    }

    #[test]
    fn sourceless_dispatch_scope_refuses_owner_addressed_store_reads() {
        let ctx = ScriptCtx::new();
        ctx.slot_table
            .borrow_mut()
            .insert("currency.xp".to_string(), per_owner_number_slot(0.0))
            .expect("per-owner slot is new");
        let scope = DispatchScope::script(ctx, &TEST_DISPATCH_INPUTS);

        assert_eq!(
            bind(&read_only(*owned_input("currency.xp")), &scope).unwrap_err(),
            BindError::UnknownInput {
                name: "currency.xp".to_string(),
            }
        );
    }
}
