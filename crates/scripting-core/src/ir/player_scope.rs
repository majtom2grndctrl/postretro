// Binding scope for player-event conditions: reads bind to the evaluated player.
// See: context/lib/scripting.md §12 (Player events)

// A plain read of a per-player slot inside a condition means the player being
// evaluated: engine per-player slots read that player's pawn through the
// shared lookup, mod per-owner slots read that player's seat. Global slots
// read as everywhere. The binding is lexical — it belongs to the condition,
// never to a reaction the event fires.
//
// Each player's per-player inputs are snapshotted once by `seed_player`, then
// every condition evaluates against the snapshot. A condition reading an input
// the player has no value for is unobserved for that player, never evaluated
// against a default. A local-only engine `player.*` slot (each machine
// publishes it from its own pawn) does not bind here at all.

use std::cell::RefCell;
use std::sync::Arc;

use postretro_foundation::Seat;
use postretro_foundation::defense::DefenseVocabulary;
use postretro_foundation::resources::ResourceVocabulary;

use crate::attack_mode_inputs::ATTACK_MODE_INPUT_PREFIX;
use crate::components::limits::{layer_capacity_now, resource_max_now};
use crate::ctx::ScriptCtx;
use crate::ir::scope::{BindingScope, ResolvedInput, ResolvedOutput};
use crate::ir::{IrType, IrValue};
use crate::ir_scopes::{StoreHandle, StoreScope};
use crate::life_state_inputs::LIFE_STATE_INPUT_PREFIX;
use crate::player_event_scope::is_local_player_slot;
use crate::player_slots::{PlayerSlot, player_limit_now, player_slot_value};
use crate::registry::{EntityId, EntityRegistry};
use crate::slot_table::{SlotTable, SlotValue};

#[derive(Clone, Debug)]
pub enum PlayerConditionHandle {
    /// A global slot, read live: no fire applies during the evaluation pass.
    Store(StoreHandle),
    /// An index into the per-player snapshot.
    Player(usize),
}

#[derive(Clone, Debug, PartialEq)]
enum PlayerInput {
    Engine(PlayerSlot),
    LifeState(u8),
    /// `attackMode.is(mode)`: whether the player's `player.attackMode` holds
    /// this interned number.
    AttackMode(u32),
    Owned {
        name: String,
        ir_type: IrType,
    },
    /// A layer read, `player.defense.<name>[.capacity]`: the evaluated
    /// player's own layer.
    Defense {
        layer: String,
        capacity: bool,
    },
    /// A resource read, `player.resource.<name>[.max]`: the evaluated player's
    /// own carried count or limit.
    Resource {
        resource: String,
        max: bool,
    },
    /// `occupancy.<tag>.inside`: whether the evaluated player's body is.
    Inside {
        tag: String,
    },
}

impl PlayerInput {
    fn ir_type(&self) -> IrType {
        match self {
            PlayerInput::Engine(slot) => slot.ir_type(),
            PlayerInput::LifeState(_) | PlayerInput::AttackMode(_) | PlayerInput::Inside { .. } => {
                IrType::Bool
            }
            PlayerInput::Owned { ir_type, .. } => *ir_type,
            PlayerInput::Defense { .. } | PlayerInput::Resource { .. } => IrType::Number,
        }
    }
}

/// A read-only scope shared by every player-event condition of one install.
pub struct PlayerConditionScope {
    store: StoreScope,
    /// Per-player inputs bound by any condition, deduplicated.
    inputs: RefCell<Vec<PlayerInput>>,
    defense: Arc<DefenseVocabulary>,
    resources: Arc<ResourceVocabulary>,
    /// The per-player inputs the condition being bound reads.
    recording: RefCell<Vec<usize>>,
    /// The seeded player's value for each input; `None` when absent.
    values: RefCell<Vec<Option<IrValue>>>,
}

impl PlayerConditionScope {
    /// Borrows `ctx`'s registry. In a tick that already holds it, call
    /// [`Self::with_registry`].
    pub fn new(ctx: ScriptCtx) -> Self {
        let (defense, resources) = {
            let registry = ctx.registry.borrow();
            (
                registry.defense_vocabulary().clone(),
                registry.resources().clone(),
            )
        };
        Self::with_vocabularies(ctx, defense, resources)
    }

    /// A scope over `registry`, the caller's borrow of `ctx`'s. Neither
    /// binding nor evaluation borrows it again.
    pub fn with_registry(ctx: ScriptCtx, registry: &EntityRegistry) -> Self {
        Self::with_vocabularies(
            ctx,
            registry.defense_vocabulary().clone(),
            registry.resources().clone(),
        )
    }

