// Cut faces' bake-layer spans and the cut groups they join layers into: one closure, read by
// the per-layer memo keys and by the fill, which bakes any group holding a missed layer whole.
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

/// Each bake layer's cut group: the layers joined to it through cut faces,
/// transitively. A layer no cut face spans past is a group of its own.
pub(super) struct CutGroups {
    /// Each layer's group, by group index.
    group_of: Vec<usize>,
    /// Each group's layers, ascending; groups ordered by their least layer.
    members: Vec<Vec<u32>>,
}

impl CutGroups {
    pub(super) fn new(cut_parents: &[CutParent], shared: &SharedAtlas<'_>, layers: u32) -> Self {
        // Union-find whose root is each set's least layer.
        let mut parent: Vec<u32> = (0..layers).collect();
        fn root(parent: &mut [u32], mut layer: u32) -> u32 {
            while parent[layer as usize] != layer {
                let up = parent[parent[layer as usize] as usize];
                parent[layer as usize] = up;
                layer = up;
            }
            layer
        }
        for cut in cut_parents {
            let span = cut_layers(cut, shared);
            for pair in span.windows(2) {
                let (a, b) = (root(&mut parent, pair[0]), root(&mut parent, pair[1]));
                parent[a.max(b) as usize] = a.min(b);
            }
        }
        let mut group_of = vec![usize::MAX; layers as usize];
        let mut members: Vec<Vec<u32>> = Vec::new();
        let mut group_of_root = vec![usize::MAX; layers as usize];
        for layer in 0..layers {
            let top = root(&mut parent, layer) as usize;
            if group_of_root[top] == usize::MAX {
                group_of_root[top] = members.len();
                members.push(Vec::new());
            }
            group_of[layer as usize] = group_of_root[top];
            members[group_of_root[top]].push(layer);
        }
        Self { group_of, members }
    }

    /// Layer `layer`'s group index.
    pub(super) fn group(&self, layer: u32) -> usize {
        self.group_of[layer as usize]
    }

    /// Every group's layers, ascending, by group index.
    pub(super) fn groups(&self) -> &[Vec<u32>] {
        &self.members
    }
}

/// Drop the hit of every layer in a cut group holding a missed layer, so the
/// fill bakes each such group whole: a cut face's exact counts sum over
/// every layer it spans, so no cut is ever split between a memo and the
/// fill.
pub(super) fn bake_cut_groups_with_a_miss(
    hits: &mut [Option<ShadowmaskLayerHit>],
    groups: &CutGroups,
) {
    let probed: Vec<bool> = hits.iter().map(Option::is_some).collect();
    for members in groups.groups() {
        if members.iter().any(|&layer| hits[layer as usize].is_none()) {
            for &layer in members {
                hits[layer as usize] = None;
            }
        }
    }
    for (layer, (hit, probed)) in hits.iter().zip(probed).enumerate() {
        log::debug!(
            "[cache] shadowmask layer {layer}: memo {}",
            match (hit.is_some(), probed) {
                (true, _) => "hit",
                (false, true) => "hit, re-baked with its cut group",
                (false, false) => "miss",
            }
        );
    }
    log::info!(
        "[cache] shadowmask layer: {} of {} layer(s) hit",
        hits.iter().filter(|hit| hit.is_some()).count(),
        hits.len()
    );
}
