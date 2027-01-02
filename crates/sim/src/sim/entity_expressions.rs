// Expressions that set an entity's own numbers, shared by defense-layer and
// resource parameters, weapon speeds and weapon slots: each binds once per
// descriptor and entry, at install and hot reload; a literal binds to a constant
// and is never evaluated. A fault keeps the value in force and warns once.
// See: context/lib/scripting.md §11 (Adopters)

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use postretro_entities::components::entity_state::EntityStateComponent;
use postretro_entities::registry::{EntityId, EntityRegistry};
use postretro_entities::slot_table::{SlotTable, SlotValue};
use postretro_foundation::defense::clamp_parameter;
use postretro_foundation::ir::{
    BakedIr, BindingScope, BoundProgram, CURRENT_IR_VERSION, IrNode, IrValue, ResolvedInput,
    ResolvedOutput, bind, eval_value_checked,
};
use postretro_foundation::{NumberOrIr, Seat};
use postretro_scripting_core::ir_layer_validation::{
    LayerRead, LayerScopeEntity, classify_layer_read,
};
use postretro_scripting_core::ir_scopes::StoreScope;

#[cfg(test)]
thread_local! {
    /// Expression evaluations, for the per-tick cost tests.
    pub(crate) static EVALUATIONS: Cell<usize> = const { Cell::new(0) };
}

/// One read a bound expression makes.
#[derive(Clone, Debug)]
pub(super) enum EntityInput {
    /// Index into the scope's per-entity state values.
    State(usize),
    /// Index into the scope's store slot names, read globally.
    Global(usize),
    /// Index into the scope's store slot names, read for the entity's seat.
    PerOwner(usize),
}

/// The live scope of these expressions: global store values, the evaluated
/// entity's own `@state.*` and, on the player, its seat's per-owner values.
/// Seeded once per entity before its evaluations; reads allocate nothing.
pub(super) struct EntityScope {
    /// What messages call an expression of this adopter.
    noun: &'static str,
    slot_table: Rc<RefCell<SlotTable>>,
    entity: Cell<LayerScopeEntity>,
    state_names: RefCell<Vec<String>>,
    state_values: RefCell<Vec<f32>>,
    slot_names: RefCell<Vec<String>>,
    seat: Cell<Option<Seat>>,
    /// When true (carrier resource expressions), a non-player entity without a
    /// seat reads a per-owner slot's declared schema default.
    allow_non_player_per_owner_default: bool,
    use_per_owner_default: Cell<bool>,
    /// Index of the slot a read found no value in this evaluation: the result
    /// is a fault.
    missing: Cell<Option<usize>>,
    /// A per-owner read on a pawn no seat owns yet: not a fault. The value
    /// waits for the seat bind, which evaluates again.
    unseated: Cell<bool>,
    /// Set while binding when the expression reads the entity's own state or
    /// a player's per-owner value: it cannot share one result per descriptor.
    binding_per_entity: Cell<bool>,
}

/// One expression's outcome.
enum Evaluated {
    Value(f32),
    /// A missing read or non-finite arithmetic: keep the last good value.
    Fault,
    /// The pawn has no seat yet: keep the value in force, silently.
    Unseated,
}

impl EntityScope {
    fn new(noun: &'static str, slot_table: Rc<RefCell<SlotTable>>) -> Self {
        Self {
            noun,
            slot_table,
            entity: Cell::new(LayerScopeEntity::Other),
            state_names: RefCell::new(Vec::new()),
            state_values: RefCell::new(Vec::new()),
            slot_names: RefCell::new(Vec::new()),
            seat: Cell::new(None),
            allow_non_player_per_owner_default: false,
            use_per_owner_default: Cell::new(false),
            missing: Cell::new(None),
            unseated: Cell::new(false),
            binding_per_entity: Cell::new(false),
        }
    }

    fn intern(names: &RefCell<Vec<String>>, name: &str) -> usize {
        let mut names = names.borrow_mut();
        names
            .iter()
            .position(|bound| bound == name)
            .unwrap_or_else(|| {
                names.push(name.to_string());
                names.len() - 1
            })
    }

    fn seed(&self, registry: &EntityRegistry, entity: EntityId) {
        let seat = registry.seat_for_pawn(entity);
        self.seat.set(seat);
        self.use_per_owner_default.set(
            seat.is_none()
                && self.allow_non_player_per_owner_default
                && !matches!(
                    registry.has_component_kind(
                        entity,
                        postretro_entities::registry::ComponentKind::PlayerMovement,
                    ),
                    Ok(true)
                ),
        );
        let state = registry.get_component::<EntityStateComponent>(entity).ok();
        let names = self.state_names.borrow();
        let mut values = self.state_values.borrow_mut();
        for (value, name) in values.iter_mut().zip(names.iter()) {
            *value = state.map_or(0.0, |state| state.get(name));
        }
    }

