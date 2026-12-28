//! The priced sections of a built `.prl`, decoded, and how that level loads.

use std::io;

use super::sh::{ShLoad, StreamedShLoad, WholeShLoad};
use super::{BvhLoad, LevelLoad, LevelModels, LightmapLoad, MeshLoad};
use crate::animated_billboard_direct_scatter_delta_volumes::AnimatedBillboardDirectScatterDeltaVolumesSection;
use crate::animated_direct_sh_delta_volumes::AnimatedDirectShDeltaVolumesSection;
use crate::animated_light_weight_maps::AnimatedLightWeightMapsSection;
use crate::billboard_direct_scatter_volume::BillboardDirectScatterVolumeSection;
use crate::bvh::BvhSection;
use crate::delta_sh_volumes::DeltaShVolumesSection;
use crate::direct_sh_delta_volumes::DirectShDeltaVolumesSection;
use crate::direct_sh_volume::DirectShVolumeSection;
use crate::geometry::GeometrySection;
use crate::kinematic_geometry::KinematicGeometrySection;
use crate::lightmap::LightmapBlockIndex;
use crate::map_entity::MapEntitySection;
use crate::probe_depth_tiles::ProbeDepthTilesSection;
use crate::reflection_probes::ReflectionProbesSection;
use crate::sdf_atlas::SdfAtlasSection;
use crate::sh_body::read_sh_body_presence;
use crate::sh_volume::OctahedralShVolumeSection;
use crate::shadowmask_atlas::{ShadowmaskBlockIndex, ShadowmaskOwnerBounds};
use crate::sky::SkySection;
use crate::texture_cache_keys::TextureCacheKeysSection;
use crate::texture_names::TextureNamesSection;
use crate::{ContainerMeta, FormatError, SectionId, section_data_from_bytes};

/// Where id 34's header holds its three probe counts: past the version, the
/// origin and the cell size.
const GRID_DIMENSIONS_OFFSET: usize = 28;

/// Every section of a built level that a load price reads.
#[derive(Debug, Clone, Default)]
pub struct LevelLoadSections {
    geometry: MeshLoad,
    bvh: BvhLoad,
    movers: MeshLoad,
    world_textures: usize,
    texture_keys: Option<TextureCacheKeysSection>,
    sky: Option<SkySection>,
    entities: MapEntitySection,
    sh: Option<ShLoad>,
    probe_depth_tiles: Option<ProbeDepthTilesSection>,
    billboard_scatter: Option<BillboardDirectScatterVolumeSection>,
    animated_billboard_scatter: Option<AnimatedBillboardDirectScatterDeltaVolumesSection>,
    lightmap: Option<LightmapBlockIndex>,
    shadowmask: Option<ShadowmaskBlockIndex>,
    lightmap_streams: bool,
    animated_lightmap: Option<AnimatedLightWeightMapsSection>,
    sdf_atlas: Option<SdfAtlasSection>,
    reflection_probes: Option<ReflectionProbesSection>,
}

/// A `.prl`'s bytes with its section table.
struct Built<'a> {
    file: &'a [u8],
    meta: &'a ContainerMeta,
}

impl Built<'_> {
    fn has(&self, section: SectionId) -> bool {
        self.meta.find_section(section as u32).is_some()
    }

    fn data(&self, section: SectionId) -> crate::Result<Option<&[u8]>> {
        section_data_from_bytes(self.file, self.meta, section as u32)
    }

    fn read<T>(
        &self,
        section: SectionId,
        decode: impl FnOnce(&[u8]) -> crate::Result<T>,
    ) -> crate::Result<Option<T>> {
        self.data(section)?.map(decode).transpose()
    }
}

