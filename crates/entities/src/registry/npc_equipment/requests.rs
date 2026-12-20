// Reaction-ordered host queue: subjects bind when the reaction runs, names at next-tick apply.
// See: context/lib/scripting.md §12 (Equipment steps), entity_model.md §7c.
use super::*;
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NpcEquipmentRequestKind {
    Equip { set: String },
    Wield { weapon: String },
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NpcEquipmentRequest {
    pub subjects: Vec<EntityId>,
    pub kind: NpcEquipmentRequestKind,
}
impl EntityRegistry {
    pub fn queue_npc_equipment_request(&mut self, request: NpcEquipmentRequest) {
        self.npc_equipment.requests.push(request);
    }
    pub fn take_npc_equipment_requests(&mut self) -> Vec<NpcEquipmentRequest> {
        std::mem::take(&mut self.npc_equipment.requests)
    }
    pub fn restore_npc_equipment_requests(&mut self, mut requests: Vec<NpcEquipmentRequest>) {
        debug_assert!(requests.is_empty());
        requests.append(&mut self.npc_equipment.requests);
        self.npc_equipment.requests = requests;
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::Transform;
    #[test]
    fn npc_equipment_queue_keeps_reaction_order_generations_and_reuses_storage() {
        let mut registry = EntityRegistry::new();
        let old = registry.spawn(Transform::default());
        registry.queue_npc_equipment_request(NpcEquipmentRequest {
            subjects: vec![old],
            kind: NpcEquipmentRequestKind::Equip { set: "kit".into() },
        });
        registry.queue_npc_equipment_request(NpcEquipmentRequest {
            subjects: vec![old],
            kind: NpcEquipmentRequestKind::Wield {
                weapon: "rifle".into(),
            },
        });
        registry.despawn(old).unwrap();
        let new = registry.spawn(Transform::default());
        assert_ne!(old, new);
        let mut requests = registry.take_npc_equipment_requests();
        assert_eq!(requests.len(), 2);
        assert_eq!(requests[0].subjects, [old]);
        assert!(matches!(
            requests[0].kind,
            NpcEquipmentRequestKind::Equip { .. }
        ));
        assert!(matches!(
            requests[1].kind,
            NpcEquipmentRequestKind::Wield { .. }
        ));
        let capacity = requests.capacity();
        requests.clear();
        registry.restore_npc_equipment_requests(requests);
        assert!(registry.take_npc_equipment_requests().capacity() >= capacity);
    }
    #[test]
    fn npc_equipment_queue_level_unload_discards_old_subjects_and_requests() {
        let mut registry = EntityRegistry::new();
        let id = registry.spawn(Transform::default());
        registry.queue_npc_equipment_request(NpcEquipmentRequest {
            subjects: vec![id],
            kind: NpcEquipmentRequestKind::Equip { set: "kit".into() },
        });
        registry.clear_for_level_unload();
        assert!(registry.take_npc_equipment_requests().is_empty());
    }
}
