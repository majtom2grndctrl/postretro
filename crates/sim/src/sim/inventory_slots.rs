// Bound `components.inventory.slots` expressions: evaluated at spawn/bind and
// each tick start. Fractions floor, values outside 1..=64 clamp with one
// warning per pawn, and lowering `max_slots` drops no carried weapon.
// See: context/lib/items.md §2

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;

use postretro_entities::ScriptCtx;
use postretro_entities::components::inventory::{
    DEFAULT_WIELDABLE_SLOTS, Inventory, InventorySlotSource, WIELDABLE_SLOT_CAPACITY,
};
use postretro_entities::provenance::DescriptorProvenance;
use postretro_entities::registry::{ComponentKind, EntityId, EntityRegistry};
use postretro_foundation::NumberOrIr;
use postretro_scripting_core::ir_layer_validation::LayerScopeEntity;

use super::entity_expressions::{BoundValue, EntityExpressions};

const SLOT_EVAL_WIDE_RANGE: (f32, f32) = (f32::NEG_INFINITY, f32::INFINITY);

/// The host's bound `components.inventory.slots` expressions, keyed by
/// descriptor canonical name.
pub struct InventorySlotParameters {
    authoritative: Rc<Cell<bool>>,
    expressions: EntityExpressions,
    entries: HashMap<String, BoundValue>,
}

impl InventorySlotParameters {
    pub fn bind(ctx: &ScriptCtx) -> Self {
        let expressions =
            EntityExpressions::new("Inventory", "inventory `slots`", ctx.slot_table.clone());
        let mut entries = HashMap::new();
        let data_registry = ctx.data_registry.borrow();
        for descriptor in &data_registry.entities {
            let (Some(name), Some(inventory)) = (
                descriptor.canonical_name.as_deref(),
                descriptor.inventory.as_ref(),
            ) else {
                continue;
            };
            let Some(NumberOrIr::Ir(_)) = inventory.slots.as_ref() else {
                continue;
            };
            expressions.bind_for(if descriptor.movement.is_some() {
                LayerScopeEntity::Player
            } else {
                LayerScopeEntity::Other
            });
            let bound = expressions.bind_entry(
                name,
                "components.inventory.slots",
                inventory.slots.as_ref(),
            );
            if !bound.is_literal() {
                entries.insert(name.to_string(), bound);
            }
        }
        Self {
            authoritative: ctx.owner_slot_writes_enabled.clone(),
            expressions,
            entries,
        }
    }

    pub fn install(ctx: &ScriptCtx) {
        let source: Rc<dyn InventorySlotSource> = Rc::new(Self::bind(ctx));
        ctx.registry.borrow_mut().set_inventory_slots(Some(source));
    }
}

/// Floor and clamp an evaluated `inventory.slots` value into `1..=64`, warning
/// at most once per pawn when outside the valid range or non-finite.
pub fn clamp_inventory_slots(raw: f32, pawn: EntityId, warned: &mut bool) -> u8 {
    let floored = raw.floor();
    let clamped = if !floored.is_finite() {
        if !*warned {
            log::warn!(
                "[Inventory] pawn {pawn}: `inventory.slots` evaluated to non-finite value {raw}; clamping to 1"
            );
            *warned = true;
        }
        1
    } else if floored < 1.0 {
        if !*warned {
            log::warn!(
                "[Inventory] pawn {pawn}: `inventory.slots` evaluated to {floored}; clamping to 1"
            );
            *warned = true;
        }
        1
    } else if floored > WIELDABLE_SLOT_CAPACITY as f32 {
        if !*warned {
            log::warn!(
                "[Inventory] pawn {pawn}: `inventory.slots` evaluated to {floored}; clamping to {WIELDABLE_SLOT_CAPACITY}"
            );
            *warned = true;
        }
        WIELDABLE_SLOT_CAPACITY as u8
    } else {
        floored as u8
    };
    clamped
}

impl InventorySlotSource for InventorySlotParameters {
    fn evaluate_slots(
        &self,
        registry: &EntityRegistry,
        pawn: EntityId,
        descriptor: &str,
        warned: &mut bool,
        shared_tick: Option<u64>,
    ) -> Option<u8> {
        if !self.authoritative.get() {
            return None;
        }
        let bound = self.entries.get(descriptor)?;
        self.expressions.seed(registry, pawn);
        let mut evaluated = f32::NAN;
        self.expressions
            .evaluate_into(bound, SLOT_EVAL_WIDE_RANGE, &mut evaluated, shared_tick);
        if evaluated.is_nan() {
            return None;
        }
        Some(clamp_inventory_slots(evaluated, pawn, warned))
    }

    fn has_any_dynamic(&self) -> bool {
        !self.entries.is_empty()
    }
}

/// Evaluate `inventory.slots` for `pawn` when spawned or composed, falling back
/// to the descriptor's literal or [`DEFAULT_WIELDABLE_SLOTS`].
pub(crate) fn initial_max_slots(
    registry: &EntityRegistry,
    pawn: EntityId,
    pawn_descriptor: &postretro_entities::EntityTypeDescriptor,
    warned: &mut bool,
) -> u8 {
    let Some(inventory) = pawn_descriptor.inventory.as_ref() else {
        return DEFAULT_WIELDABLE_SLOTS;
    };
    if let Some(literal) = inventory.literal_slots() {
        return literal;
    }
    if let (Some(source), Some(name)) = (
        registry.inventory_slots(),
        pawn_descriptor.canonical_name.as_deref(),
    ) && let Some(value) = source.evaluate_slots(registry, pawn, name, warned, None)
    {
        return value;
    }
    DEFAULT_WIELDABLE_SLOTS
}

/// Refresh `Inventory::max_slots` on every pawn carrying a dynamic
/// `inventory.slots` expression. Lowering `max_slots` drops nothing (AC 31).
pub fn evaluate_inventory_slots(registry: &mut EntityRegistry) {
    let Some(source) = registry.inventory_slots().cloned() else {
        return;
    };
    if !source.has_any_dynamic() {
        return;
    }
    let pawns: Vec<(EntityId, String)> = registry
        .iter_with_kind(ComponentKind::Inventory)
        .filter_map(|(pawn, _)| {
            let name = registry
                .get_component::<DescriptorProvenance>(pawn)
                .ok()?
                .canonical_name
                .clone();
            Some((pawn, name))
        })
        .collect();
    for (pawn, name) in pawns {
        let Ok(current) = registry.get_component::<Inventory>(pawn) else {
            continue;
        };
        let prev_max = current.max_slots;
        let prev_warned = current.slots_clamp_warned.0;
        let mut warned = prev_warned;
        let next = source.evaluate_slots(
            registry,
            pawn,
            &name,
            &mut warned,
            Some(registry.host_tick()),
        );
        let next_max = next.unwrap_or(prev_max);
        if next_max == prev_max && warned == prev_warned {
            continue;
        }
        let Ok(mut updated) = registry.get_component::<Inventory>(pawn).cloned() else {
            continue;
        };
        updated.max_slots = next_max;
        updated.slots_clamp_warned.0 = warned;
        let _ = registry.set_component(pawn, updated);
    }
}
