// The lightmap layer close: a folded bake layer dilated, encoded into its blocks, and its memo and texel steps filed.
// See: context/lib/build_pipeline.md §Compiler pipeline (step 12, Fused walk)

use super::layer_memo::LayerEncodeKey;
use super::texel_steps::{LayerSteps, StepDetector};
use crate::bake_control::BakeControl;
use crate::cache::StageCache;
use crate::lightmap_bake::{BlockSectionBuilder, PreparedAtlas};
use crate::lightmap_layer::{self, IncrementalLayerAccumulator};

/// Close every bake layer of a stage with no layer-bearing light: each
/// encodes zero irradiance and neutral direction.
pub(super) fn close_empty_layers(
    prepared: &PreparedAtlas,
    lightmap_control: &BakeControl,
    builder: &mut BlockSectionBuilder<'_>,
) {
    for target_layer in 0..prepared.layer_count {
        // Dilate and whole-layer encode are CPU work bounded by `-j`,
        // like every other layer close.
        let _permit = lightmap_control.governor().enter();
        let mut plane =
            lightmap_layer::empty_composite(prepared.atlas_width, prepared.atlas_height);
        plane.dilate();
        builder.push_layer(target_layer, &plane);
    }
}

/// Close one folded layer: dilate and encode it into its blocks, then file
/// its encode memo and its texel steps.
pub(super) fn close_layer(
    (layer, accumulator): (u32, IncrementalLayerAccumulator),
    builder: &mut BlockSectionBuilder<'_>,
    detector: &StepDetector<'_>,
    stage_cache: Option<&StageCache>,
    layer_memo: Option<&[LayerEncodeKey]>,
    layer_steps: &mut [LayerSteps],
) {
    let mut plane = accumulator.finish();
    plane.dilate();
    builder.push_layer(layer, &plane);
    // Every partition of the layer was scanned before it
    // reached the fold.
    let steps = detector.take_layer(layer);
    if let (Some(cache), Some(layers)) = (stage_cache, layer_memo) {
        layers[layer as usize].write(cache, builder, &steps);
    }
    layer_steps[layer as usize] = steps;
}
