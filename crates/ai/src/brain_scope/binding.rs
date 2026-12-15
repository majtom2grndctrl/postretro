// Binding and reading the brain guard namespace.
// See: context/lib/scripting.md §11.

use super::*;

impl BindingScope for BrainScope {
    type InputHandle = BrainInputHandle;
    // Read-only scope: no output is ever resolved, so this is never constructed.
    type OutputHandle = BrainInputHandle;

    fn resolve_input(&self, name: &str) -> Option<ResolvedInput<BrainInputHandle>> {
        match resolve_brain_input(name)? {
            BrainInputRef::Fixed { index, ir_type } => Some(ResolvedInput {
                handle: BrainInputHandle::Fixed(index),
                ir_type,
            }),
            BrainInputRef::State(field) => Some(ResolvedInput {
                handle: BrainInputHandle::State(self.intern_state_field(field)),
                ir_type: IrType::Number,
            }),
            BrainInputRef::Defense { layer, capacity } => Some(ResolvedInput {
                handle: BrainInputHandle::Defense(self.defense.bind(layer, capacity)),
                ir_type: IrType::Number,
            }),
            BrainInputRef::AttackTurnHeld(attack) => Some(ResolvedInput {
                handle: BrainInputHandle::AttackTurn(
                    self.intern_attack_turn_read(attack, AttackTurnRead::Held),
                ),
                ir_type: IrType::Bool,
            }),
            BrainInputRef::AttackTurnFree(attack) => Some(ResolvedInput {
                handle: BrainInputHandle::AttackTurn(
                    self.intern_attack_turn_read(attack, AttackTurnRead::Free),
                ),
                ir_type: IrType::Bool,
            }),
            BrainInputRef::Carries(weapon) => Some(ResolvedInput {
                handle: BrainInputHandle::Equipment(self.equipment.bind(weapon, false)),
                ir_type: IrType::Bool,
            }),
            BrainInputRef::Wields(weapon) => Some(ResolvedInput {
                handle: BrainInputHandle::Equipment(self.equipment.bind(weapon, true)),
                ir_type: IrType::Bool,
            }),
            BrainInputRef::Status(status) => Some(ResolvedInput {
                handle: BrainInputHandle::Status(self.intern_status_read(status)),
                ir_type: IrType::Bool,
            }),
        }
    }

    fn resolve_output(&self, _name: &str) -> Option<ResolvedOutput<BrainInputHandle>> {
        // Guards are read-only. Per-entity state is written by impact policies
        // and reactions through their own scopes, never by a transition guard.
        None
    }

    fn read(&self, handle: &BrainInputHandle) -> IrValue {
        // Total: the handle came from a successful `resolve_input`, so its index
        // is in bounds and its slot holds a value of the resolved type.
        match handle {
            BrainInputHandle::Fixed(index) => self.fixed[*index],
            BrainInputHandle::State(index) => IrValue::Number(self.state_values.borrow()[*index]),
            // An entity without that layer reads 0, as an unset state does.
            BrainInputHandle::Defense(index) => {
                IrValue::Number(self.defense.get(*index).unwrap_or(0.0))
            }
            BrainInputHandle::AttackTurn(index) => {
                IrValue::Bool(self.attack_turn_values.borrow()[*index])
            }
            BrainInputHandle::Status(index) => IrValue::Bool(self.status_values.borrow()[*index]),
            BrainInputHandle::Equipment(index) => IrValue::Bool(self.equipment.read(*index)),
        }
    }

    fn write(&mut self, _handle: &BrainInputHandle, _value: IrValue) {
        unreachable!("BrainScope is read-only; resolve_output never grants a write handle")
    }
}
