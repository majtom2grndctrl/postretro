// The compose pass of the fused walk: every unserved bake layer folded in light order and handed to the close.
// See: context/lib/build_pipeline.md §Compiler pipeline (step 12, Fused walk)

use std::time::Duration;

use bvh::bvh::Bvh;
use postretro_level_format::lightmap::LightmapSection;

use super::block_memo::{BlockKeyInput, BlockMemo};
use super::close_path::with_close_path;
use super::inert_verdicts::InertVerdicts;
use super::layer_close::{CloseInputs, CloseState, FinishedLayer};
use super::layer_items::LayerItems;
use super::layer_memo::LayerMemo;
use super::light_entries::{LightEntries, StageKeys};
use super::mover_gate::MoverGateDetector;
use super::partition_window::PartitionWindow;
use super::partitions::LayerPartitions;
use super::pass_items::{advance_skipped, still_read};
use super::reach::StageReach;
use super::texel_steps::{LayerSteps, StepDetector, merge_layer_steps};
use super::window::consume_in_order;
use super::window_admission::WindowAdmission;
use crate::Args;
use crate::bake_control::BakeControl;
use crate::bvh_build::BvhPrimitive;
use crate::cache::StageCache;
use crate::chart_dump::SharedDumpWriter;
use crate::chart_dump::capture::LightmapCapture;
use crate::geometry::GeometryResult;
use crate::light_namespaces::StaticBakedEntry;
use crate::lightmap_bake::{self, LightmapConfig, PreparedAtlas};
use crate::lightmap_layer::{self, SharedAtlas};
use crate::shadowmask_bake;
use crate::texel_footprint::EmbeddedEmitters;
use crate::texel_step_detector::{CutSites, TexelStepReport};

/// What a compose returns: the section, its texel-step report, the
/// detector's summed worker time, and the key inputs of the block-memo
/// entries its blocks were encoded under (empty without a cache).
pub(super) struct Composed {
    pub(super) section: LightmapSection,
    pub(super) texel_steps: TexelStepReport,
    pub(super) texel_step_elapsed: Duration,
    pub(super) block_inputs: Vec<BlockKeyInput>,
}

