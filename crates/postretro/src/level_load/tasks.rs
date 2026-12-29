//! The prep tasks' bodies: pure functions over hand-outs, the assembled
//! level and the dispatch inputs. Every level-data check here is the same
//! function the main-thread oracle install calls.
//! See: context/plans/done/level-load-pipeline/index.md (The commit cannot fail on level data)

use std::path::Path;

use postretro_level_format::emissive::EmissiveSection;
use postretro_level_format::lightmap_pool::PerPool;
use postretro_level_format::surface_class::{SurfaceClass, SurfaceClassSection};
use postretro_level_loader::{
    CompleteHandOuts, GeometryHandOut, GpuLightingPayloads, LevelWorld, ShManifestMetadata,
    ShStreamingMode, SpatialHandOut, assemble,
};
use postretro_render_cpu::device_limits::DeviceLimits;
use postretro_render_cpu::fluid_surface::prepared::{
    PreparedFluidSurfaces, prepare_fluid_surfaces,
};
use postretro_render_cpu::lightmap_family::{LightmapFamilyPlan, plan_lightmap_family};
use postretro_render_cpu::sh_residency::{ShResidencyPlan, plan_sh_residency_parts};
use postretro_render_cpu::sh_volume::{animated_light_count, sh_sampler_lattice, usable_sh_volume};
use postretro_render_cpu::texture_prep::{PreparedWorldTextures, prepare_world_textures};
use postretro_render_cpu::uv_normalize::{diffuse_dims, normalize_world_uvs_with_dims};
use postretro_render_data::material::{Material, TextureMaterial};

use postretro_audio::DecodedLevelSounds;
use postretro_level_format::map_entity::MapEntityRecord;

use super::collision::LevelCollision;
use super::model_prediction::{ModelPredictionInputs, predict_level_models};
use crate::render::{LevelInstallError, level_world_to_geometry, lightmap_family_inputs};
use crate::session::level_streaming::{
    StreamingLevelData, StreamingLevelParts, decode_streaming_level_data,
};

/// Texture prep's product: the CPU pass, the material table, and the dims UV
/// normalize and the fluid pack read.
#[derive(Debug)]
pub(super) struct TexturePrep {
    /// The CPU pass; `None` once handed to the load's set builder.
    pub(super) textures: Option<PreparedWorldTextures>,
    pub(super) materials: Vec<TextureMaterial>,
    pub(super) dims: Vec<(u32, u32)>,
}

/// Hand-out 2 alone: read, parse and plan every world sidecar, then the dims
/// the GPU pass will bind and each name's material. Never fails: an unusable
/// sidecar degrades to a placeholder with a warning, as the oracle's does.
pub(super) fn prep_textures(geometry: &GeometryHandOut, prm_cache_root: &Path) -> TexturePrep {
    let materials = level_texture_materials(
        &geometry.texture_names,
        &geometry.emissive,
        &geometry.surface_classes,
    );
    let textures = prepare_world_textures(
        &geometry.texture_names,
        &geometry.texture_cache_keys,
        prm_cache_root,
        &materials,
    );
    let dims = diffuse_dims(&textures);
    TexturePrep {
        materials,
        textures: Some(textures),
        dims,
    }
}

/// Each world texture's material, derived from its name, with its baked glow
/// strength from the level's Emissive section (id 60) and whether its
/// SurfaceClass record (id 64) blends it. The loader checked that both hold
/// one record per name. An unknown prefix warns once and takes
/// the default. The oracle install's renderer stage and prep both build the
/// table here.
pub(crate) fn level_texture_materials(
    texture_names: &[String],
    emissive: &EmissiveSection,
    surface_classes: &SurfaceClassSection,
) -> Vec<TextureMaterial> {
    let mut warned = std::collections::HashSet::new();
    texture_names
        .iter()
        .enumerate()
        .map(|(index, name)| {
            let warned_count = warned.len();
            let material = postretro_render_data::material::derive_material(name, &mut warned);
            let prefix = postretro_render_data::material::parse_prefix(name);
            if material == Material::Default && !prefix.is_empty() && warned.len() > warned_count {
                log::warn!(
                    "[Material] Unknown prefix '{prefix}' in texture '{name}' — using default material",
                );
            }
            let class = surface_classes.texture(index).class();
            TextureMaterial {
                material,
                emissive_strength: emissive.texture_strength(index),
                cutout: class == SurfaceClass::Cutout,
                translucent: class == SurfaceClass::Translucent,
            }
        })
        .collect()
}

