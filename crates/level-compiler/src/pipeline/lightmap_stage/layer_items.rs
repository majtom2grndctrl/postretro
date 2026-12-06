// The fused walk's (layer, light) items in fold order, and the per-item layer hashes in that order.
// See: context/lib/build_pipeline.md §Build Cache

use crate::lightmap_layer;

/// Layer-major work: every (layer, light) pair, indexed without a
/// layer-by-light allocation, or a listed subset. A list is layer-major and
/// in light order within each layer, the fold order: a layer memo serves
/// some layers whole, and the re-read pass after a section memo hit reads
/// only what the shadowmask and the mover gate still need.
#[derive(Clone, Copy)]
pub(super) struct LayerItems<'a> {
    layers: u32,
    lights: usize,
    listed: Option<&'a [(u32, usize)]>,
}

impl<'a> LayerItems<'a> {
    pub(super) fn all(layers: u32, lights: usize) -> Self {
        Self {
            layers,
            lights,
            listed: None,
        }
    }

    pub(super) fn listed(listed: &'a [(u32, usize)]) -> Self {
        debug_assert!(listed.windows(2).all(|pair| pair[0] < pair[1]));
        Self {
            layers: 0,
            lights: 0,
            listed: Some(listed),
        }
    }

    pub(super) fn len(self) -> usize {
        match self.listed {
            Some(listed) => listed.len(),
            None => (self.layers as usize)
                .checked_mul(self.lights)
                .expect("admitted partition count fits address space"),
        }
    }

    pub(super) fn get(self, item: usize) -> (u32, usize) {
        assert!(item < self.len());
        match self.listed {
            Some(listed) => listed[item],
            None => ((item / self.lights) as u32, item % self.lights),
        }
    }
}

/// Per-item layer hashes in layer-major order, the order the section memo key
/// folds in, produced lazily without materializing a hash matrix. Tests compare
/// it against a dense layer-major hash of every item.
pub(super) fn layer_hashes(
    prefixes: &[blake3::Hasher],
    layer_count: u32,
) -> impl ExactSizeIterator<Item = [u8; 32]> + '_ {
    let items = LayerItems::all(layer_count, prefixes.len());
    (0..items.len()).map(move |item| {
        let (layer, light) = items.get(item);
        lightmap_layer::LayerKeyContext::layer_hash(&prefixes[light], layer)
    })
}