    fn with_vocabularies(
        ctx: ScriptCtx,
        defense: Arc<DefenseVocabulary>,
        resources: Arc<ResourceVocabulary>,
    ) -> Self {
        Self {
            store: StoreScope::script(ctx),
            defense,
            resources,
            inputs: RefCell::new(Vec::new()),
            recording: RefCell::new(Vec::new()),
            values: RefCell::new(Vec::new()),
        }
    }

    /// Start recording the per-player inputs of the next bind.
    pub fn begin_condition(&self) {
        self.recording.borrow_mut().clear();
    }

    /// The per-player input indices the condition bound since
    /// [`Self::begin_condition`], deduplicated and sorted.
    pub fn finish_condition(&self) -> Vec<usize> {
        let mut recorded = std::mem::take(&mut *self.recording.borrow_mut());
        recorded.sort_unstable();
        recorded.dedup();
        recorded
    }

    /// Snapshot every bound per-player input for one player. The registry is
    /// the caller's borrow: the evaluation seam reads under a live tick.
    pub fn seed_player(
        &self,
        registry: &EntityRegistry,
        slot_table: &SlotTable,
        pawn: EntityId,
        seat: Option<Seat>,
    ) {
        let inputs = self.inputs.borrow();
        let mut values = self.values.borrow_mut();
        values.clear();
        values.extend(inputs.iter().map(|input| {
            match input {
                PlayerInput::Engine(slot) => project(
                    slot.ir_type(),
                    player_slot_value(registry, *slot, pawn).as_ref(),
                ),
                PlayerInput::LifeState(state) => registry
                    .get_component::<postretro_foundation::PlayerMovementComponent>(pawn)
                    .ok()
                    .map(|movement| IrValue::Bool(movement.life_state == *state)),
                PlayerInput::AttackMode(number) => {
                    match player_slot_value(registry, PlayerSlot::AttackMode, pawn)? {
                        SlotValue::Number(current) => {
                            Some(IrValue::Bool(current == *number as f32))
                        }
                        _ => None,
                    }
                }
                PlayerInput::Owned { name, ir_type } => {
                    let seat = seat?;
                    let record = slot_table.get(name)?;
                    project(*ir_type, record.per_seat_value(seat))
                }
                PlayerInput::Defense { layer, capacity } => registry
                    .get_component::<crate::components::defense_layers::DefenseLayersComponent>(
                        pawn,
                    )
                    .ok()
                    .and_then(|component| component.layer(layer))
                    .map(|layer| {
                        IrValue::Number(if *capacity {
                            layer.capacity
                        } else {
                            layer.value
                        })
                    }),
                PlayerInput::Inside { tag } => {
                    Some(IrValue::Bool(registry.is_body_inside_tag(pawn, tag)))
                }
                PlayerInput::Resource { resource, max } => registry
                    .get_component::<crate::components::ammo_reserve::AmmoReserve>(pawn)
                    .ok()
                    .and_then(|reserve| reserve.entry(resource))
                    .map(|entry| {
                        IrValue::Number(if *max {
                            entry.max as f32
                        } else {
                            entry.count() as f32
                        })
                    }),
            }
        }));
    }

    /// [`Self::seed_player`] with each limit as its expression reads now. One
    /// sale can raise a limit that the next, later in the tick, prices by.
    pub fn seed_player_now(
        &self,
        registry: &EntityRegistry,
        slot_table: &SlotTable,
        pawn: EntityId,
        seat: Option<Seat>,
    ) {
        self.seed_player(registry, slot_table, pawn, seat);
        let inputs = self.inputs.borrow();
        let mut values = self.values.borrow_mut();
        for (input, value) in inputs.iter().zip(values.iter_mut()) {
            let limit = match input {
                PlayerInput::Engine(slot) => player_limit_now(registry, *slot, pawn),
                PlayerInput::Defense {
                    layer,
                    capacity: true,
                } => layer_capacity_now(registry, pawn, layer),
                PlayerInput::Resource {
                    resource,
                    max: true,
                } => resource_max_now(registry, pawn, resource).map(|max| max as f32),
                _ => None,
            };
            if let Some(limit) = limit {
                *value = Some(IrValue::Number(limit));
            }
        }
    }

    /// Whether the seeded player has a value for every listed input.
    pub fn observes(&self, inputs: &[usize]) -> bool {
        let values = self.values.borrow();
        inputs
            .iter()
            .all(|index| values.get(*index).is_some_and(Option::is_some))
    }

    fn bind_player_input(&self, input: PlayerInput) -> usize {
        let mut inputs = self.inputs.borrow_mut();
        let index = match inputs.iter().position(|bound| *bound == input) {
            Some(index) => index,
            None => {
                inputs.push(input);
                inputs.len() - 1
            }
        };
        self.recording.borrow_mut().push(index);
        index
    }
}

