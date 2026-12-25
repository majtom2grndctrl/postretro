//! The models a level's own placements name.

use std::collections::HashSet;

use super::LoadAssets;
use super::materials::{MATERIAL_UNIFORM_BYTES, MaterialPrices};
use crate::ghost_links::GHOST_LINK_CLASSNAME;
use crate::map_entity::{MapEntityRecord, MapEntitySection};
use crate::seams::SEAM_CLASSNAME;

/// One skinned vertex on the GPU. Rigid models use the same format.
pub const MODEL_VERTEX_BYTES: u64 = 32;
const INDEX_BYTES: u64 = 4;

/// The one placement whose model the map itself names.
const PROP_MESH_CLASSNAME: &str = "prop_mesh";

/// Engine placements that load no model. Every other classname is a script's
/// descriptor, or takes one: a player start its pawn and weapons, a spawner its
/// enemy, a trap its projectile. A classname missing here only marks a price a
/// lower bound.
const MODEL_FREE_CLASSNAMES: [&str; 5] = [
    "billboard_emitter",
    "ai_attack_pool",
    "trigger_teleport",
    GHOST_LINK_CLASSNAME,
    SEAM_CLASSNAME,
];

/// What one loaded model uploads.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModelLoad {
    pub vertices: u64,
    pub indices: u64,
    /// Each distinct bundle, uploaded once for the model. All zero for a
    /// material with none.
    pub material_keys: Vec<[u8; 32]>,
    /// Distinct pairs of bundle and glow strength.
    pub materials: u64,
}

pub(super) struct ModelPrice {
    pub(super) bytes: u64,
    pub(super) lower_bound: bool,
}

pub(super) fn price(
    entities: Option<&MapEntitySection>,
    materials: &mut MaterialPrices,
    assets: &mut dyn LoadAssets,
) -> ModelPrice {
    let entries = entities
        .map(|section| section.entries.as_slice())
        .unwrap_or_default();
    let mut price = ModelPrice {
        bytes: 0,
        lower_bound: entries.iter().any(|entity| {
            entity.classname != PROP_MESH_CLASSNAME
                && !MODEL_FREE_CLASSNAMES.contains(&entity.classname.as_str())
        }),
    };
    let mut seen = HashSet::new();
    for handle in entries.iter().filter_map(placed_model) {
        if !seen.insert(handle) {
            continue;
        }
        match assets.model(handle) {
            Some(model) => price.bytes += model_bytes(&model, materials, assets),
            None => price.lower_bound = true,
        }
    }
    price
}

/// A `prop_mesh` placement's model: the last `model` key wins, as in the
/// runtime's key-value table.
fn placed_model(entity: &MapEntityRecord) -> Option<&str> {
    if entity.classname != PROP_MESH_CLASSNAME {
        return None;
    }
    entity
        .key_values
        .iter()
        .rev()
        .find_map(|(key, value)| (key == "model").then_some(value.as_str()))
        .filter(|model| !model.trim().is_empty())
}

fn model_bytes(
    model: &ModelLoad,
    materials: &mut MaterialPrices,
    assets: &mut dyn LoadAssets,
) -> u64 {
    let textures: u64 = model
        .material_keys
        .iter()
        .map(|key| materials.bundle_bytes(key, assets))
        .sum();
    model.vertices * MODEL_VERTEX_BYTES
        + model.indices * INDEX_BYTES
        + textures
        + model.materials * MATERIAL_UNIFORM_BYTES
}
