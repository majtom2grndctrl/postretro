// Shared PRL container format and optional glTF asset-path resolution.
// See: context/lib/build_pipeline.md §PRL Compilation, §Baked texture mips

// Test code may compare against std's maths: the ban on platform transcendentals
// (clippy.toml, development_guide.md §3.7) guards what bakes bytes.
#![cfg_attr(test, allow(clippy::disallowed_methods))]

pub mod alpha_lights;
pub mod animated_billboard_direct_scatter_delta_volumes;
pub mod animated_direct_sh_delta_volumes;
pub mod animated_light_chunks;
pub mod animated_light_weight_maps;
pub mod animated_lightmap_atlas;
pub mod area_glow;
pub mod assemblies;
pub mod billboard_direct_scatter_volume;
pub mod blocking_volumes;
pub mod bsp;
pub mod bundle_key;
pub mod bvh;
pub mod cell_draw_index;
pub mod cell_locator;
pub mod cell_residency_set;
pub mod cell_visibility;
pub mod cells;
pub mod chunk_light_list;
pub mod cluster_directory;
pub mod cluster_sh_payloads;
pub mod coded_plane;
pub mod content_root;
pub mod data_script;
pub mod delta_sh_volumes;
pub mod direct_sh_delta_volumes;
pub mod direct_sh_volume;
pub mod emissive;
pub mod entity_shadow_lights;
pub mod environment_volumes;
pub mod fog_cell_masks;
pub mod fog_volumes;
pub mod geometry;
pub mod ghost_links;
pub mod glossy_opt_in;
pub mod glow_texels;
#[cfg(feature = "gltf-resolve")]
pub mod gltf_resolve;
pub mod indirect_display;
pub mod kinematic_geometry;
pub mod level_load_cost;
pub mod light_influence;
pub mod light_membership;
pub mod light_tags;
pub mod lightmap;
pub mod lightmap_pool;
pub mod lightmap_pool_bound;
pub mod map_entity;
pub mod memory_target;
pub mod mip_coverage;
pub mod model_bundle;
pub mod mover_probe_channel;
pub mod navmesh;
pub mod octahedral;
pub mod pool_window_cost;
pub mod portal_graph;
pub mod portals;
pub mod prm;
pub mod prm_accounting;
pub mod prm_key;
pub mod probe_depth_tiles;
pub mod push_forces;
pub mod reflection_probes;
pub mod sdf_atlas;
pub mod seam_windows;
pub mod seams;
pub mod sh_body;
pub mod sh_held_compose;
pub mod sh_pool_cost;
pub mod sh_pool_size;
pub mod sh_reconstruct;
pub mod sh_volume;
pub mod shadowmask_atlas;
pub mod sky;
pub mod specular_smoothness;
pub mod sprite_collection;
pub mod sprite_mips;
pub mod surface_class;
pub mod teleporters;
pub mod texture_cache_keys;
pub mod texture_names;
pub mod trigger_volumes;

#[cfg(test)]
mod prm_test_fixtures;

mod container;
mod convex_leaf_codec;
mod le_records;
mod section_registry;

pub use container::{
    CURRENT_VERSION, ContainerMeta, FormatError, Header, MAGIC, Result, SectionBlob,
    SectionDescriptor, SectionEntry, read_container, read_section_data, section_data_from_bytes,
    validate_container_bounds, validate_container_entry_bounds, write_prl,
    write_prl_header_and_table,
};
pub use section_registry::SectionId;