/// Hand-outs 1 and 3: the streamed-SH residency plan, from the manifest
/// metadata (no cluster topology) and the cells' bounds. Reads no id-49
/// member, so the unchecked members before the verdict never reach it. The
/// same plan the oracle's `install_level_geometry` builds first.
pub(super) fn plan_streamed_sh(
    metadata: &ShManifestMetadata,
    spatial: &SpatialHandOut,
) -> Result<ShResidencyPlan, String> {
    plan_sh_residency_parts(
        metadata.content_tag(),
        metadata.cluster_directory(),
        metadata.base(),
        metadata.sources(),
        &spatial.cells,
        spatial.cell_residency_set.as_ref().map(|set| set.max_lead),
    )
    .map_err(|error| LevelInstallError::StreamedSh(error).to_string())
}

/// Hand-outs 2 and 3: the release indirect draws' index-range check, the one
/// the oracle install runs before any mutation. Bounds-checked, so it holds
/// on hand-outs the parse may yet reject.
pub(super) fn check_geometry_ranges(
    geometry: &GeometryHandOut,
    spatial: &SpatialHandOut,
) -> Result<(), String> {
    crate::render::validate_level_geometry_ranges(&spatial.bvh.leaves, geometry.indices.len())
        .map_err(|error| error.to_string())
}

/// The accepted parse's hand-outs as one level, its world and mover UVs
/// normalized by the bound diffuse dims: the vertices the upload uploads.
pub(super) fn assemble_level(hand_outs: CompleteHandOuts, dims: &[(u32, u32)]) -> LevelWorld {
    let mut world = assemble(hand_outs);
    normalize_world_uvs_with_dims(&mut world, dims);
    world
}

/// The collision the commit installs; the oracle builds it with the same call
/// before any install mutation.
pub(super) fn build_collision(world: &LevelWorld) -> Result<LevelCollision, String> {
    LevelCollision::from_level(world).map_err(|error| format!("static collision: {error}"))
}

/// The streaming sessions' level-data checks, on the completed parse's
/// manifest (its cluster topology installed).
pub(super) fn decode_streaming(
    world: &LevelWorld,
    sh_streaming_mode: &Result<ShStreamingMode, String>,
) -> Result<StreamingLevelData, String> {
    decode_streaming_level_data(StreamingLevelParts::of(world), || {
        sh_streaming_mode.clone().map_err(anyhow::Error::msg)
    })
    .map_err(|error| format!("{error:#}"))
}

/// The SH volume's animated descriptor count and sampler lattice, as the
/// renderer binds them on these limits.
fn sh_volume_view(
    world: &LevelWorld,
    limits: &DeviceLimits,
) -> (
    u32,
    Option<postretro_render_cpu::fluid_surface::FluidGridLattice>,
) {
    let usable = usable_sh_volume(world.sh_volume(), limits);
    let streamed = world.sh_stream_manifest().map(|manifest| manifest.base());
    let count = animated_light_count(
        usable,
        streamed.map(|base| base.animation_descriptors.as_slice()),
    );
    let lattice = sh_sampler_lattice(
        streamed.map(|base| (base.grid_origin, base.cell_size)),
        usable.map(|section| (section.grid_origin, section.cell_size)),
    );
    (count, lattice)
}

/// The lightmap family's CPU plan: the static pool and the animated atlas,
/// from the same inputs the oracle install plans from. A streamed pool's
/// first generation is `first_generation` where that names one, else what
/// `window`, a bound short of the whole map's, sizes.
pub(super) fn plan_lightmap(
    world: &LevelWorld,
    payloads: &GpuLightingPayloads,
    limits: &DeviceLimits,
    first_generation: PerPool<Option<u32>>,
    window: Option<PerPool<u32>>,
) -> LightmapFamilyPlan {
    // The plan reads no material.
    let mut geometry = level_world_to_geometry(world, &[]);
    if let Some(streaming) = geometry.lightmap_streaming.as_mut() {
        streaming.pool_sizing.first_bound = window;
        let sizing = &mut streaming.pool_sizing.first_generation_override;
        sizing.lightmap = first_generation.lightmap.or(sizing.lightmap);
        sizing.mask = first_generation.mask.or(sizing.mask);
    }
    let (animated_light_count, _) = sh_volume_view(world, limits);
    plan_lightmap_family(
        &lightmap_family_inputs(
            &geometry,
            payloads,
            &geometry.bvh.leaves,
            animated_light_count,
        ),
        limits,
    )
}

/// The fluid surfaces' CPU pack: normalized by the bound dims, one material
/// per bound slot, cut along the SH sampler lattice.
pub(super) fn prep_fluid(
    world: &LevelWorld,
    dims: &[(u32, u32)],
    limits: &DeviceLimits,
) -> Option<PreparedFluidSurfaces> {
    let (_, lattice) = sh_volume_view(world, limits);
    prepare_fluid_surfaces(
        &world.environment_volumes.volumes,
        world.reflection_probes.as_ref(),
        dims,
        dims.len(),
        lattice.as_ref(),
    )
}

