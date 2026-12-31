// Which (layer, light) items each fused pass lists, and the progress it publishes and skips.
// See: context/lib/build_pipeline.md §Progress reporting, controls, and logging

use super::light_tier::LayerLight;
use super::mover_gate::MoverGateDetector;
use crate::bake_control::BakeControl;
use crate::lightmap_bake::PreparedAtlas;
use crate::lightmap_layer;
use crate::seam_lights::SeamFaceWatch;
use crate::shadowmask_bake;

/// Publish the stage's progress total and return each bake layer's tile
/// count, the unit a skipped partition advances by.
pub(super) fn publish_progress(
    prepared: &PreparedAtlas,
    light_count: usize,
    lightmap_control: &BakeControl,
) -> Vec<usize> {
    // One unit per shaft-cull tile of each (light, chart) pair: the stage
    // re-traces per texel, so its unit is no coarser than a tile.
    let shared_tiles: Vec<usize> = prepared
        .charts
        .iter()
        .map(lightmap_layer::chart_tile_count)
        .collect();
    let mut layer_tiles = vec![0usize; prepared.layer_count as usize];
    for (face, placement) in prepared.placements.iter().enumerate() {
        layer_tiles[placement.layer as usize] += shared_tiles[face];
    }
    let total = layer_tiles
        .iter()
        .sum::<usize>()
        .saturating_mul(light_count);
    lightmap_control.publish_total(total);
    layer_tiles
}

/// What reads each partition beside the lightmap and the shadowmask, on the
/// worker that bakes or loads it.
#[derive(Clone, Copy)]
pub(super) struct PartitionReaders<'a> {
    /// The mover light gate, for the lights its memo did not serve.
    pub(super) gate: Option<&'a MoverGateDetector<'a>>,
    /// The faces a seam's outside lights may light. No memo keeps them, so a
    /// warm build reads their partitions from the cache again.
    pub(super) seam_faces: Option<&'a SeamFaceWatch>,
}

/// The lights a layer the lightmap does not fold still reads: the
/// shadowmask's, on a layer its own memo did not serve, and `readers`'.
pub(super) fn still_read(
    layer_lights: &[LayerLight<'_>],
    shadowmask: &shadowmask_bake::FusedShadowmaskPlan<'_>,
    readers: PartitionReaders<'_>,
    layer: u32,
    light: usize,
) -> bool {
    let source = layer_lights[light].source_index;
    shadowmask.needs(source, layer)
        || readers.gate.is_some_and(|gate| gate.wants(light))
        || readers
            .seam_faces
            .is_some_and(|watch| watch.wants(source, layer))
}

/// The partitions a listed pass skips complete here.
pub(super) fn advance_skipped(
    lightmap_control: &BakeControl,
    layer_tiles: &[usize],
    light_count: usize,
    items: &[(u32, usize)],
    served: &[bool],
) {
    let listed: usize = items
        .iter()
        .filter(|(layer, _)| served[*layer as usize])
        .map(|(layer, _)| layer_tiles[*layer as usize])
        .sum();
    let skipped: usize = served
        .iter()
        .zip(layer_tiles)
        .filter(|(served, _)| **served)
        .map(|(_, tiles)| tiles * light_count)
        .sum();
    lightmap_control.advance_cached(skipped - listed);
}
