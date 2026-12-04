// The lightmap layer close: a finished bake layer dilated and encoded block by block, and its memo and texel steps filed.
// See: context/lib/build_pipeline.md §Compiler pipeline (step 12, Fused walk)

use super::block_memo::BlockMemo;
use super::layer_memo::LayerMemo;
use super::partition_window::PartitionWindow;
use super::texel_steps::LayerSteps;
use crate::cache::StageCache;
use crate::governor::Governor;
use crate::lightmap_bake::{BlockSectionBuilder, CompositedAtlas};

/// What a layer close writes: the section's blocks, the block memo's key
/// inputs and each layer's texel steps. The close in flight owns it and
/// hands it back when it ends, so no two closes touch it at once.
pub(super) struct CloseState<'env> {
    pub(super) builder: BlockSectionBuilder<'env>,
    pub(super) block_memo: Option<BlockMemo<'env>>,
    pub(super) layer_steps: Vec<LayerSteps>,
}

/// What every close of a stage reads.
pub(super) struct CloseInputs<'env> {
    pub(super) governor: &'env Governor,
    pub(super) stage_cache: Option<&'env StageCache>,
    pub(super) layer_memo: Option<&'env LayerMemo<'env>>,
    /// Test holds and probes around each close.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(super) window: &'env PartitionWindow,
}

/// One bake layer whose fold has ended: its folded, undilated plane
/// (`None`: no light lit it) and the texel steps its partitions found.
pub(super) struct FinishedLayer {
    pub(super) layer: u32,
    pub(super) plane: Option<CompositedAtlas>,
    pub(super) steps: LayerSteps,
}

/// Close one finished layer, holding no permit of its own: dilate and
/// encode it block by block in block-id order, each block through the block
/// memo when the stage has a cache, then file its encode memo and its texel
/// steps. Each CPU phase takes a permit and BC6H runs in permitted bands
/// (`lightmap_bake::block_close`); the memos' gets and puts run between
/// phases, holding none, each after a checkpoint. The folded plane is the
/// fold's own, never copied; each block's close holds only its rect.
pub(super) fn close_layer(
    state: &mut CloseState<'_>,
    inputs: &CloseInputs<'_>,
    FinishedLayer {
        layer,
        plane,
        steps,
    }: FinishedLayer,
) {
    #[cfg(test)]
    assert_holds_no_permit("a layer close starts");
    #[cfg(test)]
    if let Some(hook) = &inputs.window.hooks.before_close {
        hook(layer);
    }
    let governor = inputs.governor;
    // A paused build starts no close.
    governor.checkpoint();
    #[cfg(test)]
    let oracle = inputs
        .window
        .close_oracle
        .as_ref()
        .zip(plane.as_ref())
        .map(|(oracle, plane)| (oracle, state.builder.whole_plane_close(layer, plane)));
    let builder = &mut state.builder;
    match (plane.as_ref(), state.block_memo.as_mut()) {
        (Some(plane), Some(blocks)) => blocks.close_layer(builder, layer, plane, governor),
        (plane, _) => builder.close_layer_with(layer, plane, governor),
    }
    drop(plane);
    #[cfg(test)]
    if let Some((oracle, expected)) = oracle {
        oracle.compare(layer, builder, expected);
    }
    if let (Some(cache), Some(memo), Some(blocks)) = (
        inputs.stage_cache,
        inputs.layer_memo,
        state.block_memo.as_ref(),
    ) {
        governor.checkpoint();
        #[cfg(test)]
        assert_holds_no_permit("a layer entry is filed");
        memo.write(layer, cache, builder, &steps, blocks);
    }
    state.layer_steps[layer as usize] = steps;
    #[cfg(test)]
    if let Some(hook) = &inputs.window.hooks.after_close {
        hook(layer);
    }
}

/// Every test build checks the close's thread holds no permit where it
/// waits or does cache I/O: a permitted close could deadlock at one permit.
#[cfg(test)]
pub(super) fn assert_holds_no_permit(at: &str) {
    assert_eq!(
        crate::governor::permits_held_on_this_thread(),
        0,
        "a permit is held where {at}"
    );
}
