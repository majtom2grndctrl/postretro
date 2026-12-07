// The streamed lightmap and mask pools as memory pool rows: slot-aligned live, the
// spare layer apart, mandatory, free whole layers and band headroom, in physical bytes.
// See: context/lib/rendering_pipeline.md §12 (Memory Accounting)

use postretro_memory::{
    Amount, Family, HighWater, HighWaterRead, LayerRoom, Pool, PoolId, PoolPart, PoolRoom, PoolRow,
};
use postretro_render_cpu::lightmap_pool::PoolKind;

use super::LightmapStreamState;

/// Why the layers row's mandatory figure is absent before the first accepted
/// drain batch: the controller's targets arrive with its batches, so until
/// then the model holds no mandatory set, and 0 would read as an empty one.
const NO_TARGETS_YET: &str = "no drain batch has been accepted yet: the lightmap controller's \
                              mandatory targets arrive with its batches";

/// One pool's peaks since the last window snapshot: placed texels, and the
/// bytes of its live and retiring generations together.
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
                .observe(self.model.pool(kind).occupancy().live_texels);
            peaks
                .footprint
                .observe(generation.live.bytes() + generation.retiring_bytes());
        }
    }

    /// Each pool with a generation as two rows, its usable layers and its
    /// spare, the retiring generation apart. Mandatory prices the mandatory
    /// targets' halves at their slots, resident or not.
    pub(crate) fn pool_rows(&self, read: HighWaterRead) -> Vec<Pool> {
        PoolKind::ALL
            .into_iter()
            .filter_map(|kind| self.pool_row(kind, read))
            .collect()
    }

    fn pool_row(&self, kind: PoolKind, read: HighWaterRead) -> Option<Pool> {
        let generation = self.pools[kind].as_ref()?;
        let pool = self.model.pool(kind);
        let peaks = &self.high_water[kind];
        // Before the reads below: a take returns the peak since this baseline.
        let high_water_since = peaks.footprint.since();
        let active = generation.live.bytes();
        let retiring = generation.retiring_bytes();
        let array_layers = generation.live.array_layers();
        let layer_bytes = active / u64::from(array_layers.max(1));
        // The texture holds the model's usable layers plus the spare. Should
        // the two disagree, the spare cannot be told from the usable layers:
        // the layers row takes the whole generation, so the rows still sum
        // to it, and the spare row says why it holds nothing.
        let spare_bytes = match active.checked_sub(u64::from(pool.layers()) * layer_bytes) {
            Some(spare) if array_layers == pool.layers() + 1 => Ok(spare),
            _ => Err(format!(
                "the pool model counts {} usable layers but the pool texture holds {array_layers} \
                 array layers, so the spare layer cannot be priced apart",
                pool.layers()
            )),
        };
        let usable = active - spare_bytes.as_ref().copied().unwrap_or_default();
        let occupancy = pool.occupancy();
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
        let layers = PoolRow {
            part: PoolPart::Layers,
            capacity_bytes: usable,
            live_bytes: live,
            reserved_bytes: 0,
            mandatory,
            high_water_bytes: bytes(peak).min(usable).max(live),
            room: PoolRoom::Layers(LayerRoom {
                layers: pool.layers(),
                layer_bytes,
                free_whole_layers: occupancy.free_whole_layers,
                free_whole_layer_bytes: u64::from(occupancy.free_whole_layers) * layer_bytes,
                held_room_bytes: bytes(occupancy.held_texels),
                band_headroom_bytes: bytes(occupancy.band_headroom_texels),
            }),
        };
        let spare = PoolRow {
            part: PoolPart::Spare,
            capacity_bytes: spare_bytes.as_ref().copied().unwrap_or_default(),
            live_bytes: 0,
            reserved_bytes: 0,
            // The spare holds no placement, so no mandatory set reaches it.
            mandatory: match spare_bytes {
                Ok(_) => Amount::Bytes(0),
                Err(reason) => Amount::Unavailable { reason },
            },
            high_water_bytes: 0,
            room: PoolRoom::Spare,
        };
        Some(Pool {
            pool: match kind {
                PoolKind::Lightmap => PoolId::Lightmap,
                PoolKind::Mask => PoolId::LightmapMask,
            },
            family: Family::Lightmap,
            rows: vec![layers, spare],
            retiring_bytes: retiring,
            footprint_high_water_bytes: peaks.footprint.read(read, active + retiring),
            high_water_since,
        })
    }
}
