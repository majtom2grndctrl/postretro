// Value-free scope for expressions read for one player, and the load checks of
// the `gives` lists written with them.
// See: context/lib/items.md §2 · context/lib/scripting.md §11

use std::cell::RefCell;
use std::collections::BTreeSet;

use postretro_entities::engine_state_collections::{EngineStateFamily, OCCUPANCY_FAMILY};
use postretro_foundation::defense::DefenseVocabulary;
use postretro_foundation::resources::ResourceVocabulary;
use postretro_foundation::{GiveDescriptor, NumberOrIr, TouchableDescriptor};

use crate::ir::scope::{BindingScope, ResolvedInput, ResolvedOutput};
use crate::ir::{BakedIr, BindError, CURRENT_IR_VERSION, IrNode, IrType, IrValue, bind};
use crate::ir_pair_scope::PairSchema;
use crate::ir_pair_validation::IncomingSchema;
use crate::ir_scopes::StoreScope;
use crate::slot_table::{ReplicationScope, SlotType};

/// Value-free load validator for expressions read for one player: `gives`
/// amounts, `takeWhen` and player-event conditions.
pub(crate) struct PlayerValueValidationScope<'a> {
    schema: IncomingSchema<'a>,
    defense: &'a DefenseVocabulary,
    resources: &'a ResourceVocabulary,
    attack_modes: &'a BTreeSet<&'a str>,
    error: RefCell<Option<String>>,
}

impl<'a> PlayerValueValidationScope<'a> {
    pub(crate) fn new(
        schema: IncomingSchema<'a>,
        defense: &'a DefenseVocabulary,
        resources: &'a ResourceVocabulary,
        attack_modes: &'a BTreeSet<&'a str>,
    ) -> Self {
        Self {
            schema,
            defense,
            resources,
            attack_modes,
            error: RefCell::new(None),
        }
    }

    /// Validate what a touchable says of its taker. `path` is its authored
    /// key path.
    pub(crate) fn validate_touchable(
        &self,
        path: &str,
        touchable: &TouchableDescriptor,
    ) -> Result<(), String> {
        self.validate_gives(&format!("{path}.gives"), &touchable.gives)?;
        if let Some(if_owned) = &touchable.if_owned {
            self.validate_gives(&format!("{path}.ifOwned"), if_owned)?;
        }
        if let Some(condition) = &touchable.take_when {
            self.validate_expression(condition, IrType::Bool)
                .map_err(|reason| format!("`{path}.takeWhen`: {reason}"))?;
        }
        Ok(())
    }

    /// Validate each entry's amount expression and slot.
    pub(crate) fn validate_gives(
        &self,
        path: &str,
        gives: &[GiveDescriptor],
    ) -> Result<(), String> {
        for (index, give) in gives.iter().enumerate() {
            if let Some(NumberOrIr::Ir(node)) = give.amount() {
                self.validate_expression(node, IrType::Number)
                    .map_err(|reason| format!("`{path}[{index}].amount`: {reason}"))?;
            }
            if let GiveDescriptor::Slot { slot, .. } = give {
                self.check_countable_slot(slot)
                    .map_err(|reason| format!("`{path}[{index}].slot`: {reason}"))?;
            }
        }
        Ok(())
    }

    /// Whether the engine can give and take `slot`: it must know the slot's
    /// bounds, and every machine must agree on its value.
    fn check_countable_slot(&self, slot: &str) -> Result<(), String> {
        let schema = self
            .schema
            .slot_schema(slot)
            .ok_or_else(|| format!("`{slot}` names no store slot"))?;
        if schema.slot_type != SlotType::Number {
            return Err(format!("`{slot}` is not a number slot"));
        }
        if schema.readonly {
            return Err(format!("`{slot}` is readonly"));
        }
        if schema.range.is_none() {
            return Err(format!("`{slot}` needs a `range`"));
        }
        if !schema.per_owner && schema.network != ReplicationScope::SharedGlobal {
            return Err(format!(
                "`{slot}` must be `perOwner: true` or `network: \"shared\"`; any other slot is a separate copy on each machine"
            ));
        }
        Ok(())
    }

