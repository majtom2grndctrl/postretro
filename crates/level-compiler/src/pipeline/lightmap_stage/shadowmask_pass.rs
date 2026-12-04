// The fused walk's shadowmask-only pass after a lightmap section memo hit.
// See: context/lib/build_pipeline.md §Build Cache (ShadowmaskAtlas — per-layer output)

use bvh::bvh::Bvh;

use super::inert_verdicts::InertVerdicts;
use super::layer_items::LayerItems;
use super::light_entries::{LightEntries, StageKeys};
use super::mover_gate::MoverGateDetector;
use super::partition_window::PartitionWindow;
use super::partitions::LayerPartitions;
use super::pass_items::{advance_skipped, still_read};
use super::reach::StageReach;
use super::window::consume_in_order;
use super::window_admission::WindowAdmission;
use crate::Args;
use crate::bake_control::BakeControl;
use crate::bvh_build::BvhPrimitive;
use crate::cache::StageCache;
use crate::geometry::GeometryResult;
use crate::light_namespaces::StaticBakedEntry;
use crate::lightmap_bake::{LightmapConfig, PreparedAtlas};
use crate::lightmap_layer::SharedAtlas;
use crate::shadowmask_bake;
use crate::texel_footprint::EmbeddedEmitters;

/// After a lightmap memo hit, read the partitions the shadowmask memo or the
/// gate's memo still needs: the owner-eligible lights on a layer the
/// shadowmask's memos did not serve, and the lights the gate did not serve.
/// Each partition is read (or, with its layer entry gone, baked) once here,
/// feeds both, and is never read by a later pipeline stage. The shadowmask
/// ignores a source that cannot own.
#[allow(clippy::too_many_arguments)]
pub(super) fn feed_after_lightmap_hit(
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
    gate: Option<&MoverGateDetector<'_>>,
    stage_reach: &mut Option<StageReach<'_>>,
    shadowmask: &mut shadowmask_bake::FusedShadowmaskPlan<'_>,
    layer_tiles: &[usize],
) {
    let listed: Vec<(u32, usize)> = (0..prepared.layer_count)
        .flat_map(|layer| (0..layer_lights.len()).map(move |light| (layer, light)))
        .filter(|&(layer, light)| still_read(layer_lights, shadowmask, gate, layer, light))
        .collect();
    advance_skipped(
        lightmap_control,
        layer_tiles,
        layer_lights.len(),
        &listed,
        &vec![true; prepared.layer_count as usize],
    );
    let items = LayerItems::listed(&listed);
    if let Some(reach) = stage_reach.as_mut().filter(|_| !listed.is_empty()) {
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
        None,
        gate,
        stage_reach.as_ref(),
        admission,
        window,
    );
    // One chart walk per layer this pass fills.
    let mut charts = window.layer_charts();
    consume_in_order(
        &source,
        lightmap_control.governor(),
        items.len(),
        window.limit(admission.share()),
        |item, partition| {
            // Permitted for the same reason as the compose pass's consumer.
            let _permit = lightmap_control.governor().enter();
            #[cfg(test)]
            if let Some(hook) = &window.hooks.in_consume {
                hook(item);
            }
            let (_, light) = items.get(item);
            shadowmask.consume_partition(
                layer_lights[light].source_index,
                &partition,
                !window.skips_consume(&partition),
                shared,
                &mut charts,
            );
        },
        #[cfg(test)]
        window.probe.clone(),
    );
}
