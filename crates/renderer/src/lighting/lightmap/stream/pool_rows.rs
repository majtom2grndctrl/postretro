// The streamed lightmap and mask pools as memory pool rows: slot-aligned live, the
// spare layer apart, mandatory, free whole layers and band headroom, in physical bytes.
// See: context/lib/rendering_pipeline.md §12 (Memory Accounting)

use postretro_memory::{
    Amount, Family, HighWater, HighWaterRead, LayerRoom, Pool, PoolId, PoolPart, PoolRoom, PoolRow,
};
use postretro_render_cpu::lightmap_pool::PoolKind;

use super::LightmapStreamState;
use super::textures::PoolGeneration;

/// Why the layers row's mandatory figure is absent before the first accepted
/// drain batch: the controller's targets arrive with its batches, so until
/// then the model holds no mandatory set, and 0 would read as an empty one.
const NO_TARGETS_YET: &str = "no drain batch has been accepted yet: the lightmap controller's \
                              mandatory targets arrive with its batches";

/// One pool's peaks since the last window snapshot: placed texels, and the
/// bytes of its live, growing and retiring generations together.
#[derive(Debug, Default)]
pub(super) struct PoolPeaks {
    live_texels: HighWater,
    footprint: HighWater,
}

/// `texels` of a layer of `layer_texels` texels and `layer_bytes` bytes, in
/// bytes. Placements are slot-aligned to whole format blocks, so this is
/// exact for any one of them.
fn texel_bytes(texels: u64, layer_texels: u64, layer_bytes: u64) -> u64 {
    let bytes = u128::from(texels) * u128::from(layer_bytes) / u128::from(layer_texels.max(1));
    u64::try_from(bytes).unwrap_or(u64::MAX)
}

/// A pool texture's bytes as the model's usable layers and the spare.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct LayerSplit {
    /// One array layer: the texture's bytes over its array layers.
    pub(super) layer_bytes: u64,
    /// The model's usable layers, never more than the texture holds.
    pub(super) usable_bytes: u64,
    /// `None` when the texture's array layers are not the model's usable
    /// layers plus one: which layer is the spare is then unknown.
    pub(super) spare_bytes: Option<u64>,
}

/// Splits `active` bytes in `array_layers` layers by the model's
/// `model_layers` usable ones. The texture holds those plus the spare; the
/// spare takes what the usable layers leave. Should the two disagree (a bug
/// the caller's debug assertion names), the usable layers are the model's,
/// priced in the texture's layer bytes and capped at what the texture holds,
/// and no spare is reported: neither a stand-in 0 nor the rest folded into the layers row,
/// which a reader would count as free room. The ledger's texture row still
/// holds every byte.
pub(super) fn layer_split(active: u64, array_layers: u32, model_layers: u32) -> LayerSplit {
    let layer_bytes = active / u64::from(array_layers.max(1));
    let model_bytes = u64::from(model_layers).saturating_mul(layer_bytes);
    if Some(array_layers) == model_layers.checked_add(1) {
        // `active` holds at least `array_layers` whole layers, so this never
        // underflows; the spare also takes any remainder of the division.
        LayerSplit {
            layer_bytes,
            usable_bytes: model_bytes,
            spare_bytes: Some(active - model_bytes),
        }
    } else {
        LayerSplit {
            layer_bytes,
            usable_bytes: model_bytes.min(active),
            spare_bytes: None,
        }
    }
}

impl LightmapStreamState {
    /// Raise each pool's peaks to what it holds now: atomic maxima over
    /// both pools, so upkeep allocates nothing.
    pub(super) fn observe_pool_high_water(&self) {
        for kind in PoolKind::ALL {
            let Some(generation) = self.pools[kind].as_ref() else {
                continue;
            };
            let peaks = &self.high_water[kind];
            peaks
                .live_texels
                .observe(self.model.occupancy(kind).live_texels);
            peaks
                .footprint
                .observe(self.footprint_bytes(kind, generation));
        }
    }

    /// Bytes `kind`'s generations hold together: live, growing and retiring.
    fn footprint_bytes(&self, kind: PoolKind, generation: &PoolGeneration) -> u64 {
        generation.live.bytes()
            + self.counters.growing_pool_bytes[kind]
            + generation.retiring_bytes()
    }