/// The mod's sounds, decoded in sorted path order by the audio crate's own
/// decode half, the one `Audio::load_level_sounds` runs. Never fails: a bad
/// file, a missing or an empty directory are ordinary values the commit's
/// registration warns about.
pub(super) fn decode_sounds(content_root: &Path) -> DecodedLevelSounds {
    postretro_audio::decode_level_sounds(content_root)
}

/// [`decode_sounds`], with the files decoded in the order `reorder` leaves
/// them: a test seam that forces completion order. Registration order stays
/// the scan's sorted order whatever this does.
#[cfg(test)]
pub(super) fn decode_sounds_reordered(
    content_root: &Path,
    reorder: Option<fn(&mut [usize])>,
) -> DecodedLevelSounds {
    let Some(reorder) = reorder else {
        return decode_sounds(content_root);
    };
    let scan = postretro_audio::scan_level_sounds(content_root);
    let mut order: Vec<usize> = (0..scan.file_count()).collect();
    reorder(&mut order);
    let decoded = order
        .into_iter()
        .map(|index| scan.decode_file(index))
        .collect();
    scan.finish(decoded)
}

/// The model handles the commit's sweep will upload, predicted from hand-out
/// 4's map entities and the dispatch snapshot.
pub(super) fn predict_models(
    map_entities: &[MapEntityRecord],
    inputs: &ModelPredictionInputs,
) -> Vec<String> {
    predict_level_models(map_entities, inputs)
}

#[cfg(test)]
mod material_table_tests {
    use log::Level;
    use postretro_level_format::emissive::EmissiveSection;
    use postretro_level_format::surface_class::{
        SurfaceClass, SurfaceClassSection, TextureSurface,
    };
    use postretro_render_cpu::material_plan::MaterialUniformPlan;
    use postretro_render_cpu::surface_depth::{
        SurfaceDepthQuality, SurfaceRelief, SurfaceReliefLevels,
    };
    use postretro_render_data::material::Material;
    use postretro_test_log_capture::LogCapture;

    use super::level_texture_materials;

    // The class is the level's, never the name's: `glass_` alone blends
    // nothing, and a see-through texture may wear any prefix.
    #[test]
    fn a_texture_is_see_through_only_where_its_class_record_says_so() {
        let names = ["glass_pane", "glass_shop", "metal_mesh", "metal_gel"].map(str::to_owned);
        let textures = [
            SurfaceClass::Opaque,
            SurfaceClass::Translucent,
            SurfaceClass::Cutout,
            SurfaceClass::Translucent,
        ]
        .map(TextureSurface::with_default_rules)
        .to_vec();
        let materials = level_texture_materials(
            &names,
            &EmissiveSection::dark(names.len()),
            &SurfaceClassSection { textures },
        );
        let translucent: Vec<bool> = materials.iter().map(|m| m.translucent).collect();
        assert_eq!(translucent, [false, true, false, true]);
        let cutout: Vec<bool> = materials.iter().map(|m| m.cutout).collect();
        assert_eq!(cutout, [false, false, true, false]);
    }

    // The `neon` prefix retired: a name still carrying it is an unknown prefix
    // like any other, warned once per prefix however many textures share it.
    #[test]
    fn a_former_neon_name_derives_default_and_warns_once() {
        let names = vec![
            "neon/neon_glow_panel".to_owned(),
            "neon/neon_dim_panel".to_owned(),
        ];
        let capture = LogCapture::start();
        let materials = level_texture_materials(
            &names,
            &EmissiveSection::dark(names.len()),
            &SurfaceClassSection::opaque(names.len()),
        );
        assert!(
            materials.iter().all(|m| m.material == Material::Default),
            "{materials:?}",
        );
        capture.assert_logged_once(Level::Warn, "Unknown prefix 'neon'");
    }

    // With an `_h` map a former `neon_` texture carves as Default does; the
    // prefix's old flat depth is gone.
    #[test]
    fn a_former_neon_texture_with_a_height_map_carves_as_default() {
        let names = vec!["neon/neon_panel".to_owned()];
        let _capture = LogCapture::start();
        let materials = level_texture_materials(
            &names,
            &EmissiveSection::dark(1),
            &SurfaceClassSection::opaque(1),
        );
        let material = materials[0].material;
        let relief = SurfaceReliefLevels::splat(SurfaceRelief::FULL_RANGE);
        let plan = |material| MaterialUniformPlan::new(material, 0.0, true, 11, relief);
        let carved = plan(material).surface_depth_uniform(SurfaceDepthQuality::On);
        assert_eq!(
            carved,
            plan(Material::Default).surface_depth_uniform(SurfaceDepthQuality::On)
        );
        assert_ne!(
            carved,
            postretro_render_cpu::surface_depth::SurfaceDepthUniform::FLAT
        );
    }
}