    fn slot_value(&self, slot: usize, value: Option<&SlotValue>) -> IrValue {
        match value {
            Some(SlotValue::Number(value)) => IrValue::Number(*value),
            Some(SlotValue::Boolean(value)) => IrValue::Bool(*value),
            _ => {
                self.missing.set(Some(slot));
                IrValue::Number(0.0)
            }
        }
    }

    /// One expression's outcome: its value, a fault (a missing read or
    /// non-finite arithmetic), or a per-owner read waiting on a seat.
    fn evaluate(&self, program: &BoundProgram<EntityScope>) -> Evaluated {
        #[cfg(test)]
        EVALUATIONS.with(|count| count.set(count.get() + 1));
        self.missing.set(None);
        self.unseated.set(false);
        let result = eval_value_checked(program, self);
        if self.unseated.get() {
            return Evaluated::Unseated;
        }
        match result {
            Ok(IrValue::Number(value)) if value.is_finite() && self.missing.get().is_none() => {
                Evaluated::Value(value)
            }
            _ => Evaluated::Fault,
        }
    }
}

impl BindingScope for EntityScope {
    type InputHandle = EntityInput;
    type OutputHandle = ();

    fn resolve_input(&self, name: &str) -> Option<ResolvedInput<EntityInput>> {
        let table = self.slot_table.borrow();
        let (read, ir_type) = classify_layer_read(self.noun, self.entity.get(), name, |slot| {
            table.get(slot).map(|record| {
                (
                    StoreScope::project(&record.schema.slot_type),
                    record.schema.per_owner,
                )
            })
        })
        .ok()?;
        if !matches!(read, LayerRead::Global) {
            self.binding_per_entity.set(true);
        }
        let handle = match read {
            LayerRead::State(state) => {
                let index = Self::intern(&self.state_names, &state);
                let mut values = self.state_values.borrow_mut();
                if values.len() <= index {
                    values.resize(index + 1, 0.0);
                }
                EntityInput::State(index)
            }
            LayerRead::Global => EntityInput::Global(Self::intern(&self.slot_names, name)),
            LayerRead::PerOwner => EntityInput::PerOwner(Self::intern(&self.slot_names, name)),
        };
        Some(ResolvedInput { handle, ir_type })
    }

    fn resolve_output(&self, _name: &str) -> Option<ResolvedOutput<()>> {
        None
    }

    fn read(&self, handle: &EntityInput) -> IrValue {
        match handle {
            EntityInput::State(index) => IrValue::Number(
                self.state_values
                    .borrow()
                    .get(*index)
                    .copied()
                    .unwrap_or(0.0),
            ),
            EntityInput::Global(index) => {
                let names = self.slot_names.borrow();
                let table = self.slot_table.borrow();
                self.slot_value(
                    *index,
                    table
                        .get(&names[*index])
                        .and_then(|record| record.value.as_ref()),
                )
            }
            EntityInput::PerOwner(index) => {
                if let Some(seat) = self.seat.get() {
                    let names = self.slot_names.borrow();
                    let table = self.slot_table.borrow();
                    self.slot_value(
                        *index,
                        table
                            .get(&names[*index])
                            .and_then(|record| record.per_seat_value(seat)),
                    )
                } else if self.use_per_owner_default.get() {
                    let names = self.slot_names.borrow();
                    let table = self.slot_table.borrow();
                    self.slot_value(
                        *index,
                        table
                            .get(&names[*index])
                            .and_then(|record| record.schema.default.as_ref()),
                    )
                } else {
                    self.unseated.set(true);
                    IrValue::Number(0.0)
                }
            }
        }
    }

    fn write(&mut self, _handle: &(), _value: IrValue) {}
}

/// One authored entry, bound.
pub(super) enum BoundValue {
    Literal,
    Expr {
        program: BoundProgram<EntityScope>,
        /// `descriptor `name` key.path`, for the one fault warning.
        label: String,
        warned: Cell<bool>,
        /// Reads only global slots and constants, so one tick-start result
        /// serves every entity of the descriptor.
        global: bool,
        /// That shared result: the host tick it was evaluated on, and the
        /// clamped value or `None` for a fault.
        shared: Cell<Option<(u64, Option<f32>)>>,
    },
}

impl BoundValue {
    /// Whether nothing ever evaluates this entry.
    pub(super) fn is_literal(&self) -> bool {
        matches!(self, Self::Literal)
    }
}

/// One adopter's bound-expression machinery: the scope its programs read and
/// the names its messages use.
pub(super) struct EntityExpressions {
    /// Subsystem tag of the adopter's log lines.
    tag: &'static str,
    scope: EntityScope,
}

