//! Install-time resolution of map spawners against the level's descriptors.
//! See: context/lib/boot_sequence.md §3

use super::*;

/// Test-observable outcome of validating map-authored spawners after classname
/// dispatch. Bad authoring never aborts a level install; it leaves the spawner
/// unresolved, so the fixed-tick executor will skip it.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SpawnerInstallDiagnostics {
    pub(crate) missing_archetype: usize,
    pub(crate) non_ai_archetype: usize,
}

impl SpawnerInstallDiagnostics {
    pub(crate) fn invalid_total(self) -> usize {
        self.missing_archetype + self.non_ai_archetype
    }
}

/// Every map spawner's resolution against this level's descriptor registry, one
/// spawner at a time, and the spawn cache it fills.
#[derive(Default)]
pub(crate) struct SpawnerResolution {
    diagnostics: SpawnerInstallDiagnostics,
    /// AI descriptors alone, keyed by canonical name.
    resolved: std::collections::HashMap<
        String,
        postretro_scripting_core::data_descriptors::EntityTypeDescriptor,
    >,
}

impl SpawnerResolution {
    pub(crate) fn resolve(
        &mut self,
        registry: &mut postretro_entities::EntityRegistry,
        descriptors: &[postretro_scripting_core::data_descriptors::EntityTypeDescriptor],
        id: postretro_entities::EntityId,
    ) {
        use postretro_entities::components::spawner::SpawnerComponent;

        let Ok(mut spawner) = registry.get_component::<SpawnerComponent>(id).cloned() else {
            return;
        };
        spawner.resolved = match crate::scripting::builtins::data_archetype::find_descriptor(
            descriptors,
            &spawner.archetype_name,
        ) {
            None => {
                self.diagnostics.missing_archetype += 1;
                // Empty archetype_name already warned (absent/empty key) when the
                // spawner was parsed; don't repeat it as a confusing empty-name
                // "unknown archetype" here.
                if !spawner.archetype_name.is_empty() {
                    log::warn!(
                        "[Loader] entity_spawner {id}: unknown archetype `{}`; it will spawn nothing",
                        spawner.archetype_name
                    );
                }
                false
            }
            Some(descriptor) if !descriptor_materializes_ai_enemy(descriptor) => {
                self.diagnostics.non_ai_archetype += 1;
                log::warn!(
                    "[Loader] entity_spawner {id}: archetype `{}` is not an AI enemy; it will spawn nothing",
                    spawner.archetype_name
                );
                false
            }
            Some(descriptor) => {
                self.resolved
                    .insert(spawner.archetype_name.clone(), descriptor.clone());
                true
            }
        };
        let _ = registry.set_component(id, spawner);
    }

    /// Replace the session's fixed-tick spawn cache with what resolved. It
    /// carries the nav bake that later runtime spawns must use for their agent
    /// capsule, and the unfiltered table, since spawned equipment names weapon
    /// archetypes the AI cache never holds.
    pub(crate) fn finish(
        self,
        descriptors: &[postretro_scripting_core::data_descriptors::EntityTypeDescriptor],
        agent_params: Option<postretro_foundation::NavAgentParams>,
        spawn_context: &crate::spawner::SpawnContext,
    ) -> SpawnerInstallDiagnostics {
        spawn_context.replace_level_data(self.resolved, agent_params, descriptors);
        self.diagnostics
    }
}

pub(crate) fn map_spawners(
    registry: &postretro_entities::EntityRegistry,
) -> Vec<postretro_entities::EntityId> {
    registry
        .iter_with_kind(postretro_entities::ComponentKind::Spawner)
        .map(|(id, _)| id)
        .collect()
}

/// The spawner stage in one call.
#[cfg(test)]
pub(crate) fn resolve_spawners_for_level(
    registry: &mut postretro_entities::EntityRegistry,
    descriptors: &[postretro_scripting_core::data_descriptors::EntityTypeDescriptor],
    agent_params: Option<postretro_foundation::NavAgentParams>,
    spawn_context: &crate::spawner::SpawnContext,
) -> SpawnerInstallDiagnostics {
    let mut resolution = SpawnerResolution::default();
    for id in map_spawners(registry) {
        resolution.resolve(registry, descriptors, id);
    }
    resolution.finish(descriptors, agent_params, spawn_context)
}

/// Collect renderable mesh handles referenced by successfully resolved map
/// spawners. Spawner-only archetypes do not materialize a `MeshComponent` until
/// a reaction fires, so the normal registry sweep cannot discover their models.
/// Keep this tied to the resolved component rather than every descriptor: only
/// archetypes this map can actually spawn consume the level's upload budget.
pub(crate) fn resolved_spawner_mesh_models(
    registry: &postretro_entities::EntityRegistry,
    descriptors: &[postretro_scripting_core::data_descriptors::EntityTypeDescriptor],
) -> Vec<String> {
    use postretro_entities::components::spawner::SpawnerComponent;

    let mut seen = std::collections::HashSet::new();
    let mut models = Vec::new();
    for (id, _) in registry.iter_with_kind(postretro_entities::ComponentKind::Spawner) {
        let Ok(spawner) = registry.get_component::<SpawnerComponent>(id) else {
            continue;
        };
        if !spawner.resolved {
            continue;
        }
        let Some(descriptor) = crate::scripting::builtins::data_archetype::find_descriptor(
            descriptors,
            &spawner.archetype_name,
        ) else {
            continue;
        };
        for model in crate::scripting::builtins::descriptor_mesh_models(descriptor) {
            if seen.insert(model) {
                models.push(model.to_string());
            }
        }
    }
    models
}
