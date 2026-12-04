// Cut faces' bake-layer spans, and the layers a missed layer drags into the fill through them.
// See: context/lib/build_pipeline.md §Build Cache (ShadowmaskAtlas — per-layer output)

use super::layer_memo::ShadowmaskLayerHit;
use crate::lightmap_bake::CutParent;
use crate::lightmap_layer::SharedAtlas;

/// The bake layers each cut face's sub-faces sit on, ascending.
pub(super) fn cut_layers(cut: &CutParent, shared: &SharedAtlas<'_>) -> Vec<u32> {
    let mut layers: Vec<u32> = cut
        .faces
        .clone()
        .map(|face| shared.placements[face].layer)
        .collect();
    layers.sort_unstable();
    layers.dedup();
    layers
}

/// Drop the hit of every layer joined to a missed layer through cut faces,
/// transitively, so the fill bakes each such layer whole.
pub(super) fn bake_cut_spans_with_a_miss(
    hits: &mut [Option<ShadowmaskLayerHit>],
    cut_parents: &[CutParent],
    shared: &SharedAtlas<'_>,
) {
    let mut baked: Vec<bool> = hits.iter().map(Option::is_none).collect();
    let spans: Vec<Vec<u32>> = cut_parents
        .iter()
        .map(|cut| cut_layers(cut, shared))
        .collect();
    loop {
        let mut grew = false;
        for span in &spans {
            if span.iter().any(|&layer| baked[layer as usize])
                && span.iter().any(|&layer| !baked[layer as usize])
            {
                for &layer in span {
                    baked[layer as usize] = true;
                }
                grew = true;
            }
        }
        if !grew {
            break;
        }
    }
    for (hit, baked) in hits.iter_mut().zip(&baked) {
        if *baked {
            *hit = None;
        }
    }
    log::info!(
        "[cache] shadowmask layer: {} of {} layer(s) hit",
        hits.iter().filter(|hit| hit.is_some()).count(),
        hits.len()
    );
}
