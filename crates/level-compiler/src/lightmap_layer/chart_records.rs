// Chart-relative partition payload: per-chart texel records and tile verdicts, their
// cache codec, and the remap through current placement into an atlas-layer partition.
// See: context/lib/build_pipeline.md §Build Cache (Lightmap — per-light, per-atlas-layer partitions)

use super::{LayerTexel, LightmapLayer, SharedAtlas, atlas_layer_count};
use crate::chart_raster::{chart_interior_dims, chart_texel_world_position};
use crate::geometry::StableFaceId;
use crate::lightmap_bake::{
    Chart, contribution_covers_shadowmask, light_contribution_and_direction,
};
use crate::map_data::MapLight;

/// A shaft-cull tile the walk never tested: no covered texel of it traced.
pub(crate) const TILE_UNTESTED: u8 = 0;
/// A tile the shaft cull proved clear: its texels store the clear value.
pub(crate) const TILE_CLEAR: u8 = 1;
/// A tile the shaft cull could not clear: its texels traced.
pub(crate) const TILE_BLOCKED: u8 = 2;

/// One reached texel of a chart: its chart-interior index (`ty * width +
/// tx`, row-major whatever the placement's orientation) and its raw
/// visibility. A texel is reached when the light has a direct term there at
/// some intensity and colour (`lightmap_bake::light_texel_reached`), so no
/// record depends on either.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct ChartTexel {
    pub(crate) local: u32,
    pub(crate) raw_visibility: f32,
}

const _: () = assert!(std::mem::size_of::<ChartTexel>() == 8);

/// One `(light, chart)` walk's output: its reached texels in ascending
/// `local` order, and the verdict of each shaft-cull tile (empty when the
/// walk built no shaft test). The verdicts steer a later diff, never a
/// stored value: a copied texel keeps the value its tile's verdict gave.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct ChartRecords {
    pub(crate) texels: Vec<ChartTexel>,
    pub(crate) tiles: Vec<u8>,
}

/// One chart's records in a partition entry, beside its identity and frame.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct StoredChart {
    pub(crate) id: StableFaceId,
    pub(crate) frame: u128,
    pub(crate) records: ChartRecords,
}

/// The digest of everything a chart's texel positions, normals and seeds
/// read: its world frame, UV rect, texel extent and parent-grid window. No
/// placement and no cell: those never reach a stored value.
pub(crate) fn chart_frame_digest(chart: &Chart) -> u128 {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"postretro lightmap chart frame v1\0");
    for v in [chart.origin, chart.u_axis, chart.v_axis, chart.normal] {
        for c in v.to_array() {
            hasher.update(&c.to_le_bytes());
        }
    }
    for c in chart.uv_min.into_iter().chain(chart.uv_extent) {
        hasher.update(&c.to_le_bytes());
    }
    hasher.update(&chart.width_texels.to_le_bytes());
    hasher.update(&chart.height_texels.to_le_bytes());
    match chart.window {
        Some(window) => {
            hasher.update(&[1]);
            for c in window.grid_uv_min.into_iter().chain(window.grid_uv_extent) {
                hasher.update(&c.to_le_bytes());
            }
            for t in window.grid_interior.into_iter().chain(window.origin) {
                hasher.update(&t.to_le_bytes());
            }
        }
        None => {
            hasher.update(&[0]);
        }
    }
    u128::from_le_bytes(
        hasher.finalize().as_bytes()[..16]
            .try_into()
            .expect("16 bytes"),
    )
}

/// Interior texels of a chart, zero for a degenerate chart, which walks none.
pub(crate) fn chart_texel_count(chart: &Chart) -> u32 {
    if chart.uv_extent[0] <= 0.0 || chart.uv_extent[1] <= 0.0 {
        return 0;
    }
    let (w, h) = chart_interior_dims(chart);
    (w * h) as u32
}

/// Shaft-cull tiles over a chart's interior, as the walk numbers them.
pub(crate) fn chart_tile_count(chart: &Chart) -> usize {
    let (w, h) = chart_interior_dims(chart);
    let edge = super::shaft_cull::SHAFT_TILE_TEXELS;
    (((w + edge - 1) / edge) * ((h + edge - 1) / edge)) as usize
}

/// Serialize a partition's charts: a chart count, then per chart its id,
/// frame digest, tile and texel counts, the tile bytes and the texel
/// records. Native endian, like every compiler-internal payload.
pub(crate) fn encode_partition(charts: &[StoredChart]) -> Vec<u8> {
    let records: usize = charts
        .iter()
        .map(|c| 48 + c.records.tiles.len() + 8 * c.records.texels.len())
        .sum();
    let mut out = Vec::with_capacity(4 + records);
    out.extend_from_slice(&(charts.len() as u32).to_ne_bytes());
    for chart in charts {
        out.extend_from_slice(&chart.id.geometry.to_ne_bytes());
        out.extend_from_slice(&chart.id.variant.to_ne_bytes());
        out.extend_from_slice(&chart.frame.to_ne_bytes());
        out.extend_from_slice(&(chart.records.tiles.len() as u32).to_ne_bytes());
        out.extend_from_slice(&(chart.records.texels.len() as u32).to_ne_bytes());
        out.extend_from_slice(&chart.records.tiles);
        out.extend_from_slice(bytemuck::cast_slice(&chart.records.texels));
    }
    out
}

