// The warning about an enemy placed inside a volume that stops it: from the map,
// and from a spawner that keeps firing.
// See: context/lib/entity_model.md §7 (Blocking Volumes)

use std::collections::{HashMap, HashSet};

use glam::Vec3;
use log::Level;
use postretro_entities::components::spawner::SpawnerComponent;
use postretro_entities::{ComponentKind, EntityId, EntityRegistry, Transform};
use postretro_level_format::blocking_volumes::BlockedBodies;
use postretro_test_log_capture::LogCapture;

use crate::blocked_placement::warn_if_inside_volume;
use crate::collision::test_volumes::volume_box;
use crate::collision::{CollisionWorld, NpcVolumes};
use crate::scripting::builtins::data_archetype::apply_data_archetype_dispatch;
use crate::scripting::builtins::data_archetype_test_fixtures::{
    behavior_enemy_descriptor, placement,
};
use crate::scripting::map_entity::MapEntity;
use crate::spawner::{SpawnContext, spawn_from_spawner_targets};

const CULTIST: &str = "cultist";

/// The warning for `name` with its feet at `at`, in TrenchBroom units.
fn warning(name: &str, at: &str) -> String {
    format!(
        "[Spawn] `{name}` is placed inside a `blocking_volume` that stops NPCs at TrenchBroom \
         ({at}); it cannot move"
    )
}

/// A 2 m cube of volume standing on y = 0 about x = `x`.
fn cube(blocks: BlockedBodies, x: f32) -> NpcVolumes {
    CollisionWorld::new()
        .with_blocking_volumes_for_test(&[volume_box(
            blocks,
            Vec3::new(x - 1.0, 0.0, -1.0),
            Vec3::new(x + 1.0, 2.0, 1.0),
        )])
        .npc_volumes()
}

fn placed(name: &str, feet: Vec3) -> MapEntity {
    MapEntity {
        origin: feet,
        ..placement(name, &[])
    }
}

/// Place these from the map, as level install does, then check them.
fn place_and_check(volumes: &NpcVolumes, placements: &[MapEntity]) -> LogCapture {
    let descriptors = [
        behavior_enemy_descriptor(CULTIST),
        behavior_enemy_descriptor("brute"),
    ];
    let mut registry = EntityRegistry::new();
    let handled = apply_data_archetype_dispatch(
        placements,
        &descriptors,
        &HashSet::new(),
        &mut registry,
        None,
    );
    assert!(!handled.is_empty(), "the enemies are placed");
    let log = LogCapture::start();
    for (enemy, _) in registry.iter_with_kind(ComponentKind::Agent) {
        warn_if_inside_volume(volumes, &registry, enemy);
    }
    log
}

#[test]
fn each_map_enemy_inside_a_volume_that_stops_it_warns_once_by_name_and_place() {
    for blocks in [BlockedBodies::NPCS, BlockedBodies::EVERYONE] {
        let log = place_and_check(
            &cube(blocks, 0.0),
            &[
                placed(CULTIST, Vec3::new(0.254, 0.0, 0.508)),
                placed("brute", Vec3::new(0.0, 0.508, 0.0)),
                placed(CULTIST, Vec3::X * 5.0),
            ],
        );
        log.assert_logged_once(Level::Warn, &warning(CULTIST, "-20 -10 0"));
        log.assert_logged_once(Level::Warn, &warning("brute", "0 0 20"));
        assert_eq!(log.records().len(), 2, "the one in the open says nothing");
    }
}

#[test]
fn an_enemy_on_a_volumes_top_or_in_one_that_stops_only_players_is_quiet() {
    let on_top = [placed(CULTIST, Vec3::Y * 2.0)];
    let inside = [placed(CULTIST, Vec3::ZERO)];
    for (volumes, placements) in [
        (cube(BlockedBodies::NPCS, 0.0), &on_top),
        (cube(BlockedBodies::PLAYERS, 0.0), &inside),
        (NpcVolumes::default(), &inside),
    ] {
        let log = place_and_check(&volumes, placements);
        assert!(log.records().is_empty(), "{:?}", log.records());
    }
}

struct Spawners {
    registry: EntityRegistry,
    context: SpawnContext,
}

impl Spawners {
    fn new(volumes: NpcVolumes) -> Self {
        let context = SpawnContext::default();
        context.set_npc_volumes(volumes);
        let mut spawners = Self {
            registry: EntityRegistry::new(),
            context,
        };
        spawners.load_level();
        spawners
    }

    fn load_level(&mut self) {
        let cultist = behavior_enemy_descriptor(CULTIST);
        self.context.replace_level_data(
            HashMap::from([(CULTIST.to_string(), cultist.clone())]),
            None,
            &[cultist],
        );
    }

    fn add(&mut self, position: Vec3, count: u32) -> EntityId {
        let spawner = self.registry.spawn(Transform {
            position,
            ..Transform::default()
        });
        self.registry
            .set_component(
                spawner,
                SpawnerComponent {
                    archetype_name: CULTIST.into(),
                    count,
                    spawned_tags: Vec::new(),
                    keep_corpse: false,
                    resolved: true,
                },
            )
            .unwrap();
        spawner
    }

    fn fire(&mut self, spawner: EntityId) {
        spawn_from_spawner_targets(&mut self.registry, &[spawner], &self.context);
    }
}

#[test]
fn a_spawner_that_keeps_firing_into_a_volume_warns_once_a_level() {
    let mut level = Spawners::new(cube(BlockedBodies::NPCS, 0.0));
    let first = level.add(Vec3::ZERO, 2);
    let second = level.add(Vec3::Z * 0.508, 1);
    let log = LogCapture::start();
    for _ in 0..4 {
        level.fire(first);
    }
    log.assert_logged_once(Level::Warn, &warning(CULTIST, "0 0 0"));
    assert_eq!(warnings(&log), 1);

    // Another spawner is another placement to fix.
    for _ in 0..4 {
        level.fire(second);
    }
    log.assert_logged_once(Level::Warn, &warning(CULTIST, "-20 0 0"));
    assert_eq!(warnings(&log), 2);

    // The next load reports it again.
    level.load_level();
    level.fire(first);
    assert_eq!(warnings(&log), 3);
}

#[test]
fn a_spawner_clear_of_what_stops_npcs_is_quiet() {
    for (volumes, at) in [
        (cube(BlockedBodies::NPCS, 0.0), Vec3::Y * 2.0),
        (cube(BlockedBodies::NPCS, 0.0), Vec3::X * 5.0),
        (cube(BlockedBodies::PLAYERS, 0.0), Vec3::ZERO),
        (NpcVolumes::default(), Vec3::ZERO),
    ] {
        let mut level = Spawners::new(volumes);
        let spawner = level.add(at, 1);
        let log = LogCapture::start();
        level.fire(spawner);
        assert_eq!(warnings(&log), 0, "at {at}");
    }
}

#[test]
fn unloading_the_level_drops_its_volumes() {
    let level = Spawners::new(cube(BlockedBodies::NPCS, 0.0));
    assert!(!level.context.npc_volumes().is_empty());
    level.context.clear();
    assert!(level.context.npc_volumes().is_empty());
}

fn warnings(log: &LogCapture) -> usize {
    log.records()
        .iter()
        .filter(|record| record.level == Level::Warn && record.message.starts_with("[Spawn]"))
        .count()
}
