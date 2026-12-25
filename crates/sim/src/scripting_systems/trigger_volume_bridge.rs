//! Level-load bridge for trigger-volume AABBs, authored identity, and event names.
//! See: context/lib/build_pipeline.md §Entity resolution

use std::{cmp::Ordering, collections::HashMap};

use glam::{Quat, Vec3};
use postretro_entities::{
    EntityId, EntityRegistry, Transform, TriggerActivation, TriggerCommand, TriggerFireMode,
    TriggerTargetScope, TriggerVolumeComponent,
};
use postretro_level_format::trigger_volumes::{TargetScope, TriggerVolumeRecord};

pub struct TriggerVolumeBridge {
    aabbs: HashMap<EntityId, (Vec3, Vec3)>,
    /// Source-record order is unique within one PRL and survives registry slot
    /// recycling across unload/reinstall.
    authored_order: HashMap<EntityId, usize>,
    #[cfg(any(test, feature = "dev-tools", feature = "test-support"))]
    names: HashMap<EntityId, String>,
}

impl TriggerVolumeBridge {
    pub fn new() -> Self {
        Self {
            aabbs: HashMap::new(),
            authored_order: HashMap::new(),
            #[cfg(any(test, feature = "dev-tools", feature = "test-support"))]
            names: HashMap::new(),
        }
    }
    pub fn clear(&mut self) {
        self.aabbs.clear();
        self.authored_order.clear();
        #[cfg(any(test, feature = "dev-tools", feature = "test-support"))]
        self.names.clear();
    }
    pub fn aabb(&self, id: EntityId) -> Option<(Vec3, Vec3)> {
        self.aabbs.get(&id).copied()
    }
    /// The entity of the record at a position in the level's trigger table.
    pub fn entity_for_map_index(&self, map_index: usize) -> Option<EntityId> {
        self.authored_order
            .iter()
            .find_map(|(&entity, &order)| (order == map_index).then_some(entity))
    }
    pub fn authored_order(&self, id: EntityId) -> Option<usize> {
        self.authored_order.get(&id).copied()
    }
    /// Authored volumes follow source-record order across reinstall. Triggers
    /// without authored identity follow registry identity directly.
    pub fn stable_order(&self, a: EntityId, b: EntityId) -> Ordering {
        match (self.authored_order(a), self.authored_order(b)) {
            (Some(a), Some(b)) => a.cmp(&b),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => a.cmp(&b),
        }
    }
    #[cfg(any(test, feature = "dev-tools", feature = "test-support"))]
    pub fn name(&self, id: EntityId) -> Option<&str> {
        self.names.get(&id).map(String::as_str)
    }
    pub fn populate_from_level(
        &mut self,
        registry: &mut EntityRegistry,
        records: &[TriggerVolumeRecord],
    ) {
        self.clear();
        for (authored_order, record) in records.iter().enumerate() {
            let min = Vec3::from(record.aabb_min);
            let max = Vec3::from(record.aabb_max);
            let Some(id) = registry.try_spawn(
                Transform {
                    position: (min + max) * 0.5,
                    rotation: Quat::IDENTITY,
                    scale: Vec3::ONE,
                },
                &record.tags,
            ) else {
                log::warn!(
                    "[TriggerVolumeBridge] entity registry exhausted; dropping trigger `{}`",
                    record.name
                );
                break;
            };
            let activation = match record.activation {
                0 => TriggerActivation::Touch,
                1 => TriggerActivation::Use,
                _ => unreachable!("format validates activation"),
            };
            let command = match record.command {
                0 => TriggerCommand::Start,
                1 => TriggerCommand::Stop,
                2 => TriggerCommand::Reverse,
                3 => TriggerCommand::GoToPathNode(record.command_arg.clone()),
                4 => TriggerCommand::Fire,
                _ => unreachable!("format validates command"),
            };
            let fire_mode = match record.fire_mode {
                0 => TriggerFireMode::Once,
                1 => TriggerFireMode::Multiple,
                _ => unreachable!("format validates fire mode"),
            };
            let mut component = TriggerVolumeComponent::new(
                activation,
                record.target_tag.clone(),
                record.on_fire.clone(),
                record.on_exit.clone(),
                command,
                fire_mode,
                record.rearm_ms,
                record.enabled_on_spawn,
            );
            component.target_scope = match record.target_scope {
                TargetScope::Map => TriggerTargetScope::Map,
                TargetScope::Group => TriggerTargetScope::Group,
            };
            let _ = registry.set_component(id, component);
            self.aabbs.insert(id, (min, max));
            self.authored_order.insert(id, authored_order);
            #[cfg(any(test, feature = "dev-tools", feature = "test-support"))]
            self.names.insert(id, record.name.clone());
        }
    }
    #[cfg(test)]
    pub(crate) fn count(&self) -> usize {
        self.aabbs.len()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn insert_for_test(&mut self, id: EntityId, min: Vec3, max: Vec3) {
        self.aabbs.insert(id, (min, max));
    }
}

impl Default for TriggerVolumeBridge {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn level_records_preserve_trigger_event_names_and_commands_on_components() {
        let record = TriggerVolumeRecord {
            name: "lift_plate".into(),
            tags: vec!["lift".into()],
            aabb_min: [-1.0, 0.0, -1.0],
            aabb_max: [1.0, 2.0, 1.0],
            activation: 0,
            target_tag: "lift".into(),
            command: 0,
            command_arg: String::new(),
            fire_mode: 0,
            rearm_ms: 0.0,
            enabled_on_spawn: true,
            on_fire: "open_lift".into(),
            on_exit: "close_lift".into(),
            target_scope: Default::default(),
        };
        let mut registry = EntityRegistry::new();
        let mut bridge = TriggerVolumeBridge::new();

        let mut fire = record.clone();
        fire.command = 4;
        bridge.populate_from_level(&mut registry, &[record, fire]);

        assert_eq!(bridge.count(), 2);
        let commands: Vec<TriggerCommand> = registry
            .iter_with_kind(postretro_entities::ComponentKind::TriggerVolume)
            .map(|(id, _)| {
                registry
                    .get_component::<TriggerVolumeComponent>(id)
                    .unwrap()
                    .command
                    .clone()
            })
            .collect();
        assert_eq!(commands, [TriggerCommand::Start, TriggerCommand::Fire]);
        let id = *bridge
            .authored_order
            .iter()
            .find(|(_, order)| **order == 0)
            .expect("trigger entity spawned")
            .0;
        let component = registry
            .get_component::<TriggerVolumeComponent>(id)
            .expect("trigger component attached");
        assert_eq!(component.on_fire, "open_lift");
        assert_eq!(component.on_exit, "close_lift");
        assert_eq!(bridge.name(id), Some("lift_plate"));
        assert_eq!(bridge.authored_order(id), Some(0));
    }
}
