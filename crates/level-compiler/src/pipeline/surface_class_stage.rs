// The class pass: the mod's `materials.toml`, the texture index, and which
// brushes are see-through, before the tree is built.
// See: context/lib/build_pipeline.md §Compiler pipeline

use std::time::Instant;

use crate::cache::StageCache;
use crate::map_data::MapData;
use crate::materials_toml::{MATERIALS_TOML, MaterialsToml};
use crate::reporter::{Timings, WallSpan};
use crate::surface_classes::SurfaceClasses;
use crate::texture_mips::TextureIndex;
use crate::{Args, content_root_for_map, resolve_texture_root};

/// Reading `materials.toml` and each brush texture's class from its diffuse,
/// before Partitioning.
pub(super) const SURFACE_CLASSES_ROW: &str = "Surface Classes";

/// What the class pass hands on.
pub(super) struct ClassPass {
    /// Read here once: a second read would repeat its warnings.
    pub(super) materials_toml: MaterialsToml,
    pub(super) texture_index: TextureIndex,
    pub(super) surface_classes: SurfaceClasses,
    /// One flag per static brush volume, in the map's order.
    pub(super) see_through_brushes: Vec<bool>,
}

pub(super) fn run_class_pass(
    args: &Args,
    map_data: &MapData,
    stage_cache: Option<&StageCache>,
    timings: &mut Timings,
) -> ClassPass {
    let started = Instant::now();
    let materials_toml = MaterialsToml::load(&content_root_for_map(&args.input));
    let materials_toml_elapsed = started.elapsed();
    let texture_index = TextureIndex::of_root(&resolve_texture_root(&args.input));
    let surface_classes =
        SurfaceClasses::of_map(map_data, &texture_index, &materials_toml, stage_cache);
    surface_classes.warn_opaque_movers(&map_data.kinematic_movers);
    surface_classes.warn_see_through_skies(&map_data.brush_volumes, &map_data.brush_source_labels);
    let see_through_brushes = surface_classes.see_through_brushes(&map_data.brush_volumes);
    timings.row(SURFACE_CLASSES_ROW, WallSpan::since(started));
    // Read and parsed on every build, warm or cold.
    timings.sub_row(SURFACE_CLASSES_ROW, MATERIALS_TOML, materials_toml_elapsed);
    ClassPass {
        materials_toml,
        texture_index,
        surface_classes,
        see_through_brushes,
    }
}