/// Compose the lightmap section on a section memo miss, feeding the
/// shadowmask fill each partition as it folds. With a cache, each block of
/// a folded layer closes through the block memo.
///
/// Every bake layer is folded in light order on the window's consumer, then
/// handed to the close path, which dilates and encodes it block by block
/// off any permit while the next layer folds (that layer's partitions may
/// already be baking). At most one close is in flight, and closes run in
/// layer order. With no direct layer-bearing light (all static lights
/// resolve through the SDF) the fold is empty and every block encodes zero
/// irradiance and neutral direction.
#[allow(clippy::too_many_arguments)]
pub(super) fn compose_section(
    args: &Args,
    stage_cache: Option<&StageCache>,
    lightmap_control: &BakeControl,
    geometry: &GeometryResult,
    bvh: &Bvh<f32, 3>,
    primitives: &[BvhPrimitive],
    config: &LightmapConfig,
    prepared: &PreparedAtlas,
    shared: &SharedAtlas<'_>,
    layer_lights: &[&StaticBakedEntry<'_>],
    keys: Option<&StageKeys>,
    entries: &LightEntries,
    verdicts: Option<&InertVerdicts>,
    embedded_emitters: &EmbeddedEmitters,
    window: &PartitionWindow,
    admission: &WindowAdmission<'_>,
    step_threshold: f32,
    chart_dump: Option<&SharedDumpWriter>,
    layer_memo: Option<&LayerMemo<'_>>,
    read_layer_memos: bool,
    gate: Option<&MoverGateDetector<'_>>,
    stage_reach: &mut Option<StageReach<'_>>,
    shadowmask: &mut shadowmask_bake::FusedShadowmaskPlan<'_>,
    layer_tiles: &[usize],
) -> anyhow::Result<Composed> {
    let mut texel_step_elapsed = Duration::ZERO;
    let mut builder = lightmap_bake::BlockSectionBuilder::new(
        &prepared.layout,
        config.uncompressed_irradiance,
        config.section_codec,
    );
    if let Some(lightmap) = chart_dump {
        builder.attach_chart_dump(LightmapCapture::new(
            lightmap.clone(),
            &prepared.charts,
            &prepared.placements,
            &prepared.layout,
        ));
    }
    let sites = CutSites::new(&prepared.cut_parents, &prepared.charts);
    let mut layer_steps: Vec<LayerSteps> = vec![Vec::new(); prepared.layer_count as usize];
    // Every folded layer's blocks close through the block memo, which a
    // chart dump does not bypass: a hit still captures its charts.
    let mut block_memo = stage_cache
        .filter(|_| !layer_lights.is_empty())
        .map(|cache| {
            let memo = BlockMemo::new(
                cache,
                config,
                prepared.layout.direction_texel_scale,
                prepared.layout.blocks.len(),
            );
            #[cfg(test)]
            let memo = memo.with_test_holds(
                window.block_probe.clone(),
                window.hooks.after_block_write.clone(),
            );
            memo
        });
    let governor = lightmap_control.governor();
    let close_inputs = CloseInputs {
        governor,
        stage_cache,
        layer_memo,
        window,
    };
    let state = if layer_lights.is_empty() {
        let state = CloseState {
            builder,
            block_memo,
            layer_steps,
        };
        let (state, ()) = with_close_path(state, &close_inputs, |closes| {
            for layer in 0..prepared.layer_count {
                closes.hand_off(FinishedLayer {
                    layer,
                    plane: None,
                    steps: Vec::new(),
                });
            }
        })?;
        state
    } else {
        // A layer whose encode memo hits takes its blocks and its steps
        // from the memo and folds nothing.
        let served = match (stage_cache, layer_memo, block_memo.as_mut()) {
            (Some(cache), Some(memo), Some(blocks)) if read_layer_memos => {
                memo.serve_layers(cache, &mut builder, &mut layer_steps, blocks)
            }
            _ => vec![false; prepared.layer_count as usize],
        };
        // Items run layer-major in global light order, the fold order
        // `IncrementalLayerAccumulator::fold_partition` requires. The
        // consumer hands a layer to the close path when the first item of
        // another arrives.
        let listed: Vec<(u32, usize)> = (0..prepared.layer_count)
            .flat_map(|layer| (0..layer_lights.len()).map(move |light| (layer, light)))
            .filter(|&(layer, light)| {
                !served[layer as usize] || still_read(layer_lights, shadowmask, gate, layer, light)
            })
            .collect();
        advance_skipped(
            lightmap_control,
            layer_tiles,
            layer_lights.len(),
            &listed,
            &served,
        );
        let items = LayerItems::listed(&listed);
        // Every partition this pass bakes or loads on a layer it folds
        // is checked, so a partition cache hit reports what its bake
        // found.
        let detector = StepDetector::new(
            step_threshold,
            shared,
            bvh,
            primitives,
            geometry,
            &prepared.cut_parents,
            served.iter().map(|served| !served).collect(),
        );
        if let Some(reach) = stage_reach.as_mut() {
            reach.build_index(
                &prepared.charts,
                config.penumbra_floor,
                window,
                lightmap_control,
            );
        }
        let source = LayerPartitions::new(
            args,
            stage_cache,
            lightmap_control,
            geometry,
            bvh,
            primitives,
            shared,
            layer_lights,
            keys,
            entries,
            verdicts,
            items,
            config.penumbra_floor,
            embedded_emitters,
            Some(&detector),
            gate,
            stage_reach.as_ref(),
            admission,
            window,
        );
        // The fold's end: the accumulator finishes under a permit (CPU
        // work), which frees its weighting plane and its chart index before
        // the next layer's walk; every partition of the layer was scanned
        // before it reached the fold, so its steps are final.
        let finish = |(layer, accumulator): (u32, lightmap_layer::IncrementalLayerAccumulator)| {
            let plane = {
                let _permit = governor.enter();
                accumulator.finish()
            };
            FinishedLayer {
                layer,
                plane: Some(plane),
                steps: detector.take_layer(layer),
            }
        };
        let state = CloseState {
            builder,
            block_memo,
            layer_steps,
        };
        let (state, ()) = with_close_path(state, &close_inputs, |closes| {
            let mut open: Option<(u32, lightmap_layer::IncrementalLayerAccumulator)> = None;
            // One chart walk per layer, shared by the fold and the shadowmask fill.
            let mut charts = window.layer_charts();
            consume_in_order(
                &source,
                governor,
                items.len(),
                window.limit(admission.share()),
                |item, partition| {
                    let (layer, light) = items.get(item);
                    if open
                        .as_ref()
                        .is_some_and(|(open_layer, _)| *open_layer != layer)
                    {
                        // Holding no permit: the hand-off may wait for the
                        // close in flight.
                        closes.hand_off(finish(open.take().expect("a layer is open")));
                    }
                    // The consumer runs on whichever worker holds its lock,
                    // beside up to `permits` chart tasks and the close in
                    // flight. Its fold is CPU work bounded by `-j`, not ray
                    // work; without a permit, `-j 1` would run two busy
                    // cores. It waits only for a free permit, never on a
                    // chart task, and no chart task waits on it; the permit
                    // drops on return, before the window admits new items.
                    let _permit = governor.enter();
                    #[cfg(test)]
                    if let Some(hook) = &window.hooks.in_consume {
                        hook(item);
                    }
                    let entry = layer_lights[light];
                    let visible = !window.skips_consume(&partition);
                    if !served[layer as usize] {
                        // The layer opens even when none of its partitions
                        // folds: its coverage comes from the chart walk.
                        let (_, accumulator) = open.get_or_insert_with(|| {
                            let index = charts.ensure(layer, shared);
                            (
                                layer,
                                lightmap_layer::IncrementalLayerAccumulator::with_charts(
                                    shared,
                                    index.clone(),
                                ),
                            )
                        });
                        if visible {
                            accumulator.fold_partition(entry.light, &partition, shared);
                        }
                        #[cfg(test)]
                        if let Some(probe) = &window.consume_probe {
                            let step = if visible {
                                lightmap_layer::ConsumeStep::Folded
                            } else {
                                lightmap_layer::ConsumeStep::FoldSkipped
                            };
                            probe.record(step, entry.source_index, &partition);
                        }
                    }
                    shadowmask.consume_partition(
                        entry.source_index,
                        &partition,
                        visible,
                        shared,
                        &mut charts,
                    );
                },
                #[cfg(test)]
                window.probe.clone(),
            );
            // The last layer closes after the window drains.
            if let Some(done) = open.take() {
                closes.hand_off(finish(done));
            }
        })?;
        drop(source);
        texel_step_elapsed = detector.elapsed();
        state
    };
    let CloseState {
        builder,
        block_memo,
        layer_steps,
    } = state;
    let block_inputs = block_memo.map_or_else(Vec::new, |blocks| {
        blocks.log();
        blocks.known_inputs()
    });
    Ok(Composed {
        section: builder.finish(),
        texel_steps: merge_layer_steps(layer_steps, &sites),
        texel_step_elapsed,
        block_inputs,
    })
}