impl EntityExpressions {
    pub(super) fn new(
        tag: &'static str,
        noun: &'static str,
        slot_table: Rc<RefCell<SlotTable>>,
    ) -> Self {
        Self {
            tag,
            scope: EntityScope::new(noun, slot_table),
        }
    }

    /// Enable reading a per-owner slot's declared schema default when
    /// evaluating on a non-player entity (NPC carrier resources).
    pub(super) fn with_non_player_per_owner_defaults(mut self) -> Self {
        self.scope.allow_non_player_per_owner_default = true;
        self
    }

    /// Bind an expression with a custom diagnostic label (`resources[0].max`).
    pub(super) fn bind_labeled(&self, label: String, value: Option<&NumberOrIr>) -> BoundValue {
        let Some(NumberOrIr::Ir(node)) = value else {
            return BoundValue::Literal;
        };
        self.scope.binding_per_entity.set(false);
        match bind_node(&self.scope, node) {
            Ok(program) => BoundValue::Expr {
                program,
                label,
                warned: Cell::new(false),
                global: !self.scope.binding_per_entity.get(),
                shared: Cell::new(None),
            },
            Err(reason) => {
                log::warn!(
                    "[{}] {label} did not bind: {reason}; it keeps its literal default",
                    self.tag
                );
                BoundValue::Literal
            }
        }
    }

    /// Name the kind of entity the next binds are for: only a player's
    /// expressions read per-owner values.
    pub(super) fn bind_for(&self, entity: LayerScopeEntity) {
        self.scope.entity.set(entity);
    }

    /// Bind the entry a descriptor authored at `path`; an omitted one is a
    /// constant.
    pub(super) fn bind_entry(
        &self,
        descriptor: &str,
        path: &str,
        value: Option<&NumberOrIr>,
    ) -> BoundValue {
        let Some(NumberOrIr::Ir(node)) = value else {
            return BoundValue::Literal;
        };
        let label = format!("descriptor `{descriptor}` `{path}`");
        self.scope.binding_per_entity.set(false);
        match bind_node(&self.scope, node) {
            Ok(program) => BoundValue::Expr {
                program,
                label,
                warned: Cell::new(false),
                global: !self.scope.binding_per_entity.get(),
                shared: Cell::new(None),
            },
            // Load validation refused such content, so this is a defect.
            Err(reason) => {
                log::warn!(
                    "[{}] {label} did not bind: {reason}; it keeps its literal default",
                    self.tag
                );
                BoundValue::Literal
            }
        }
    }

    /// Read `entity`'s seat and own state, once, before its evaluations.
    pub(super) fn seed(&self, registry: &EntityRegistry, entity: EntityId) {
        self.scope.seed(registry, entity);
    }

    /// Evaluate one entry into `target`: a good result, clamped, replaces
    /// it; a fault keeps it and warns once for the descriptor and entry.
    /// `shared_tick` is the host tick when the tick-start step calls: a
    /// global-only expression then evaluates once that tick and every later
    /// entity of the descriptor reads the same result.
    pub(super) fn evaluate_into(
        &self,
        value: &BoundValue,
        range: (f32, f32),
        target: &mut f32,
        shared_tick: Option<u64>,
    ) {
        let BoundValue::Expr {
            program,
            label,
            warned,
            global,
            shared,
        } = value
        else {
            return;
        };
        let tick = shared_tick.filter(|_| *global);
        let result = match (tick, shared.get()) {
            (Some(tick), Some((filled, result))) if filled == tick => result,
            _ => {
                let result = match self.scope.evaluate(program) {
                    Evaluated::Unseated => return,
                    Evaluated::Value(value) => clamp_parameter(value, range),
                    Evaluated::Fault => None,
                };
                if let Some(tick) = tick {
                    shared.set(Some((tick, result)));
                }
                result
            }
        };
        match result {
            Some(value) => *target = value,
            None => {
                if !warned.replace(true) {
                    let fault = match self.scope.missing.get() {
                        Some(slot) => {
                            format!(
                                "slot `{}` has no value",
                                self.scope.slot_names.borrow()[slot]
                            )
                        }
                        None => "its result is not finite".to_string(),
                    };
                    log::warn!(
                        "[{}] {label} faulted: {fault}; each entity keeps its last good value",
                        self.tag
                    );
                }
            }
        }
    }
}

fn bind_node(scope: &EntityScope, node: &IrNode) -> Result<BoundProgram<EntityScope>, String> {
    let baked = BakedIr {
        version: CURRENT_IR_VERSION,
        output: None,
        root: node.clone(),
    };
    bind(&baked, scope).map_err(|error| error.to_string())
}
