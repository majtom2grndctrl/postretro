// The whole-volume probe gather: every probe baked, its depth tile selected, id 34 assembled.
// See: context/lib/build_pipeline.md §Compiler pipeline

use postretro_level_format::lightmap::IRRADIANCE_FORMAT_RGBA16F;
use postretro_level_format::octahedral::{
    DEFAULT_IRRADIANCE_TILE_BORDER, DEFAULT_IRRADIANCE_TILE_DIMENSION,
};
#[cfg(test)]
use postretro_level_format::sh_volume::AnimationDescriptor;
use postretro_level_format::sh_volume::{
    ANIMATED_SLOT_NONE, OCTAHEDRAL_PROBE_STRIDE, OctahedralShProbe, OctahedralShVolumeSection,
};
use rayon::prelude::*;

use super::depth_tiles::{DepthCandidate, DepthTileSelector};
use super::sh_math::pack_octahedral_irradiance_atlas;
use super::{
    BakedProbe, ProbeDepthTiles, ProbeGridLayout, RAYS_PER_PROBE, RadianceSource, ShBakeCtx,
    animation_tables, bake_probe_with_source, compact_section_from_dense_atlas,
    probe_gather_directions, sh_atlas_array_layout, static_light_refs, vec3_from,
};
use crate::bake_control::BakeControl;
use crate::map_data::MapLight;

/// One whole-volume gather: id 34 and, from the same gather rays, the probe
/// depth tiles (id 59).
pub(crate) struct GatheredVolume {
    pub(crate) section: OctahedralShVolumeSection,
    pub(crate) depth_tiles: ProbeDepthTiles,
}

/// The whole-volume bake over a resolved probe `layout`, advancing
/// `control` one unit per probe; the caller publishes the total. Each valid
/// probe's gather distances also bin into its depth tile, kept when it
/// changes the probe's visibility, at most `tile_cap` of them. Returns an
/// empty section (`grid_dimensions == [0,0,0]`) and no tiles for an empty
/// layout.
pub(crate) fn bake_sh_volume_over(
    inputs: &ShBakeCtx<'_>,
    layout: &ProbeGridLayout,
    control: &BakeControl,
    source: RadianceSource<'_>,
    tile_cap: u32,
) -> GatheredVolume {
    gather_volume_with(inputs, layout, tile_cap, |gather| {
        (0..layout.total_probes())
            .into_par_iter()
            .map(|i| {
                let _permit = control.governor().enter();
                let probe = gather.bake(i, source);
                control.advance_fresh(1);
                probe
            })
            .collect()
    })
}

/// One probe gather's shared inputs: the fixed direction set, the static
/// lights, the miss distance and the depth-tile selector every valid probe's
/// distances bin into.
pub(crate) struct ProbeGather<'g> {
    inputs: &'g ShBakeCtx<'g>,
    layout: &'g ProbeGridLayout,
    directions: &'g [glam::Vec3],
    static_lights: &'g [&'g MapLight],
    selector: &'g DepthTileSelector<'g>,
    tile_cap: u32,
}

impl ProbeGather<'_> {
    /// Probe `probe` gathered from `source`: its coefficients and moments,
    /// its distances binned into its depth tile when it is valid. An
    /// invalid probe traces nothing and reads no source.
    pub(crate) fn bake(&self, probe: usize, source: RadianceSource<'_>) -> BakedProbe {
        self.bake_keeping(probe, source).0
    }

    /// [`Self::bake`], also returning the depth-tile candidate the probe
    /// offered the selector, if any.
    pub(crate) fn bake_keeping(
        &self,
        probe: usize,
        source: RadianceSource<'_>,
    ) -> (BakedProbe, Option<DepthCandidate>) {
        let valid = self.layout.validity[probe] != 0;
        let mut distances = [0.0f32; RAYS_PER_PROBE as usize];
        let baked = bake_probe_with_source(
            self.directions,
            self.inputs,
            vec3_from(self.layout.probe_positions[probe]),
            self.static_lights,
            // Whole-volume bake: the slice IS the global set, so identity.
            None,
            self.layout.far_sentinel,
            valid,
            probe as u64,
            source,
            &mut distances,
        );
        let candidate = if valid {
            self.selector.consider(probe, &baked.metadata, &distances)
        } else {
            None
        };
        (baked, candidate)
    }

    /// Probe `probe`'s depth-tile candidate, as a build that gathered it
    /// found it, offered to this bake's selector: a served probe joins the
    /// cap's ranking as a gathered one does.
    pub(crate) fn serve_candidate(&self, probe: usize, candidate: &DepthCandidate) {
        self.selector.offer_stored(probe, candidate);
    }

    /// The tile cap this gather's selector keeps.
    pub(crate) fn tile_cap(&self) -> u32 {
        self.tile_cap
    }
}

