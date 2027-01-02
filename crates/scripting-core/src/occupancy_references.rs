// The `occupancy` family members the scripts reference, collected from the
// descriptors they evaluated to, never from source text.
// See: context/lib/scripting.md §5 (Occupancy)

use std::collections::BTreeSet;

use postretro_entities::engine_state_collections::{EngineStateFamily, OCCUPANCY_FAMILY};
use postretro_foundation::resources::ResourceDeclaration;
use postretro_foundation::transactions::TransactionDescriptor;
use postretro_foundation::{GiveDescriptor, IrNode, NumberOrIr, TouchableDescriptor};

use crate::data_descriptors::{
    CrossingCondition, CrossingDescriptor, EntityTypeDescriptor, PlayerEventDescriptor,
    ReactionDescriptor,
};
use crate::ir_layer_validation::{entity_value_expressions, resource_expressions};
use crate::slot_table::SlotTable;
use crate::ui::descriptor::AnchoredTree;

/// Referenced `occupancy` tags, split into the ones that can form member slot
/// names and the ones that cannot (`.` or `:` in the tag).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FamilyReferences {
    pub keys: BTreeSet<String>,
    pub unformable: BTreeSet<String>,
}

impl FamilyReferences {
    fn family() -> &'static EngineStateFamily<'static> {
        &OCCUPANCY_FAMILY
    }

    /// Note one slot name; anything outside the family is ignored.
    pub fn note_slot(&mut self, name: &str) {
        let Some((key, _)) = Self::family().split_slot_name(name) else {
            return;
        };
        if EngineStateFamily::is_slot_safe_key(key) {
            self.keys.insert(key.to_string());
        } else {
            self.unformable.insert(key.to_string());
        }
    }

    pub fn note_ir(&mut self, ir: &IrNode) {
        ir.for_each_input(&mut |name, _| self.note_slot(name));
    }

    /// Every string in a lowered JSON value: reaction args carry slot names
    /// as IR input leaves, `updateState` targets and the like.
    pub fn note_json(&mut self, value: &serde_json::Value) {
        match value {
            serde_json::Value::String(text) => self.note_slot(text),
            serde_json::Value::Array(items) => items.iter().for_each(|item| self.note_json(item)),
            serde_json::Value::Object(map) => map.values().for_each(|item| self.note_json(item)),
            _ => {}
        }
    }

    pub fn note_crossing(&mut self, crossing: &CrossingDescriptor) {
        if let Some(slot) = &crossing.slot {
            self.note_slot(slot);
        }
        if let CrossingCondition::Ir(ir) = &crossing.condition {
            self.note_ir(ir);
        }
    }

    pub fn note_player_event(&mut self, event: &PlayerEventDescriptor) {
        if let Some((_, condition)) = event.trigger.expression() {
            self.note_ir(condition);
        }
    }

    pub fn note_transaction(&mut self, transaction: &TransactionDescriptor) {
        self.note_gives(&transaction.cost);
        self.note_gives(&transaction.gives);
        transaction.when.iter().for_each(|when| self.note_ir(when));
    }

    fn note_touchable(&mut self, touchable: &TouchableDescriptor) {
        self.note_gives(&touchable.gives);
        self.note_gives(touchable.if_owned.as_deref().unwrap_or_default());
        let take_when = touchable.take_when.iter();
        take_when.for_each(|when| self.note_ir(when));
    }

    /// The expressions that set the entity's own values, and its item's.
    pub fn note_entity(&mut self, entity: &EntityTypeDescriptor) {
        entity_value_expressions(entity).for_each(|(_, _, value)| self.note_ir(value));
        if let Some(touchable) = &entity.touchable {
            self.note_touchable(touchable);
        }
    }

    pub fn note_resource(&mut self, resource: &ResourceDeclaration) {
        resource_expressions(resource).for_each(|(_, _, value)| self.note_ir(value));
    }

