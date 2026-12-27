//! The models a level loads: those its own placements name, or a list its loader
//! knows in full.

use std::collections::HashSet;

use super::LoadAssets;
use super::materials::{MATERIAL_UNIFORM_BYTES, MaterialPrices};
use crate::ghost_links::GHOST_LINK_CLASSNAME;
use crate::map_entity::MapEntityRecord;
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

/// The models to price, each once however often it is named.
#[derive(Debug, Clone, Copy)]
pub enum LevelModels<'a> {
    /// Those these placements name themselves. The price is a lower bound with
    /// any placement whose descriptor may name another.
    Placed(&'a [MapEntityRecord]),
    /// Every model the level loads, by handle.
    All(&'a [String]),
}

impl Default for LevelModels<'_> {
    fn default() -> Self {
        Self::Placed(&[])
    }
}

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
    models: LevelModels<'_>,
    materials: &mut MaterialPrices,
    assets: &mut dyn LoadAssets,
) -> ModelPrice {
    let (handles, lower_bound): (HashSet<&str>, bool) = match models {
        LevelModels::Placed(entities) => (
            entities.iter().filter_map(placed_model).collect(),
            entities.iter().any(may_name_a_model),
        ),
        LevelModels::All(handles) => (handles.iter().map(String::as_str).collect(), false),
    };
    let mut price = ModelPrice {
        bytes: 0,
        lower_bound,
    };
    for handle in handles {
        match assets.model(handle) {
            Some(model) => {
                let bytes = model_bytes(&model, materials, assets);
                price.bytes = price.bytes.saturating_add(bytes);
            }
            None => price.lower_bound = true,
        }
    }
    price
}

/// Whether a script's descriptor may name a model for `entity`.
fn may_name_a_model(entity: &MapEntityRecord) -> bool {
    entity.classname != PROP_MESH_CLASSNAME
        && !MODEL_FREE_CLASSNAMES.contains(&entity.classname.as_str())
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
    let textures = model
        .material_keys
        .iter()
        .map(|key| materials.bundle_bytes(key, assets));
    [
        model.vertices.saturating_mul(MODEL_VERTEX_BYTES),
        model.indices.saturating_mul(INDEX_BYTES),
        model.materials.saturating_mul(MATERIAL_UNIFORM_BYTES),
    ]
    .into_iter()
    .chain(textures)
    .fold(0, u64::saturating_add)
}
