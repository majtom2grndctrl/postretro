//! What a level's first drawn frame promotes its baked lights by, as far as the
//! level alone tells it: all it spawns that they could shadow, and its animated
//! ones. Known at prep, so the light of a level held beside a running one is
//! chosen ahead of the frame that enters it.
//! See: context/lib/rendering_pipeline.md §4 (Cluster SH residency, Held compose)

use glam::Mat4;
use postretro_level_loader::LevelWorld;
use postretro_render_data::cone_frustum::Aabb;

use super::model_prediction::ModelPredictionInputs;
use super::products::PreparedModels;
use crate::runtime_movers::SpawnStateMovers;
use crate::scripting::builtins::data_archetype::placed_archetype;
use crate::scripting::builtins::{
    PROP_MESH_CLASSNAME, client_suppresses_placement, prop_mesh_model,
};
use crate::scripting::map_entity::MapEntity;
use crate::scripting_systems::light_bridge::AuthoredAnimatedLights;

#[derive(Debug, Default)]
pub(crate) struct FirstLight {
    /// World bounds of every mover where it spawns.
    pub(crate) movers: Vec<Aabb>,
    /// Each map entity that places a model, by its ordinal, and the model's
    /// world bounds.
    pub(crate) placed: Vec<(u32, Aabb)>,
    pub(crate) animated: AuthoredAnimatedLights,
}

impl FirstLight {
    pub(super) fn of_level(
        world: &LevelWorld,
        movers: &SpawnStateMovers,
        inputs: &ModelPredictionInputs,
        models: &PreparedModels,
    ) -> Self {
        Self {
            movers: crate::runtime_movers::bounds_at_spawn(&world.kinematic_geometry, movers),
            placed: placed_model_bounds(world, inputs, models),
            animated: AuthoredAnimatedLights::of_level(world),
        }
    }
}

/// The world bounds of each model a map entity stands in the level as it
/// spawns, by the spawn's own rules. Player starts and spawners stand none, and
/// a model that failed to load draws nothing.
fn placed_model_bounds(
    world: &LevelWorld,
    inputs: &ModelPredictionInputs,
    models: &PreparedModels,
) -> Vec<(u32, Aabb)> {
    let descriptors = inputs.descriptors.as_slice();
    let bounds = |entity: MapEntity| {
        // A client's copy of what the host replicates comes from the host.
        let stands_none = crate::startup::lifecycle::is_region_companion(&entity.classname)
            || (inputs.connected_client && client_suppresses_placement(&entity, descriptors));
        if stands_none {
            return None;
        }
        let built_in = inputs.builtin_classnames.contains(&entity.classname);
        let model = match built_in {
            true if entity.classname == PROP_MESH_CLASSNAME => prop_mesh_model(&entity)?,
            true => return None,
            false => &placed_archetype(descriptors, &entity)?.mesh.as_ref()?.model,
        };
        // A body raised to its capsule's centre draws its model back at its
        // feet: at the placement either way.
        let stands = Mat4::from_rotation_translation(entity.model_rotation_quat(), entity.origin);
        Some(models.bounds(model)?.transformed(&stands))
    };
    let entities = world.map_entities.iter().cloned().map(MapEntity::from);
    let placed = (0..).zip(entities);
    placed
        .filter_map(|(ordinal, entity)| Some((ordinal, bounds(entity)?)))
        .collect()
}