    /// Each pool with a generation as two rows, its usable layers and its
    /// spare, the retiring generation apart. A growing pool's rows read its
    /// live generation, the texture bound now; its footprint holds the
    /// growing generation too. Mandatory prices the mandatory
    /// targets' halves at their slots, resident or not. A texture whose array
    /// layers disagree with the model's gives the layers row alone
    /// ([`layer_split`]).
    pub(crate) fn pool_rows(&self, read: HighWaterRead) -> Vec<Pool> {
        PoolKind::ALL
            .into_iter()
            .filter_map(|kind| self.pool_row(kind, read))
            .collect()
    }

    fn pool_row(&self, kind: PoolKind, read: HighWaterRead) -> Option<Pool> {
        let generation = self.pools[kind].as_ref()?;
        // The live generation's layers: a growing pool's model already holds
        // the grown count, and its texture does not until the swap.
        let model_layers = self.model.live_layers(kind);
        let peaks = &self.high_water[kind];
        // Before the reads below: a take returns the peak since this baseline.
        let high_water_since = peaks.footprint.since();
        let active = generation.live.bytes();
        let retiring = generation.retiring_bytes();
        let array_layers = generation.live.array_layers();
        debug_assert_eq!(
            Some(array_layers),
            model_layers.checked_add(1),
            "{kind:?} pool texture: the model's usable layers plus the spare"
        );
        let LayerSplit {
            layer_bytes,
            usable_bytes: usable,
            spare_bytes,
        } = layer_split(active, array_layers, model_layers);
        let occupancy = self.model.occupancy(kind);
        let bytes = |texels| texel_bytes(texels, occupancy.layer_texels, layer_bytes);
        let live = bytes(occupancy.live_texels).min(usable);
        let peak = peaks.live_texels.read(read, occupancy.live_texels);
        let mandatory = if self.generation == 0 {
            Amount::Unavailable {
                reason: NO_TARGETS_YET.to_owned(),
            }
        } else {
            Amount::Bytes(
                i64::try_from(bytes(self.model.mandatory_texels(kind))).unwrap_or(i64::MAX),
            )
        };
        // The room the row's capacity can hold. When texture and model agree
        // these caps never bind; when they disagree the model's room can run
        // past the capped capacity, which a reader would take as free bytes.
        let room = usable.saturating_sub(live);
        let row_layers = u32::try_from(usable / layer_bytes.max(1)).unwrap_or(u32::MAX);
        let free_whole_layers = occupancy
            .free_whole_layers
            .min(u32::try_from(room / layer_bytes.max(1)).unwrap_or(u32::MAX));
        let layers = PoolRow {
            part: PoolPart::Layers,
            capacity_bytes: usable,
            live_bytes: live,
            reserved_bytes: 0,
            mandatory,
            high_water_bytes: bytes(peak).min(usable).max(live),
            room: PoolRoom::Layers(LayerRoom {
                layers: model_layers.min(row_layers),
                layer_bytes,
                free_whole_layers,
                free_whole_layer_bytes: u64::from(free_whole_layers) * layer_bytes,
                held_room_bytes: bytes(occupancy.held_texels).min(room),
                band_headroom_bytes: bytes(occupancy.band_headroom_texels).min(room),
            }),
        };
        let spare = spare_bytes.map(|capacity_bytes| PoolRow {
            part: PoolPart::Spare,
            capacity_bytes,
            live_bytes: 0,
            reserved_bytes: 0,
            // The spare holds no placement, so no mandatory set reaches it.
            mandatory: Amount::Bytes(0),
            high_water_bytes: 0,
            room: PoolRoom::Spare,
        });
        Some(Pool {
            pool: match kind {
                PoolKind::Lightmap => PoolId::Lightmap,
                PoolKind::Mask => PoolId::LightmapMask,
            },
            family: Family::Lightmap,
            rows: std::iter::once(layers).chain(spare).collect(),
            retiring_bytes: retiring,
            footprint_high_water_bytes: peaks
                .footprint
                .read(read, self.footprint_bytes(kind, generation)),
            high_water_since,
        })
    }
}