/// [`bake_sh_volume_over`] with every probe gathered by `gather_probes`,
/// which returns each probe's result in grid order through
/// [`ProbeGather::bake`]: the volume and depth tiles assembled from them.
pub(crate) fn gather_volume_with(
    inputs: &ShBakeCtx<'_>,
    layout: &ProbeGridLayout,
    tile_cap: u32,
    gather_probes: impl FnOnce(&ProbeGather<'_>) -> Vec<BakedProbe>,
) -> GatheredVolume {
    if layout.is_empty() {
        let section = OctahedralShVolumeSection {
            grid_origin: [0.0, 0.0, 0.0],
            cell_size: layout.cell_size,
            grid_dimensions: [0, 0, 0],
            probe_stride: OCTAHEDRAL_PROBE_STRIDE,
            tile_dimension: DEFAULT_IRRADIANCE_TILE_DIMENSION,
            tile_border: DEFAULT_IRRADIANCE_TILE_BORDER,
            atlas_dimensions: [0, 0],
            layer_count: 0,
            tiles_per_layer: 0,
            atlas_tiles_per_row: 0,
            probes: Vec::new(),
            irradiance_format: IRRADIANCE_FORMAT_RGBA16F,
            compact_atlas: Vec::new(),
            animation_descriptors: Vec::new(),
            slot_for_map_light: vec![ANIMATED_SLOT_NONE; inputs.total_light_count],
        };
        return GatheredVolume {
            section,
            depth_tiles: ProbeDepthTiles::default(),
        };
    }

    let origin = layout.origin;
    let dims = layout.dims;
    let total = layout.total_probes();
    let cell_size = layout.cell_size;

    let static_lights: Vec<&MapLight> = static_light_refs(inputs);
    let (animation_descriptors, slot_for_map_light) = animation_tables(inputs);
    // One fixed direction set for every probe, made once.
    let directions = probe_gather_directions();
    #[cfg(test)]
    let _held = [
        crate::live_bytes::hold_vec("probe gather directions", &directions),
        crate::live_bytes::hold_vec("per-light metadata", &static_lights),
        crate::live_bytes::hold(
            "id-34 section",
            ((animation_descriptors.capacity() * size_of::<AnimationDescriptor>())
                + slot_for_map_light.capacity() * size_of::<u32>()) as u64,
        ),
        crate::live_bytes::hold("dense SH volume", (total * size_of::<BakedProbe>()) as u64),
    ];
    let selector = DepthTileSelector::new(layout, &directions, tile_cap);
    #[cfg(test)]
    let heap_held = crate::live_bytes::hold("probe depth tiles", selector.reserved_bytes());

    let baked_probes: Vec<BakedProbe> = gather_probes(&ProbeGather {
        inputs,
        layout,
        directions: &directions,
        static_lights: &static_lights,
        selector: &selector,
        tile_cap,
    });
    debug_assert_eq!(
        baked_probes.len(),
        total,
        "one gathered probe per grid probe"
    );
    let depth_tiles = selector.finish();
    #[cfg(test)]
    let _tiles_held = crate::live_bytes::hold("probe depth tiles", depth_tiles.heap_bytes());
    #[cfg(test)]
    drop(heap_held);
    let base_probes: Vec<OctahedralShProbe> = baked_probes.iter().map(|p| p.metadata).collect();
    #[cfg(test)]
    let _probes_held = crate::live_bytes::hold_vec("id-34 section", &base_probes);
    let atlas_layout = sh_atlas_array_layout(dims, DEFAULT_IRRADIANCE_TILE_DIMENSION)
        .unwrap_or_else(|e| panic!("{e}"));
    let atlas_texels = pack_octahedral_irradiance_atlas(
        &baked_probes,
        dims,
        DEFAULT_IRRADIANCE_TILE_DIMENSION,
        DEFAULT_IRRADIANCE_TILE_BORDER,
        atlas_layout,
    );
    #[cfg(test)]
    let _atlas_held = crate::live_bytes::hold_vec("dense SH volume", &atlas_texels);

    let section = OctahedralShVolumeSection {
        grid_origin: [origin.x as f32, origin.y as f32, origin.z as f32],
        cell_size,
        grid_dimensions: dims,
        probe_stride: OCTAHEDRAL_PROBE_STRIDE,
        tile_dimension: DEFAULT_IRRADIANCE_TILE_DIMENSION,
        tile_border: DEFAULT_IRRADIANCE_TILE_BORDER,
        atlas_dimensions: [atlas_layout.atlas_width, atlas_layout.atlas_height],
        layer_count: atlas_layout.layer_count,
        tiles_per_layer: atlas_layout.tiles_per_layer,
        atlas_tiles_per_row: atlas_layout.atlas_tiles_per_row,
        probes: base_probes,
        irradiance_format: IRRADIANCE_FORMAT_RGBA16F,
        compact_atlas: Vec::new(),
        animation_descriptors,
        slot_for_map_light,
    };
    GatheredVolume {
        section: compact_section_from_dense_atlas(section, &atlas_texels),
        depth_tiles,
    }
}
