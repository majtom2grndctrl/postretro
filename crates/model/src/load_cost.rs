//! What a loaded model uploads, for pricing a level that places it.

use postretro_level_format::level_load_cost::ModelLoad;
use postretro_level_format::prm_key::parse_blake3_key;

use crate::gltf_loader::LoadedModel;

/// `model`'s mesh, and its materials as the renderer shares them: one bundle
/// for each distinct key, one uniform for each distinct key and glow strength.
pub fn model_load(model: &LoadedModel) -> ModelLoad {
    let mut keys: Vec<&str> = Vec::new();
    let mut materials: Vec<(&str, u32)> = Vec::new();
    for submesh in &model.submeshes {
        let key = submesh.material_key.as_str();
        if !keys.contains(&key) {
            keys.push(key);
        }
        let material = (key, submesh.emissive_strength.to_bits());
        if !materials.contains(&material) {
            materials.push(material);
        }
    }
    ModelLoad {
        vertices: model.mesh.vertices.len() as u64,
        indices: model.mesh.indices.len() as u64,
        material_keys: keys.into_iter().map(parse_blake3_key).collect(),
        materials: materials.len() as u64,
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::gltf_loader::{Submesh, load_model};

    #[test]
    fn a_models_shared_bundles_and_materials_count_once() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/multi_primitive/multi_primitive.gltf");
        let mut model = load_model(&path).unwrap();
        let submesh = |digit: &str, emissive_strength| Submesh {
            material_key: digit.repeat(64),
            emissive_strength,
            indices: 0..3,
        };
        model.submeshes = vec![
            submesh("1", 0.0),
            submesh("2", 0.0),
            submesh("1", 0.0),
            submesh("1", 2.0),
        ];
        assert_eq!(
            model_load(&model),
            ModelLoad {
                vertices: model.mesh.vertices.len() as u64,
                indices: model.mesh.indices.len() as u64,
                material_keys: vec![[0x11; 32], [0x22; 32]],
                materials: 3,
            }
        );
    }
}