    pub(crate) fn validate_expression(
        &self,
        node: &IrNode,
        expected: IrType,
    ) -> Result<(), String> {
        self.error.borrow_mut().take();
        let baked = BakedIr {
            version: CURRENT_IR_VERSION,
            output: None,
            root: node.clone(),
        };
        match bind(&baked, self) {
            Ok(program) if program.root_type == expected => Ok(()),
            Ok(program) => Err(format!(
                "expression must produce {:?}, got {:?}",
                expected, program.root_type
            )),
            Err(error @ BindError::UnknownInput { .. }) => Err(self
                .error
                .borrow_mut()
                .take()
                .unwrap_or_else(|| error.to_string())),
            Err(error) => Err(error.to_string()),
        }
    }
}

impl BindingScope for PlayerValueValidationScope<'_> {
    type InputHandle = IrType;
    type OutputHandle = IrType;

    fn resolve_input(&self, name: &str) -> Option<ResolvedInput<IrType>> {
        if let Some(mode) = name.strip_prefix(crate::attack_mode_inputs::ATTACK_MODE_INPUT_PREFIX) {
            if self.attack_modes.contains(mode) {
                return Some(ResolvedInput {
                    handle: IrType::Bool,
                    ir_type: IrType::Bool,
                });
            }
            self.error
                .borrow_mut()
                .get_or_insert(format!("`{mode}` names no declared attack mode"));
            return None;
        }
        if let Some(state) = name.strip_prefix(crate::life_state_inputs::LIFE_STATE_INPUT_PREFIX) {
            if self.schema.life_state_id(state).is_some() {
                return Some(ResolvedInput {
                    handle: IrType::Bool,
                    ir_type: IrType::Bool,
                });
            }
            self.error
                .borrow_mut()
                .get_or_insert(format!("`{state}` names no declared life state"));
            return None;
        }
        if let Some(slot) = crate::player_slots::PlayerSlot::from_name(name) {
            let ir_type = slot.ir_type();
            return Some(ResolvedInput {
                handle: ir_type,
                ir_type,
            });
        }
        if let Some((layer, _)) = crate::player_slots::defense_slot(name) {
            if self.defense.layer_index(layer).is_some() {
                return Some(ResolvedInput {
                    handle: IrType::Number,
                    ir_type: IrType::Number,
                });
            }
            self.error
                .borrow_mut()
                .get_or_insert(format!("`{layer}` names no registered defense layer"));
            return None;
        }
        if let Some((resource, _)) = crate::player_slots::resource_slot(name) {
            if self.resources.index_of(resource).is_some() {
                return Some(ResolvedInput {
                    handle: IrType::Number,
                    ir_type: IrType::Number,
                });
            }
            self.error
                .borrow_mut()
                .get_or_insert(format!("`{resource}` names no registered resource"));
            return None;
        }
        if name.starts_with('@') {
            self.error
                .borrow_mut()
                .get_or_insert(format!("`{name}` is not readable in a player expression"));
            return None;
        }
        if crate::player_event_scope::is_local_player_slot(name) {
            self.error.borrow_mut().get_or_insert(format!(
                "`{name}` is local display state, which a player expression cannot read"
            ));
            return None;
        }
        if let Some((key, field)) = OCCUPANCY_FAMILY.split_slot_name(name)
            && EngineStateFamily::is_slot_safe_key(key)
            && let Some((field_def, _)) = OCCUPANCY_FAMILY
                .member_fields()
                .find(|(f, _)| f.name == field)
            && let Some(ir_type) = StoreScope::project(&field_def.value_type.slot_type())
        {
            return Some(ResolvedInput {
                handle: ir_type,
                ir_type,
            });
        }
        match self.schema.store_record(name) {
            Some((Some(ir_type), _)) => Some(ResolvedInput {
                handle: ir_type,
                ir_type,
            }),
            Some((None, _)) => {
                self.error
                    .borrow_mut()
                    .get_or_insert(format!("`{name}` is neither a number nor a boolean slot"));
                None
            }
            None => {
                self.error
                    .borrow_mut()
                    .get_or_insert(format!("`{name}` names no store slot"));
                None
            }
        }
    }

    fn resolve_owned_input(&self, name: &str, _owner: &str) -> Option<ResolvedInput<IrType>> {
        self.error.borrow_mut().get_or_insert(format!(
            "`{name}` is addressed with byPlayer; a player expression already reads the evaluated player"
        ));
        None
    }

    fn resolve_output(&self, _name: &str) -> Option<ResolvedOutput<IrType>> {
        None
    }

    fn read(&self, handle: &IrType) -> IrValue {
        handle.zero()
    }

    fn write(&mut self, _handle: &IrType, _value: IrValue) {
        unreachable!("PlayerValueValidationScope is read-only")
    }
}
