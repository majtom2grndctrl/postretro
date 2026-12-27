//! What a level allocates for itself on the GPU, outside the pools a seam
//! window resizes, worked out from its sections alone.
//!
//! Each term follows the renderer's allocation site: mips, block compression,
//! layer padding, vertex formats, and the stand-ins an absent part still binds.
//! Left out, because no section here fixes them or because every level pays the
//! same few bytes: frame uniforms and stand-ins, lights and their animation
//! descriptors, the mover probe channel's tables and live tiles, a sky's skip
//! maps and records, fluid and glossy-surface streams, sprite sheets, and
//! targets sized by the screen.
//! See: context/lib/resource_management.md

use crate::animated_billboard_direct_scatter_delta_volumes::AnimatedBillboardDirectScatterDeltaVolumesSection;
use crate::animated_light_weight_maps::AnimatedLightWeightMapsSection;
use crate::billboard_direct_scatter_volume::BillboardDirectScatterVolumeSection;
use crate::probe_depth_tiles::ProbeDepthTilesSection;
use crate::reflection_probes::ReflectionProbesSection;
use crate::sdf_atlas::SdfAtlasSection;
use crate::sky::{SkyAtlases, SkySection};
use crate::texture_cache_keys::TextureCacheKeysSection;

mod lightmaps;
mod materials;
mod models;
mod probes;
mod sections;
mod sh;
mod volumes;
mod world;

pub use lightmaps::{LIGHTMAP_BLOCK_TABLE_ENTRY_BYTES, LightmapLoad};
pub use materials::{MATERIAL_UNIFORM_BYTES, PLACEHOLDER_SLOT_BYTES};
pub use models::{LevelModels, MODEL_VERTEX_BYTES, ModelLoad};
pub use probes::{
    PROBE_MAP_ENTRY_BYTES, PROBE_SUMS_BYTES, PROBE_TABLE_HEADER_BYTES, PROBE_TABLE_ROW_BYTES,
};
pub use sections::LevelLoadSections;
pub use sh::{ShAtlasLoad, ShDeltaLoad, ShLoad, StreamedShLoad, WholeShLoad};
pub use world::{
    BvhLoad, CULL_FIXED_BYTES, CULL_LEAF_BYTES, EMISSIVE_ID_BYTES, GLOW_TABLE_BYTES, MeshLoad,
    SPEC_OWNER_BYTES, WORLD_VERTEX_BYTES,
};

use materials::MaterialPrices;

/// One priced part of a level. A new part is a variant, its place in
/// [`Self::ALL`], its label and its arm in [`price_level_load`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LoadTerm {
    WorldGeometry,
    WorldTextures,
    /// Every image the level's skies draw from, in the blocks the GPU holds.
    SkyImages,
    Models,
    ReflectionProbes,
    /// The volumes whole when the level does not stream them; either way the
    /// tables, moments, depth tiles and scatter volumes no pool holds.
    ShVolumes,
    /// The lightmap pool whole when the level does not stream it; either way
    /// its block table.
    Lightmap,
    Shadowmask,
    /// The atlas and its compose inputs, and the block table every level binds.
    AnimatedLightmap,
    SdfAtlas,
}

impl LoadTerm {
    pub const ALL: [Self; 10] = [
        Self::WorldGeometry,
        Self::WorldTextures,
        Self::SkyImages,
        Self::Models,
        Self::ReflectionProbes,
        Self::ShVolumes,
        Self::Lightmap,
        Self::Shadowmask,
        Self::AnimatedLightmap,
        Self::SdfAtlas,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::WorldGeometry => "world geometry",
            Self::WorldTextures => "world textures",
            Self::SkyImages => "sky images",
            Self::Models => "models",
            Self::ReflectionProbes => "reflection probes",
            Self::ShVolumes => "SH volumes",
            Self::Lightmap => "lightmap",
            Self::Shadowmask => "shadowmask",
            Self::AnimatedLightmap => "animated lightmap",
            Self::SdfAtlas => "SDF atlas",
        }
    }
}