/// A little cursor over a payload; every read fails soft on truncation.
struct Reader<'a> {
    bytes: &'a [u8],
}

impl<'a> Reader<'a> {
    fn take(&mut self, len: usize) -> Option<&'a [u8]> {
        if self.bytes.len() < len {
            return None;
        }
        let (head, rest) = self.bytes.split_at(len);
        self.bytes = rest;
        Some(head)
    }

    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_ne_bytes(self.take(4)?.try_into().ok()?))
    }

    fn u64(&mut self) -> Option<u64> {
        Some(u64::from_ne_bytes(self.take(8)?.try_into().ok()?))
    }

    fn u128(&mut self) -> Option<u128> {
        Some(u128::from_ne_bytes(self.take(16)?.try_into().ok()?))
    }
}

/// Decode a partition payload; `None` on any truncation, trailing bytes, an
/// unsorted or out-of-range record or a visibility outside `0..=1` (NaN
/// stays legal: the bake can store it). The caller still checks each
/// chart against the chart it expects there.
pub(crate) fn decode_partition(bytes: &[u8]) -> Option<Vec<StoredChart>> {
    let mut reader = Reader { bytes };
    let count = reader.u32()? as usize;
    let mut charts = Vec::with_capacity(count.min(bytes.len() / 48));
    for _ in 0..count {
        let geometry = reader.u128()?;
        let variant = reader.u64()?;
        let frame = reader.u128()?;
        let tiles = reader.u32()? as usize;
        let texels = reader.u32()? as usize;
        let tile_bytes = reader.take(tiles)?.to_vec();
        let texel_bytes = reader.take(texels.checked_mul(8)?)?;
        let texels: Vec<ChartTexel> = bytemuck::pod_collect_to_vec(texel_bytes);
        let ordered = texels.windows(2).all(|pair| pair[0].local < pair[1].local);
        let valid = texels.iter().all(|t| {
            let v = t.raw_visibility;
            v.is_nan() || (0.0..=1.0).contains(&v)
        });
        if !ordered || !valid || tile_bytes.iter().any(|&t| t > TILE_BLOCKED) {
            return None;
        }
        charts.push(StoredChart {
            id: StableFaceId { geometry, variant },
            frame,
            records: ChartRecords {
                texels,
                tiles: tile_bytes,
            },
        });
    }
    reader.bytes.is_empty().then_some(charts)
}

/// Whether `records` fits chart `chart`: every texel inside its interior,
/// and either no tile verdicts or one per shaft tile.
pub(crate) fn records_fit(records: &ChartRecords, chart: &Chart, tile_count: usize) -> bool {
    let texels = chart_texel_count(chart);
    records.texels.last().is_none_or(|t| t.local < texels)
        && (records.tiles.is_empty() || records.tiles.len() == tile_count)
}

/// Append chart `face_idx`'s records to `out` as atlas-layer texels: each
/// texel's chart-interior index mapped through the chart's current
/// placement, kept only where `light`'s current colour and intensity cover
/// it, exactly the bake's record test. The walk's order is kept; the caller
/// sorts the assembled layer.
pub(crate) fn remap_chart(
    light: &MapLight,
    atlas: &SharedAtlas<'_>,
    face_idx: usize,
    records: &[ChartTexel],
    out: &mut Vec<LayerTexel>,
) {
    let chart = &atlas.charts[face_idx];
    let placement = &atlas.placements[face_idx];
    let (width, _) = chart_interior_dims(chart);
    for texel in records {
        let (tx, ty) = (texel.local as i32 % width, texel.local as i32 / width);
        let world_p = chart_texel_world_position(chart, tx, ty);
        let (contribution, _) = light_contribution_and_direction(light, world_p, chart.normal);
        if !contribution_covers_shadowmask(contribution.length_squared()) {
            continue;
        }
        let (x, y) = placement.interior_texel(tx, ty);
        out.push(LayerTexel {
            idx: y as u32 * atlas.atlas_width + x as u32,
            raw_visibility: texel.raw_visibility,
        });
    }
}

/// An atlas-layer partition for `target_layer` from per-chart records.
///
/// The texels are reserved once at the charts' summed record count, the most
/// the remap keeps, so the partition never grows beside its source records:
/// a doubling `Vec`'s last move holds its old block and one twice that, up
/// to 24 bytes per record beside the source's 8, past the window's charge
/// (`window_admission`, `PARTITION_BYTES_PER_TEXEL`). Only capacity
/// changes; the texels and their order do not.
pub(crate) fn assemble_layer<'r>(
    light: &MapLight,
    atlas: &SharedAtlas<'_>,
    target_layer: u32,
    charts: impl Iterator<Item = (usize, &'r [ChartTexel])> + Clone,
) -> LightmapLayer {
    let records = charts.clone().map(|(_, records)| records.len()).sum();
    let mut texels = Vec::with_capacity(records);
    for (face_idx, records) in charts {
        remap_chart(light, atlas, face_idx, records, &mut texels);
    }
    texels.sort_unstable_by_key(|texel| texel.idx);
    LightmapLayer {
        atlas_width: atlas.atlas_width,
        atlas_height: atlas.atlas_height,
        layer_count: atlas_layer_count(atlas),
        target_layer,
        texels,
    }
}