fn project(ir_type: IrType, value: Option<&SlotValue>) -> Option<IrValue> {
    match (ir_type, value?) {
        (IrType::Number, SlotValue::Number(value)) => Some(IrValue::Number(*value)),
        (IrType::Bool, SlotValue::Boolean(value)) => Some(IrValue::Bool(*value)),
        _ => None,
    }
}

impl BindingScope for PlayerConditionScope {
    type InputHandle = PlayerConditionHandle;
    type OutputHandle = ();

    fn resolve_input(&self, name: &str) -> Option<ResolvedInput<Self::InputHandle>> {
        if let Some(mode) = name.strip_prefix(ATTACK_MODE_INPUT_PREFIX) {
            let number = self.store.attack_mode_number(mode)?;
            let index = self.bind_player_input(PlayerInput::AttackMode(number));
            return Some(ResolvedInput {
                handle: PlayerConditionHandle::Player(index),
                ir_type: IrType::Bool,
            });
        }
        if let Some(state) = name.strip_prefix(LIFE_STATE_INPUT_PREFIX) {
            let state = self.store.life_state_id(state)?;
            let index = self.bind_player_input(PlayerInput::LifeState(state));
            return Some(ResolvedInput {
                handle: PlayerConditionHandle::Player(index),
                ir_type: IrType::Bool,
            });
        }
        if let Some(slot) = PlayerSlot::from_name(name) {
            let index = self.bind_player_input(PlayerInput::Engine(slot));
            return Some(ResolvedInput {
                handle: PlayerConditionHandle::Player(index),
                ir_type: slot.ir_type(),
            });
        }
        // A plain layer read means the player being evaluated. A layer no
        // `defineMod` registers fails the bind, dropping the event.
        if let Some((layer, capacity)) = crate::player_slots::defense_slot(name) {
            self.defense.layer_index(layer)?;
            let index = self.bind_player_input(PlayerInput::Defense {
                layer: layer.to_string(),
                capacity,
            });
            return Some(ResolvedInput {
                handle: PlayerConditionHandle::Player(index),
                ir_type: IrType::Number,
            });
        }
        if let Some((resource, max)) = crate::player_slots::resource_slot(name) {
            self.resources.index_of(resource)?;
            let index = self.bind_player_input(PlayerInput::Resource {
                resource: resource.to_string(),
                max,
            });
            return Some(ResolvedInput {
                handle: PlayerConditionHandle::Player(index),
                ir_type: IrType::Number,
            });
        }
        if let Some(tag) = crate::player_slots::inside_slot(name) {
            let index = self.bind_player_input(PlayerInput::Inside {
                tag: tag.to_string(),
            });
            return Some(ResolvedInput {
                handle: PlayerConditionHandle::Player(index),
                ir_type: IrType::Bool,
            });
        }
        if let Some(resolved) = self.store.resolve_owner_input(name) {
            let ir_type = resolved.ir_type;
            let index = self.bind_player_input(PlayerInput::Owned {
                name: resolved.handle.name().to_string(),
                ir_type,
            });
            return Some(ResolvedInput {
                handle: PlayerConditionHandle::Player(index),
                ir_type,
            });
        }
        // Reserved dispatch names (`@rising`, `@player`) have no meaning in a
        // condition.
        if name.starts_with('@') {
            return None;
        }
        // A local-only player slot holds the host's own value, never the
        // evaluated player's: refuse it so the condition fails to bind rather
        // than reading the host for every player.
        if is_local_player_slot(name) {
            log::error!(
                "[Scripting] player event condition reads `{name}`, which each machine publishes for its own player; a player event cannot read it for the evaluated player"
            );
            return None;
        }
        self.store
            .resolve_input(name)
            .map(|resolved| ResolvedInput {
                handle: PlayerConditionHandle::Store(resolved.handle),
                ir_type: resolved.ir_type,
            })
    }

    fn resolve_output(&self, _name: &str) -> Option<ResolvedOutput<Self::OutputHandle>> {
        None
    }

    fn read(&self, handle: &Self::InputHandle) -> IrValue {
        match handle {
            PlayerConditionHandle::Store(handle) => self.store.read(handle),
            PlayerConditionHandle::Player(index) => {
                let inputs = self.inputs.borrow();
                let fallback = inputs[*index].ir_type().zero();
                self.values
                    .borrow()
                    .get(*index)
                    .copied()
                    .flatten()
                    .unwrap_or(fallback)
            }
        }
    }

    fn write(&mut self, _handle: &Self::OutputHandle, _value: IrValue) {}
}
