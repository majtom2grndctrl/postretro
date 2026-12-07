// The streamed lightmap and mask pools as memory pool rows: slot-aligned live, the
// spare layer apart, mandatory, free whole layers and band headroom, in physical bytes.
// See: context/lib/rendering_pipeline.md §12 (Memory Accounting)

use postretro_memory::{
    Amount, Family, HighWater, HighWaterRead, LayerRoom, Pool, PoolId, PoolPart, PoolRoom, PoolRow,
};
use postretro_render_cpu::lightmap_pool::PoolKind;

use super::LightmapStreamState;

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
        let active = generation.live.bytes();
        let retiring = generation.retiring_bytes();
        let array_layers = generation.live.array_layers();
        debug_assert_eq!(array_layers, pool.layers() + 1, "layers plus the spare");
        let layer_bytes = active / u64::from(array_layers.max(1));
        let occupancy = pool.occupancy();
        let bytes = |texels| texel_bytes(texels, occupancy.layer_texels, layer_bytes);
        let usable = u64::from(pool.layers()) * layer_bytes;
        let live = bytes(occupancy.live_texels).min(usable);
        let peak = peaks.live_texels.read(read, occupancy.live_texels);
        let layers = PoolRow {
            part: PoolPart::Layers,
            capacity_bytes: usable,
            live_bytes: live,
            reserved_bytes: 0,
            mandatory: Amount::Bytes(
                i64::try_from(bytes(self.model.mandatory_texels(kind))).unwrap_or(i64::MAX),
            ),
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
            capacity_bytes: active - usable,
            live_bytes: 0,
            reserved_bytes: 0,
            mandatory: Amount::Bytes(0),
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
        })
    }
}
