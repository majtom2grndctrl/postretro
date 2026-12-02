// Early world/mover materials and the late fluid/model/sprite tail.
// See: context/lib/build_pipeline.md §Compiler pipeline, §Baked texture mips

use super::*;
use crate::emissive_textures::build_emissive_textures;
use crate::materials_toml::MaterialsToml;
use crate::surface_materials::stats::{
    BOUNCE_SATURATION, BounceMaterials, EmissiveGlow, validate_saturation,
};
use postretro_level_format::emissive::EmissiveTexture;
use std::path::Path;

pub(super) struct MaterialStageResult {
    pub name_to_key: HashMap<String, [u8; 32]>,
    pub texture_bytes: texture_mips::StageTextureBytes,
    pub bounce_materials: BounceMaterials,
    /// The mod's `materials.toml`, read once at this stage; its strengths
    /// resolve after the fluid tail, when TextureNames is complete.
    materials_toml: MaterialsToml,
    /// Per-name `_e` facts, world names first, fluid-only names appended.
    glow: Vec<EmissiveGlow>,
    /// Per-name qualified bundle that resolved, aligned with `glow`: the
    /// name its `materials.toml` entry is read by.
    bundles: Vec<Option<String>>,
    world_name_count: usize,
    /// The world material bake's per-texture units: the Materials stage's.
    pub units: texture_mips::TextureUnits,
}

impl MaterialStageResult {
    /// Whether each TextureNames entry has an `_e` map, fluid-only names
    /// included once the fluid tail has baked.
    pub(super) fn has_emissive_maps(&self) -> Vec<bool> {
        self.glow.iter().map(|glow| glow.has_emissive).collect()
    }
}

pub(super) fn bake_world_materials(
    names: &[String],
    texture_root: &Path,
    prm_root: &Path,
    materials_toml: MaterialsToml,
) -> anyhow::Result<MaterialStageResult> {
    bake_world_materials_at(
        names,
        texture_root,
        prm_root,
        materials_toml,
        BOUNCE_SATURATION,
    )
}

fn bake_world_materials_at(
    names: &[String],
    texture_root: &Path,
    prm_root: &Path,
    materials_toml: MaterialsToml,
    saturation: f32,
) -> anyhow::Result<MaterialStageResult> {
    // Validate even an empty material stage before walking the texture root.
    validate_saturation(saturation)?;
    let mut texture_bytes = texture_mips::StageTextureBytes::new();
    let texture_mips::MaterialBake {
        keys: name_to_key,
        stats,
        glow,
        bundles,
        units,
    } = texture_mips::bake_materials_into(names, texture_root, prm_root, &mut texture_bytes, true)?;
    // SH hits index the table by texture index, so one record per name is the contract.
    anyhow::ensure!(
        stats.len() == names.len(),
        "material stage produced {} stats for {} texture names",
        stats.len(),
        names.len()
    );
    Ok(MaterialStageResult {
        name_to_key,
        texture_bytes,
        bounce_materials: BounceMaterials::new(stats, saturation)?,
        materials_toml,
        glow,
        bundles,
        world_name_count: names.len(),
        units,
    })
}

/// Bake the fluid, model and sprite tail, then resolve every TextureNames
/// entry's glow strength and colour for the Emissive section. Also hands
/// back the tail's per-texture units: the TextureMips stage's.
pub(super) fn bake_remaining_textures(
    input: &Path,
    texture_names: &[String],
    map_entities: &[map_data::MapEntityRecord],
    texture_root: &Path,
    prm_root: &Path,
    materials: &mut MaterialStageResult,
) -> anyhow::Result<(Vec<EmissiveTexture>, texture_mips::TextureUnits)> {
    let mut units = texture_mips::TextureUnits::default();
    // Fluid names append after every world/mover name, so existing indices and
    // first-name byte-report ownership survive the split.
    debug_assert!(
        texture_names.len() >= materials.world_name_count,
        "texture names may only grow between the material stage and the fluid tail"
    );
    let fluid_names = &texture_names[materials.world_name_count..];
    if !fluid_names.is_empty() {
        let fluid = texture_mips::bake_materials_into(
            fluid_names,
            texture_root,
            prm_root,
            &mut materials.texture_bytes,
            false,
        )?;
        materials.name_to_key.extend(fluid.keys);
        materials.glow.extend(fluid.glow);
        materials.bundles.extend(fluid.bundles);
        units += fluid.units;
    }
    let content_root = resolve_content_root(input);
    units += bake_model_textures(
        map_entities,
        &content_root,
        prm_root,
        &mut materials.texture_bytes,
    );
    units += bake_sprite_textures(
        map_entities,
        texture_root,
        prm_root,
        &mut materials.texture_bytes,
    );
    // Flush once, after world, fluid, model and sprite bundles are all charged:
    // the report describes the level's whole texture cost, deduplicated.
    texture_mips::log_texture_byte_summary(materials.texture_bytes.summary());
    anyhow::ensure!(
        materials.glow.len() == texture_names.len()
            && materials.bundles.len() == texture_names.len(),
        "material bakes produced {} glow records and {} bundle names for {} texture names",
        materials.glow.len(),
        materials.bundles.len(),
        texture_names.len()
    );
    Ok((
        build_emissive_textures(
            texture_names,
            &materials.glow,
            &materials.bundles,
            &materials.materials_toml,
        ),
        units,
    ))
}

#[cfg(test)]
#[path = "texture_stage_tests.rs"]
mod tests;
