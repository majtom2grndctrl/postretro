// NPCs that hold one behavior graph, run by the tick: each acts on its own
// facts and state. They spawn as a map's placements do.
// See: context/lib/entity_model.md §7c

use super::*;
use crate::scripting::builtins::data_archetype::apply_data_archetype_dispatch;
use crate::scripting::builtins::data_archetype_test_fixtures::{
    behavior_enemy_descriptor, placement,
};

const DT: f32 = 1.0 / 60.0;
const GRUNT: &str = "grunt";
/// Inside the 16 m at which the fixture's `idle` leaves for `attack`.
const NEAR: Vec3 = Vec3::new(10.0, 0.0, 0.0);
/// Past those 16 m.
const FAR: Vec3 = Vec3::new(40.0, 0.0, 0.0);

/// NPCs around a player at the origin.
struct Level {
    reg: EntityRegistry,
    runtime: AiRuntime,
}

impl Level {
    fn new() -> Self {
        let mut reg = EntityRegistry::new();
        spawn_player(&mut reg, Vec3::ZERO);
        Self {
            reg,
            runtime: AiRuntime::deciding_every_tick(),
        }
    }

    fn spawn(&mut self, descriptor: &EntityTypeDescriptor, position: Vec3) -> EntityId {
        let brains = |reg: &EntityRegistry| -> Vec<EntityId> {
            reg.iter_with_kind(ComponentKind::Brain)
                .map(|(id, _)| id)
                .collect()
        };
        let before = brains(&self.reg);
        let mut placed = placement(GRUNT, &[]);
        placed.origin = position;
        apply_data_archetype_dispatch(
            &[placed],
            std::slice::from_ref(descriptor),
            &HashSet::new(),
            &mut self.reg,
            None,
        );
        brains(&self.reg)
            .into_iter()
            .find(|id| !before.contains(id))
            .expect("the placement spawns an NPC")
    }

    fn tick(&mut self, descriptor: &EntityTypeDescriptor, generation: u64) {
        run_ai_tick_with_navigation_and_impact(
            &mut self.reg,
            &mut self.runtime,
            DT,
            AiTickInputs {
                nav_graph: None,
                mover_nav: crate::nav::MoverNav::none(),
                collision_world: None,
                descriptors: std::slice::from_ref(descriptor),
                descriptor_generation: generation,
                factions: &FactionRegistry::default(),
                faction_sentiment: &RefCell::new(FactionSentimentState::default()),
                clips: None,
                schedule: Default::default(),
                cpu: None,
            },
            |_| {},
        );
    }

    fn brain(&self, npc: EntityId) -> &BrainComponent {
        self.reg.get_component::<BrainComponent>(npc).unwrap()
    }

    fn state(&self, npc: EntityId) -> &str {
        self.brain(npc).state_name().unwrap()
    }
}

#[test]
fn npcs_sharing_a_graph_take_different_transitions_on_one_tick() {
    let grunt = behavior_enemy_descriptor(GRUNT);
    let mut level = Level::new();
    let mover = level.spawn(&grunt, FAR);
    let other = level.spawn(&grunt, FAR);
    assert!(Arc::ptr_eq(
        &level.brain(mover).graph,
        &level.brain(other).graph
    ));
    assert_ne!(
        level.brain(mover).behavior_draws.seed,
        level.brain(other).behavior_draws.seed,
        "each draws from its own seed"
    );
    for _ in 0..3 {
        level.tick(&grunt, 1);
        assert_eq!((level.state(mover), level.state(other)), ("idle", "idle"));
    }

    set_enemy_position(&mut level.reg, mover, NEAR);
    level.tick(&grunt, 1);
    assert_eq!((level.state(mover), level.state(other)), ("attack", "idle"));
    // One clock restarts with its own entry; the other runs on.
    let timer = |npc| level.brain(npc).activity_timer(0).unwrap();
    assert_eq!(timer(mover), 0.0);
    assert!(timer(other) > 0.0);
}

#[test]
fn a_reloaded_graph_runs_only_the_npcs_spawned_after_it() {
    let before = behavior_enemy_descriptor(GRUNT);
    let mut level = Level::new();
    let old = level.spawn(&before, FAR);
    level.tick(&before, 1);
    assert_eq!(level.state(old), "idle");

    let mut after = before.clone();
    let graph = Arc::make_mut(after.behavior.as_mut().unwrap());
    graph.envelope.transitions.get_mut("idle").unwrap()[0].when = target_within(100.0);
    let new = level.spawn(&after, FAR);
    for _ in 0..3 {
        level.tick(&after, 2);
        assert_eq!((level.state(old), level.state(new)), ("idle", "attack"));
    }
    assert!(Arc::ptr_eq(
        &level.brain(old).graph,
        before.behavior.as_ref().unwrap()
    ));
    assert!(Arc::ptr_eq(
        &level.brain(new).graph,
        after.behavior.as_ref().unwrap()
    ));
}

#[test]
fn a_restored_brain_behaves_as_the_one_it_was_saved_from() {
    let grunt = behavior_enemy_descriptor(GRUNT);
    let run = |restore: bool| {
        let mut level = Level::new();
        let npc = level.spawn(&grunt, NEAR);
        level.spawn(&grunt, FAR);
        if restore {
            let saved = serde_json::to_string(level.brain(npc)).unwrap();
            let restored: BrainComponent = serde_json::from_str(&saved).unwrap();
            level.reg.set_component(npc, restored).unwrap();
        }
        (0..5)
            .map(|_| {
                level.tick(&grunt, 1);
                level.brain(npc).clone()
            })
            .collect::<Vec<_>>()
    };
    let spawned = run(false);
    assert_eq!(spawned[0].state_name(), Some("attack"));
    assert_eq!(run(true), spawned);
}