    fn note_gives(&mut self, gives: &[GiveDescriptor]) {
        for give in gives {
            if let Some(NumberOrIr::Ir(amount)) = give.amount() {
                self.note_ir(amount);
            }
        }
    }

    pub fn note_reaction(&mut self, reaction: &ReactionDescriptor) {
        match reaction {
            ReactionDescriptor::Progress(_) => {}
            ReactionDescriptor::Primitive(primitive) => self.note_json(&primitive.args),
            ReactionDescriptor::Sequence(steps) => {
                steps.iter().for_each(|step| self.note_json(&step.args));
            }
        }
    }

    /// A UI tree's binds and predicates, read from its wire form.
    pub fn note_ui_tree(&mut self, tree: &AnchoredTree) {
        if let Ok(value) = serde_json::to_value(tree) {
            self.note_json(&value);
        }
    }

    /// Every store accumulator in the table. Stores are declared only by the
    /// mod, so these are mod-scope references.
    pub fn note_accumulators(&mut self, slot_table: &SlotTable) {
        for (_, record) in slot_table.iter() {
            if let Some(ir) = &record.schema.accumulate {
                self.note_ir(ir);
            }
        }
    }

    /// Warn once for each tag that cannot form a slot name. It gets no family.
    pub fn warn_unformable(&self, scope: &str) {
        for tag in &self.unformable {
            log::warn!(
                "[Scripting] {scope} references occupancy tag `{tag}`, which cannot form a state slot name (it is empty or contains `.` or `:`); it gets no occupancy family"
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::data_descriptors::{
        InventoryDescriptor, NamedReaction, PlayerEventEdge, PlayerEventTrigger,
        PrimitiveDescriptor, WeaponSpeedDescriptor,
    };
    use postretro_foundation::defense::HandleRef;
    use postretro_foundation::resources::ResourceRefillDeclaration;
    use postretro_foundation::{AuthoredHandle, Credits, DefenseLayerEntry, HealthDescriptor};

    #[test]
    fn references_collect_from_crossings_reactions_player_events_ir_and_ui_binds() {
        let mut refs = FamilyReferences::default();
        refs.note_crossing(&CrossingDescriptor {
            slot: Some("occupancy.vault-plates.occupiedCount".to_string()),
            condition: CrossingCondition::Above { threshold: 1.0 },
            max: 1.0,
            edge: None,
            fire: Vec::new(),
        });
        refs.note_crossing(&CrossingDescriptor {
            slot: None,
            condition: CrossingCondition::Ir(IrNode::Input {
                name: "occupancy.airlock.occupants".to_string(),
                owner: None,
            }),
            max: 1.0,
            edge: None,
            fire: Vec::new(),
        });
        let reaction = NamedReaction {
            name: "r".to_string(),
            unnamed: false,
            descriptor: ReactionDescriptor::Primitive(PrimitiveDescriptor {
                primitive: "setState".to_string(),
                target: None,
                kind: None,
                tag: None,
                on_complete: None,
                args: serde_json::json!({
                    "value": { "op": "input", "name": "occupancy.hill.occupants" },
                    "note": "occupancy.a.b.occupants",
                }),
            }),
        };
        refs.note_reaction(&reaction.descriptor);
        refs.note_player_event(&PlayerEventDescriptor {
            trigger: PlayerEventTrigger::Edge {
                edge: PlayerEventEdge::Ceases,
                condition: IrNode::Input {
                    name: "occupancy.shop.inside".to_string(),
                    owner: None,
                },
            },
            fire: Vec::new(),
            levels: Vec::new(),
            authored_index: 0,
        });
        refs.note_slot("occupancy.bad:tag.occupants");
        refs.note_slot("occupancy..occupants");
        refs.note_slot("occupancyBoard.x.occupants");
        refs.note_slot("occupancy.hill.held");
        assert_eq!(
            refs.keys,
            ["airlock", "hill", "shop", "vault-plates"]
                .into_iter()
                .map(str::to_string)
                .collect()
        );
        assert_eq!(
            refs.unformable,
            ["", "a.b", "bad:tag"]
                .into_iter()
                .map(str::to_string)
                .collect()
        );
    }

    #[test]
    fn references_collect_from_every_expression_of_sales_and_items() {
        let input = |tag: &str| IrNode::Input {
            name: format!("occupancy.{tag}.occupants"),
            owner: None,
        };
        let give = |tag: &str| GiveDescriptor::Health {
            amount: NumberOrIr::Ir(input(tag)),
        };
        let mut refs = FamilyReferences::default();
        refs.note_transaction(&TransactionDescriptor {
            name: "vend".to_string(),
            cost: vec![give("cost")],
            gives: vec![give("gives")],
            when: Some(input("when")),
            credits: Credits::default(),
        });
        refs.note_touchable(&TouchableDescriptor {
            gives: vec![give("item-gives")],
            if_owned: Some(vec![give("item-owned")]),
            take_when: Some(input("item-when")),
            ..TouchableDescriptor::default()
        });
        let keys: Vec<&str> = refs.keys.iter().map(String::as_str).collect();
        let tags = ["cost", "gives", "item-gives", "item-owned", "item-when"];
        assert_eq!(keys, [&tags[..], &["when"]].concat());
    }

    /// Regression: an occupancy count read only by an entity's own values or a
    /// resource got no family, so the value kept its default for good.
    #[test]
    fn references_collect_from_every_value_of_an_entity_and_a_resource() {
        let input = |tag: &str| {
            NumberOrIr::Ir(IrNode::Input {
                name: format!("occupancy.{tag}.occupants"),
                owner: None,
            })
        };
        let resist = |tag: &str| BTreeMap::from([("shock".to_string(), input(tag))]);
        let shield = HandleRef::DefenseLayer {
            name: "shield".to_string(),
        };
        let entity = EntityTypeDescriptor {
            life_states: None,
            faction: None,
            ghost: false,
            tolerance: None,
            canonical_name: Some("player".to_string()),
            inventory: Some(InventoryDescriptor {
                loadout: Vec::new(),
                quick_melee: Default::default(),
                slots: Some(input("slots")),
                when_full: Default::default(),
            }),
            light: None,
            emitter: None,
            npc_movement: None,
            movement: None,
            weapon: None,
            weapon_speed: Some(WeaponSpeedDescriptor {
                switch: Some(input("speed-switch")),
                reload: Some(input("speed-reload")),
                attack: Some(input("speed-attack")),
            }),
            touchable: None,
            mesh: None,
            health: Some(HealthDescriptor {
                max_expr: input("health").as_ir().cloned(),
                layers: vec![DefenseLayerEntry {
                    layer: AuthoredHandle::from_handle(&shield),
                    capacity: input("layer"),
                    recharge_delay_ms: Some(input("layer-delay")),
                    recharge_rate: Some(input("layer-rate")),
                    resist: resist("layer-resist"),
                }],
                resist: resist("resist"),
                ..Default::default()
            }),
            behavior: None,
            equipment: None,
            arms: None,
        };
        let mut refs = FamilyReferences::default();
        refs.note_entity(&entity);
        refs.note_resource(&ResourceDeclaration {
            name: "charge".to_string(),
            max: input("resource"),
            refill: Some(ResourceRefillDeclaration {
                per_second: input("resource-rate"),
                delay_ms: input("resource-delay"),
            }),
        });
        let keys: Vec<&str> = refs.keys.iter().map(String::as_str).collect();
        let health = ["health", "layer", "layer-delay", "layer-rate"];
        let resists = ["layer-resist", "resist"];
        let resource = ["resource", "resource-delay", "resource-rate"];
        let rest = ["slots", "speed-attack", "speed-reload", "speed-switch"];
        assert_eq!(keys, [&health[..], &resists, &resource, &rest].concat());
    }
}
