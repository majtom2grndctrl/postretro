// The TextureValidation, Materials and TextureMips stages: early world/mover
// materials and the late fluid/model/sprite tail.
// See: context/lib/build_pipeline.md §Compiler pipeline, §Baked texture mips

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use postretro_level_format::emissive::EmissiveTexture;

use super::{StageId, begin_stage, finish_stage, stage_units};
use crate::emissive_textures::build_emissive_textures;
use crate::materials_toml::MaterialsToml;
use crate::reporter::{Reporter, Timings, UnitKind};
use crate::surface_materials::stats::{
    BOUNCE_SATURATION, BounceMaterials, EmissiveGlow, validate_saturation,
};
use crate::texture_mips::TextureIndex;
use crate::{
    Args, bake_model_textures, bake_sprite_textures, content_root_for_map, map_data,
    resolve_prm_root, resolve_texture_root, texture_mips, texture_validation,
};

pub(super) struct MaterialStageResult {
    pub name_to_key: HashMap<String, [u8; 32]>,
    pub texture_bytes: texture_mips::StageTextureBytes,
    pub bounce_materials: BounceMaterials,
    /// The mod's `materials.toml`, read once at this stage; its strengths
    /// resolve after the fluid tail, when TextureNames is complete.
    materials_toml: MaterialsToml,
    /// Per-name `_e` facts, world names first, fluid-only names appended.
    glow: Vec<EmissiveGlow>,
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
    textures: &TextureIndex,
    prm_root: &Path,
    materials_toml: MaterialsToml,
) -> anyhow::Result<MaterialStageResult> {
    bake_world_materials_at(names, textures, prm_root, materials_toml, BOUNCE_SATURATION)
}

fn bake_world_materials_at(
    names: &[String],
    textures: &TextureIndex,
    prm_root: &Path,
    materials_toml: MaterialsToml,
    saturation: f32,
) -> anyhow::Result<MaterialStageResult> {
    // Validate even an empty material stage before reading any texture.
    validate_saturation(saturation)?;
    let mut texture_bytes = texture_mips::StageTextureBytes::new();
    let texture_mips::MaterialBake {
        keys: name_to_key,
        stats,
        glow,
        units,
    } = texture_mips::bake_materials_into(names, textures, prm_root, &mut texture_bytes, true)?;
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
    textures: &TextureIndex,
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
            textures,
            prm_root,
            &mut materials.texture_bytes,
            false,
        )?;
        materials.name_to_key.extend(fluid.keys);
        materials.glow.extend(fluid.glow);
        units += fluid.units;
    }
    let content_root = content_root_for_map(input);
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
        materials.glow.len() == texture_names.len(),
        "material bakes produced {} glow records for {} texture names",
        materials.glow.len(),
        texture_names.len()
    );
    Ok((
        build_emissive_textures(texture_names, &materials.glow, &materials.materials_toml),
        units,
    ))
}

/// The TextureValidation stage; returns the texture root it validated.
pub(super) fn run_texture_validation(
    args: &Args,
    reporter: &Arc<dyn Reporter>,
    timings: &mut Timings,
) -> anyhow::Result<PathBuf> {
    let stage_start = begin_stage(reporter.as_ref(), StageId::TextureValidation);
    let texture_root = resolve_texture_root(&args.input);
    texture_validation::validate_sibling_color_spaces(&texture_root)?;
    stage_units::whole_stage(
        reporter.as_ref(),
        StageId::TextureValidation,
        UnitKind::Fresh,
    );
    finish_stage(
        timings,
        reporter.as_ref(),
        StageId::TextureValidation,
        stage_start,
        true,
    );
    Ok(texture_root)
}

/// The Materials stage over the world's texture names, with the mod's
/// `materials.toml` read as its sub-line. Returns the `.prm` root beside
/// the material table.
pub(super) fn run_materials(
    args: &Args,
    texture_names: &[String],
    textures: &TextureIndex,
    reporter: &Arc<dyn Reporter>,
    timings: &mut Timings,
) -> anyhow::Result<(PathBuf, MaterialStageResult)> {
    let stage_start = begin_stage(reporter.as_ref(), StageId::Materials);
    let prm_root = resolve_prm_root(&args.input, args.baked_root.as_deref());
    // Read every build, warm or cold: only reflection capture and id 60
    // see its values, and both are computed from them each time.
    let materials_toml_start = Instant::now();
    let materials_toml =
        crate::materials_toml::MaterialsToml::load(&content_root_for_map(&args.input));
    let materials_toml_elapsed = materials_toml_start.elapsed();
    let material_stage = bake_world_materials(texture_names, textures, &prm_root, materials_toml)?;
    // One unit per world texture: a stored sidecar served it, or it baked.
    stage_units::settled(
        reporter.as_ref(),
        StageId::Materials,
        material_stage.units.served,
        material_stage.units.baked,
    );
    finish_stage(
        timings,
        reporter.as_ref(),
        StageId::Materials,
        stage_start,
        true,
    );
    // A sub-row of Materials, not a stage: reading and parsing the mod's
    // `materials.toml`, uncached, on every build.
    timings.sub_row(
        StageId::Materials.label(),
        "materials.toml",
        materials_toml_elapsed,
    );
    Ok((prm_root, material_stage))
}

/// What the TextureMips stage reads: the complete texture names, fluid-only
/// names included, and the material table the Materials stage left.
pub(super) struct TextureMipsInputs<'a> {
    pub(super) args: &'a Args,
    pub(super) texture_names: &'a [String],
    pub(super) map_entities: &'a [map_data::MapEntityRecord],
    pub(super) texture_root: &'a Path,
    pub(super) textures: &'a TextureIndex,
    pub(super) prm_root: &'a Path,
    pub(super) material_stage: MaterialStageResult,
    pub(super) reporter: &'a Arc<dyn Reporter>,
    pub(super) timings: &'a mut Timings,
}

/// What the TextureMips stage hands on.
pub(super) struct TextureTail {
    /// The Emissive section's textures.
    pub(super) emissive_textures: Vec<EmissiveTexture>,
    /// Whether each texture name has an `_e` map.
    pub(super) has_emissive_map: Vec<bool>,
    /// The texture cache keys, by name.
    pub(super) name_to_key: HashMap<String, [u8; 32]>,
}

/// The TextureMips stage: the fluid, model and sprite tail.
pub(super) fn run_texture_mips(inputs: TextureMipsInputs<'_>) -> anyhow::Result<TextureTail> {
    let TextureMipsInputs {
        args,
        texture_names,
        map_entities,
        texture_root,
        textures,
        prm_root,
        mut material_stage,
        reporter,
        timings,
    } = inputs;
    let stage_start = begin_stage(reporter.as_ref(), StageId::TextureMips);
    let (emissive_textures, texture_tail_units) = bake_remaining_textures(
        &args.input,
        texture_names,
        map_entities,
        texture_root,
        textures,
        prm_root,
        &mut material_stage,
    )?;
    let has_emissive_map = material_stage.has_emissive_maps();
    let name_to_key = material_stage.name_to_key;
    // One unit per fluid-only texture, model texture and sprite collection.
    stage_units::settled(
        reporter.as_ref(),
        StageId::TextureMips,
        texture_tail_units.served,
        texture_tail_units.baked,
    );
    finish_stage(
        timings,
        reporter.as_ref(),
        StageId::TextureMips,
        stage_start,
        true,
    );
    Ok(TextureTail {
        emissive_textures,
        has_emissive_map,
        name_to_key,
    })
}

#[cfg(test)]
#[path = "texture_stage_tests.rs"]
mod tests;
