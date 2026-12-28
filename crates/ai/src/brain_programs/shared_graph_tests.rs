// What NPCs of one archetype hold in common, and how long it lives. NPCs here
// spawn as a map's placements do.
// See: context/lib/entity_model.md §7c

use postretro_entities::components::brain::{BrainComponent, attach_brain_graph};
use postretro_sim::scripting::builtins::data_archetype::apply_data_archetype_dispatch;
use postretro_sim::scripting::builtins::data_archetype_test_fixtures::{
    behavior_enemy_descriptor, placement,
};

use super::*;

/// A level holding one NPC per name in `placed`, in that order.
fn level(descriptors: &[EntityTypeDescriptor], placed: &[&str]) -> (EntityRegistry, Vec<EntityId>) {
    let placements: Vec<_> = placed.iter().map(|name| placement(name, &[])).collect();
    let mut registry = EntityRegistry::new();
    apply_data_archetype_dispatch(
        &placements,
        descriptors,
        &HashSet::new(),
        &mut registry,
        None,
    );
    let npcs: Vec<_> = registry
        .iter_with_kind(ComponentKind::Brain)
        .map(|(id, _)| id)
        .collect();
    assert_eq!(npcs.len(), placed.len(), "every placement spawns an NPC");
    (registry, npcs)
}

fn graph_of(registry: &EntityRegistry, npc: EntityId) -> &Arc<BehaviorGraphDescriptor> {
    &registry.get_component::<BrainComponent>(npc).unwrap().graph
}

#[test]
fn npcs_of_one_archetype_share_a_graph_and_its_programs_and_other_archetypes_do_not() {
    let descriptors = [
        behavior_enemy_descriptor("grunt"),
        behavior_enemy_descriptor("brute"),
    ];
    let (registry, npcs) = level(&descriptors, &["grunt", "grunt", "brute"]);
    let authored = descriptors[0].behavior.as_ref().unwrap();
    assert!(Arc::ptr_eq(graph_of(&registry, npcs[0]), authored));
    assert!(Arc::ptr_eq(graph_of(&registry, npcs[1]), authored));
    // The brute's graph reads the same and is still its own.
    assert_eq!(graph_of(&registry, npcs[2]), authored);
    assert!(!Arc::ptr_eq(graph_of(&registry, npcs[2]), authored));

    let mut programs = BrainPrograms::new();
    programs.sync(&registry, &descriptors, 1, &mut HashSet::new());
    let shared = |npc: EntityId| &programs.get(npc).unwrap().programs;
    assert!(Arc::ptr_eq(shared(npcs[0]), shared(npcs[1])));
    assert!(!Arc::ptr_eq(shared(npcs[0]), shared(npcs[2])));
    assert_eq!(programs.graphs.len(), 2, "one set for each archetype");
}

#[test]
fn a_graphs_programs_last_until_the_last_npc_holding_it_is_gone() {
    let descriptors = [behavior_enemy_descriptor("grunt")];
    let (mut registry, npcs) = level(&descriptors, &["grunt", "grunt"]);
    let mut programs = BrainPrograms::new();
    let mut warned = HashSet::new();
    programs.sync(&registry, &descriptors, 1, &mut warned);
    let bound = Arc::downgrade(&programs.get(npcs[0]).unwrap().programs);

    registry.despawn(npcs[0]).unwrap();
    programs.sync(&registry, &descriptors, 1, &mut warned);
    assert!(programs.get(npcs[0]).is_none());
    let survivor = &programs.get(npcs[1]).unwrap().programs;
    assert!(
        std::ptr::eq(bound.as_ptr(), Arc::as_ptr(survivor)),
        "the survivor keeps the programs it had"
    );

    registry.despawn(npcs[1]).unwrap();
    programs.sync(&registry, &descriptors, 1, &mut warned);
    assert!(bound.upgrade().is_none());
    assert_eq!(programs.graphs.len(), 0);
}

// Production change this catches: a graph dropped only with the NPC that held it.
#[test]
fn a_graph_the_last_npc_left_for_another_takes_its_programs_with_it() {
    let descriptors = [behavior_enemy_descriptor("grunt")];
    let (mut registry, npcs) = level(&descriptors, &["grunt", "grunt"]);
    let mut programs = BrainPrograms::new();
    let mut warned = HashSet::new();
    programs.sync(&registry, &descriptors, 1, &mut warned);
    let left = Arc::downgrade(&programs.get(npcs[0]).unwrap().programs);

    // One of its own for each in turn, reading as the shared one does.
    for npc in npcs {
        assert!(left.upgrade().is_some(), "an NPC still holds it");
        let graph = Arc::new(BehaviorGraphDescriptor::clone(graph_of(&registry, npc)));
        attach_brain_graph(&mut registry, npc, graph).unwrap();
        programs.sync(&registry, &descriptors, 1, &mut warned);
        assert_eq!(programs.graphs.len(), 2, "and no graph more than are held");
    }
    assert!(left.upgrade().is_none());
}

#[test]
fn a_brain_restored_from_its_serialized_form_binds_its_own_programs() {
    let descriptors = [behavior_enemy_descriptor("grunt")];
    let (mut registry, npcs) = level(&descriptors, &["grunt", "grunt"]);
    let spawned = registry.get_component::<BrainComponent>(npcs[1]).unwrap();
    let restored: BrainComponent =
        serde_json::from_str(&serde_json::to_string(spawned).unwrap()).unwrap();
    assert_eq!(&restored, spawned);
    registry.set_component(npcs[1], restored).unwrap();

    let mut programs = BrainPrograms::new();
    programs.sync(&registry, &descriptors, 1, &mut HashSet::new());
    let entry = |npc: EntityId| programs.get(npc).unwrap();
    assert!(!Arc::ptr_eq(
        &entry(npcs[0]).programs,
        &entry(npcs[1]).programs
    ));
    assert!(Arc::ptr_eq(
        entry(npcs[1]).graph(),
        graph_of(&registry, npcs[1])
    ));
}
