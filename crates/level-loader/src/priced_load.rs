//! A loaded level as the whole-load price reads it.
//! See: context/lib/rendering_pipeline.md §4 (Seam windows, Fit guard)

use postretro_level_format::level_load_cost::{
    BvhLoad, LevelLoad, LevelModels, LightmapLoad, MeshLoad, ShLoad, StreamedShLoad, WholeShLoad,
};

use crate::prl::LevelWorld;

impl LevelWorld {
    /// What this level allocates outside its streamed pools follows from
    /// (`price_level_load`). Which families stream is what this load does, so
    /// one that streams none here is priced whole. Read it before
    /// [`Self::drop_sky_images`], which leaves no image to price. `models`: those
    /// it loads, as far as the caller knows them.
    pub fn priced_load<'a>(&'a self, models: LevelModels<'a>) -> LevelLoad<'a> {
        LevelLoad {
            geometry: MeshLoad {
                vertices: self.vertices.len() as u64,
                indices: self.indices.len() as u64,
            },
            bvh: BvhLoad {
                nodes: self.bvh.nodes.len() as u64,
                leaves: self.bvh.leaves.len() as u64,
            },
            movers: MeshLoad::of_movers(self.kinematic_geometry.movers.iter().map(|mover| {
                MeshLoad {
                    vertices: mover.vertices.len() as u64,
                    indices: mover.indices.len() as u64,
                }
            })),
            world_textures: self.texture_names.len(),
            texture_keys: Some(&self.texture_cache_keys),
            sky: self.sky.as_ref(),
            models,
            sh: self.priced_sh(),
            probe_depth_tiles: self.probe_depth_tiles(),
            billboard_scatter: self.billboard_direct_scatter_volume(),
            animated_billboard_scatter: self.animated_billboard_direct_scatter_delta_volumes(),
            lightmap: self.lightmap.as_ref().map(|lightmap| LightmapLoad {
                lightmap,
                shadowmask: self.shadowmask_atlas(),
                streamed: self.lightmap_stream_manifest().is_some(),
            }),
            animated_lightmap: self.animated_light_weight_maps.as_ref(),
            sdf_atlas: self.sdf_atlas.as_ref(),
            reflection_probes: self.reflection_probes.as_ref(),
        }
    }

    fn priced_sh(&self) -> Option<ShLoad> {
        if let Some(manifest) = self.sh_stream_manifest() {
            let sources = manifest.sources();
            return Some(ShLoad::Streamed(StreamedShLoad {
                grid_dimensions: manifest.base().grid_dimensions,
                direct: sources.direct.is_some() || sources.direct_delta.is_some(),
                animated_direct: sources.animated_direct_delta.is_some(),
            }));
        }
        Some(ShLoad::Whole(WholeShLoad::of_sections(
            self.sh_volume()?,
            self.direct_sh_volume(),
            self.delta_sh_volumes(),
            self.direct_sh_delta_volumes(),
            self.animated_direct_sh_delta_volumes(),
        )))
    }
}
