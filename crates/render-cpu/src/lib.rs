//! CPU-only renderer data logic and shader-facing byte packing.
//! See: context/lib/rendering_pipeline.md

pub mod animated_lightmap;
pub mod chunk_list;
pub mod device_limits;
pub mod emissive_flash;
pub mod emissive_volume;
pub mod fit_guard;
pub mod flash_clamp;
pub mod flash_limiter;
pub mod fluid_surface;
pub mod fog_mask;
pub mod frame_budget;
pub mod frame_uniforms;
pub mod ghost_instance;
pub mod ghost_transparency;
pub mod glossy_floor_blur;
pub mod glossy_reflection;
pub mod lightmap_family;
pub mod lightmap_pool;
pub mod loaded_texture;
pub mod material_plan;
pub mod mesh_instances;
pub mod mesh_pass;
pub mod model_glow;
pub mod model_glow_source;
pub mod near_dissolve;
pub mod planar_reflection;
pub mod planar_tilt;
pub mod reflection_probe_mips;
pub mod reflection_probe_pool;
pub mod render_extent;
pub mod screen_effects;
pub mod sdf_atlas;
pub mod sdf_shadow;
pub mod seam_window;
pub mod sh_compose;
pub mod sh_depth_tiles;
pub mod sh_residency;
pub mod sh_volume;
pub mod shadow_reach;
pub mod sky;
pub mod sorted_stage;
pub mod specular_texel;
pub mod streaming_gpu_limits;
pub mod streaming_ledger;
pub mod surface_depth;
pub mod texture_prep;
pub mod uv_normalize;

pub mod fx {
    pub mod fog_volume;
    pub mod smoke;
}

pub use fx::{fog_volume, smoke};
