// The lightmap layer close: a folded bake layer dilated and encoded block by block, and its memo and texel steps filed.
// See: context/lib/build_pipeline.md §Compiler pipeline (step 12, Fused walk)

use super::block_memo::BlockMemo;
use super::layer_memo::LayerMemo;
use super::partition_window::PartitionWindow;
use super::texel_steps::{LayerSteps, StepDetector};
use crate::bake_control::BakeControl;
use crate::cache::StageCache;
use crate::lightmap_bake::{BlockSectionBuilder, PreparedAtlas};
use crate::lightmap_layer::IncrementalLayerAccumulator;

/// Close every bake layer of a stage with no layer-bearing light: each
/// block encodes zero irradiance and neutral direction from a zeroed rect.
pub(super) fn close_empty_layers(
    prepared: &PreparedAtlas,
    lightmap_control: &BakeControl,
    builder: &mut BlockSectionBuilder<'_>,
) {
    for target_layer in 0..prepared.layer_count {
        // Dilate and encode are CPU work bounded by `-j`, like every other
        // layer close.
        let _permit = lightmap_control.governor().enter();
        builder.close_layer(target_layer, None);
    }
}

/// Close one folded layer: dilate and encode it block by block, each
/// block through the block memo when the stage has a cache, then file its
/// encode memo and its texel steps. The folded plane is the accumulator's
/// own, never copied; each block's close holds only its rect.
#[allow(clippy::too_many_arguments)]
#[cfg_attr(not(test), allow(unused_variables))]
pub(super) fn close_layer(
    (layer, accumulator): (u32, IncrementalLayerAccumulator),
    builder: &mut BlockSectionBuilder<'_>,
    detector: &StepDetector<'_>,
    stage_cache: Option<&StageCache>,
    layer_memo: Option<&LayerMemo<'_>>,
    block_memo: Option<&mut BlockMemo<'_>>,
    layer_steps: &mut [LayerSteps],
    window: &PartitionWindow,
) {
    #[cfg(test)]
    if let Some(hook) = &window.hooks.before_close {
        hook(layer);
    }
    let plane = accumulator.finish();
    #[cfg(test)]
    let oracle = window
        .close_oracle
        .as_ref()
        .map(|oracle| (oracle, builder.whole_plane_close(layer, &plane)));
    let block_memo = match block_memo {
        Some(blocks) => {
            blocks.close_layer(builder, layer, &plane);
            Some(&*blocks)
        }
        None => {
            builder.close_layer(layer, Some(&plane));
            None
        }
    };
    drop(plane);
    #[cfg(test)]
    if let Some((oracle, expected)) = oracle {
        oracle.compare(layer, builder, expected);
    }
    // Every partition of the layer was scanned before it
    // reached the fold.
    let steps = detector.take_layer(layer);
    if let (Some(cache), Some(memo), Some(blocks)) = (stage_cache, layer_memo, block_memo) {
        memo.write(layer, cache, builder, &steps, blocks);
    }
    layer_steps[layer as usize] = steps;
    #[cfg(test)]
    if let Some(hook) = &window.hooks.after_close {
        hook(layer);
    }
}