/// What a level's own allocations follow from: a compile in hand, a built file
/// through [`LevelLoadSections`], or a level the runtime has loaded. A part that
/// is `None` or counts nothing is absent.
#[derive(Debug, Clone, Copy, Default)]
pub struct LevelLoad<'a> {
    pub geometry: MeshLoad,
    pub bvh: BvhLoad,
    /// Every mover that draws, together ([`MeshLoad::of_movers`]).
    pub movers: MeshLoad,
    /// Textures the world names, twice-named ones included.
    pub world_textures: usize,
    pub texture_keys: Option<&'a TextureCacheKeysSection>,
    /// With its images: a loaded level lets go of them once they are uploaded.
    pub sky: Option<&'a SkySection>,
    pub models: LevelModels<'a>,
    /// `None` on a level with no id 34.
    pub sh: Option<ShLoad>,
    pub probe_depth_tiles: Option<&'a ProbeDepthTilesSection>,
    pub billboard_scatter: Option<&'a BillboardDirectScatterVolumeSection>,
    pub animated_billboard_scatter: Option<&'a AnimatedBillboardDirectScatterDeltaVolumesSection>,
    pub lightmap: Option<LightmapLoad<'a>>,
    pub animated_lightmap: Option<&'a AnimatedLightWeightMapsSection>,
    pub sdf_atlas: Option<&'a SdfAtlasSection>,
    pub reflection_probes: Option<&'a ReflectionProbesSection>,
}

/// What a level names but does not hold.
pub trait LoadAssets {
    /// The `.prm` file of `key`, or `None` where the runtime could not read one
    /// and binds its placeholder.
    fn material_sidecar(&mut self, key: &[u8; 32]) -> Option<Vec<u8>>;

    /// The model `handle` names, or `None` when it cannot be read. The price is
    /// then a lower bound.
    fn model(&mut self, handle: &str) -> Option<ModelLoad>;
}

/// A level's own bytes, one figure for each term.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LevelLoadCost {
    bytes: [u64; LoadTerm::ALL.len()],
    lower_bound: bool,
}

impl LevelLoadCost {
    pub fn bytes(&self, term: LoadTerm) -> u64 {
        self.bytes[term as usize]
    }

    pub fn terms(&self) -> impl Iterator<Item = (LoadTerm, u64)> + '_ {
        LoadTerm::ALL
            .into_iter()
            .map(|term| (term, self.bytes(term)))
    }

    pub fn total(&self) -> u64 {
        // A damaged file's counts must not wrap to a small figure.
        self.bytes.iter().copied().fold(0, u64::saturating_add)
    }

    /// Whether the level may load a model these figures miss: one that could
    /// not be read or, from [`LevelModels::Placed`], one only a script's
    /// descriptor names.
    pub fn is_lower_bound(&self) -> bool {
        self.lower_bound
    }
}

/// Prices every term of `level`.
pub fn price_level_load(level: &LevelLoad<'_>, assets: &mut dyn LoadAssets) -> LevelLoadCost {
    let mut materials = MaterialPrices::default();
    let mut cost = LevelLoadCost::default();
    for term in LoadTerm::ALL {
        cost.bytes[term as usize] = match term {
            LoadTerm::WorldGeometry => world::bytes(level),
            LoadTerm::WorldTextures => materials::world_bytes(
                level.world_textures,
                level.texture_keys,
                &mut materials,
                assets,
            ),
            LoadTerm::SkyImages => level.sky.map_or(0, |sky| SkyAtlases::of(sky).bytes()),
            LoadTerm::Models => {
                let models = models::price(level.models, &mut materials, assets);
                cost.lower_bound |= models.lower_bound;
                models.bytes
            }
            LoadTerm::ReflectionProbes => level.reflection_probes.map_or(0, probes::bytes),
            LoadTerm::ShVolumes => sh::bytes(level),
            LoadTerm::Lightmap => level.lightmap.map_or(0, |load| load.lightmap_bytes()),
            LoadTerm::Shadowmask => level.lightmap.map_or(0, |load| load.shadowmask_bytes()),
            LoadTerm::AnimatedLightmap => lightmaps::animated_bytes(level),
            LoadTerm::SdfAtlas => level.sdf_atlas.map_or(0, volumes::sdf_atlas_bytes),
        };
    }
    cost
}

/// Storage of `bytes` as a buffer created with its contents: whole words, and
/// never empty, because an empty binding is invalid.
fn storage_bytes(bytes: u64, empty_minimum: u64) -> u64 {
    match bytes {
        0 => empty_minimum,
        _ => bytes.checked_next_multiple_of(4).unwrap_or(u64::MAX),
    }
}

fn product(dimensions: [u32; 3]) -> u64 {
    dimensions
        .into_iter()
        .fold(1, |total: u64, side| total.saturating_mul(u64::from(side)))
}

#[cfg(test)]
mod tests;