impl LevelLoadSections {
    /// Decodes `file`, a whole `.prl`. `meta` is its own
    /// [`crate::read_container`] result.
    pub fn from_prl(file: &[u8], meta: &ContainerMeta) -> crate::Result<Self> {
        let built = Built { file, meta };
        let lightmap = built.read(SectionId::Lightmap, |data| {
            LightmapBlockIndex::from_prefix(data, data.len() as u64)
        })?;
        let shadowmask = match &lightmap {
            Some(lightmap) => built.read(SectionId::ShadowmaskAtlas, |data| {
                ShadowmaskBlockIndex::from_prefix(
                    data,
                    data.len() as u64,
                    lightmap,
                    ShadowmaskOwnerBounds::from_section_header(data)?,
                )
            })?,
            None => None,
        };
        Ok(Self {
            geometry: built
                .read(SectionId::Geometry, GeometrySection::from_bytes)?
                .map_or_else(MeshLoad::default, |section| MeshLoad::from(&section)),
            bvh: built
                .read(SectionId::Bvh, BvhSection::from_bytes)?
                .map_or_else(BvhLoad::default, |section| BvhLoad::from(&section)),
            movers: built
                .read(
                    SectionId::KinematicGeometry,
                    KinematicGeometrySection::from_bytes,
                )?
                .map_or_else(MeshLoad::default, |section| MeshLoad::from(&section)),
            world_textures: built
                .read(SectionId::TextureNames, TextureNamesSection::from_bytes)?
                .map_or(0, |section| section.names.len()),
            texture_keys: built.read(
                SectionId::TextureCacheKeys,
                TextureCacheKeysSection::from_bytes,
            )?,
            sky: built.read(SectionId::Sky, |data| SkySection::from_bytes(data.to_vec()))?,
            entities: built
                .read(SectionId::MapEntity, MapEntitySection::from_bytes)?
                .unwrap_or_default(),
            sh: read_sh(&built)?,
            probe_depth_tiles: built.read(
                SectionId::ProbeDepthTiles,
                ProbeDepthTilesSection::from_bytes,
            )?,
            billboard_scatter: built.read(
                SectionId::BillboardDirectScatterVolume,
                BillboardDirectScatterVolumeSection::from_bytes,
            )?,
            animated_billboard_scatter: built.read(
                SectionId::AnimatedBillboardDirectScatterDeltaVolumes,
                AnimatedBillboardDirectScatterDeltaVolumesSection::from_bytes,
            )?,
            lightmap,
            shadowmask,
            lightmap_streams: built.has(SectionId::CellResidencySet)
                && built.has(SectionId::Portals),
            animated_lightmap: built.read(
                SectionId::AnimatedLightWeightMaps,
                AnimatedLightWeightMapsSection::from_bytes,
            )?,
            sdf_atlas: built.read(SectionId::SdfAtlas, SdfAtlasSection::from_bytes)?,
            reflection_probes: built.read(SectionId::ReflectionProbes, |data| {
                ReflectionProbesSection::from_bytes(data).map_err(|error| {
                    FormatError::Io(io::Error::new(
                        io::ErrorKind::InvalidData,
                        error.to_string(),
                    ))
                })
            })?,
        })
    }

    pub fn load(&self) -> LevelLoad<'_> {
        LevelLoad {
            geometry: self.geometry,
            bvh: self.bvh,
            movers: self.movers,
            world_textures: self.world_textures,
            texture_keys: self.texture_keys.as_ref(),
            sky: self.sky.as_ref(),
            models: LevelModels::Placed(&self.entities.entries),
            sh: self.sh,
            probe_depth_tiles: self.probe_depth_tiles.as_ref(),
            billboard_scatter: self.billboard_scatter.as_ref(),
            animated_billboard_scatter: self.animated_billboard_scatter.as_ref(),
            lightmap: self.lightmap.as_ref().map(|lightmap| LightmapLoad {
                lightmap,
                shadowmask: self.shadowmask.as_ref(),
                streamed: self.lightmap_streams,
            }),
            animated_lightmap: self.animated_lightmap.as_ref(),
            sdf_atlas: self.sdf_atlas.as_ref(),
            reflection_probes: self.reflection_probes.as_ref(),
        }
    }
}

/// A streamed level's volumes are usually packed without their bodies, so only
/// id 34's header is read there.
fn read_sh(built: &Built<'_>) -> crate::Result<Option<ShLoad>> {
    let Some(data) = built.data(SectionId::OctahedralShVolume)? else {
        return Ok(None);
    };
    if built.has(SectionId::ClusterDirectory) && built.has(SectionId::ClusterShPayloads) {
        return Ok(Some(ShLoad::Streamed(StreamedShLoad {
            grid_dimensions: header_grid_dimensions(data)?,
            direct: built.has(SectionId::DirectShVolume)
                || built.has(SectionId::DirectShDeltaVolumes),
            animated_direct: built.has(SectionId::AnimatedDirectShDeltaVolumes),
        })));
    }
    let base = OctahedralShVolumeSection::from_bytes(data)?;
    let direct = built.read(SectionId::DirectShVolume, DirectShVolumeSection::from_bytes)?;
    let indirect_delta =
        built.read(SectionId::DeltaShVolumes, DeltaShVolumesSection::from_bytes)?;
    let direct_delta = built.read(
        SectionId::DirectShDeltaVolumes,
        DirectShDeltaVolumesSection::from_bytes,
    )?;
    let animated_direct_delta = built.read(
        SectionId::AnimatedDirectShDeltaVolumes,
        AnimatedDirectShDeltaVolumesSection::from_bytes,
    )?;
    Ok(Some(ShLoad::Whole(WholeShLoad::of_sections(
        &base,
        direct.as_ref(),
        indirect_delta.as_ref(),
        direct_delta.as_ref(),
        animated_direct_delta.as_ref(),
    ))))
}

fn header_grid_dimensions(data: &[u8]) -> crate::Result<[u32; 3]> {
    // Checks the version and that the whole header is here.
    read_sh_body_presence(SectionId::OctahedralShVolume, data)?;
    Ok(std::array::from_fn(|axis| {
        let at = GRID_DIMENSIONS_OFFSET + axis * 4;
        u32::from_le_bytes([data[at], data[at + 1], data[at + 2], data[at + 3]])
    }))
}
