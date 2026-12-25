// Test fixture: an NPC that can enter the life states "alive" and "dead", and
// does nothing else.
// See: context/lib/entity_model.md §7c

use std::collections::BTreeMap;

use postretro_entities::components::brain::BrainComponent;
use postretro_entities::{
    BehaviorGraphDescriptor, EntityId, EntityRegistry, LifeStatesDescriptor, NpcBody,
    NpcLifeStateProfile, Transform,
};

/// A living NPC tagged `tag`.
pub(super) fn spawn_npc(registry: &mut EntityRegistry, tag: &str) -> EntityId {
    let graph: BehaviorGraphDescriptor = serde_json::from_value(serde_json::json!({
        "initial": "idle",
        "activities": { "idle": { "motion": "hold" } },
        "transitions": {},
        "moveSpeed": 0.0,
    }))
    .unwrap();
    let life = LifeStatesDescriptor {
        initial: "alive".into(),
        states: Default::default(),
        npc_states: BTreeMap::from([
            ("alive".into(), NpcLifeStateProfile::default()),
            (
                "dead".into(),
                NpcLifeStateProfile {
                    body: NpcBody::Corpse,
                    ..Default::default()
                },
            ),
        ])
        .into(),
        rejoin: Default::default(),
        state_ids: BTreeMap::from([("alive".into(), 0), ("dead".into(), 1)]).into(),
        table_revision: 0,
    };
    let npc = registry.spawn(Transform::default());
    registry
        .set_component(npc, BrainComponent::from_graph(&graph))
        .unwrap();
    registry.bind_npc_life_states(npc, Some(&life), None);
    registry.set_tags(npc, vec![tag.to_string()]).unwrap();
    npc
}
