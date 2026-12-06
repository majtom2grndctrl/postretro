// The lightmap close's unit: one cell block's rect of a folded bake layer, dilated and encoded alone.
// See: context/lib/build_pipeline.md §Compiler pipeline (step 12, Fused walk)

use glam::Vec3;

use super::encode::{encode_direction_plane, encode_irradiance_plane};
use super::{CellBlock, CompositedAtlas};
use crate::governor::Governor;

/// Cut `block`'s rect out of a folded, undilated bake-layer plane, or a
/// zeroed rect for a layer no light lit (`None`). Dilating and encoding the
/// rect alone yields the bytes the whole-plane close slices out of that
/// block (`BlockSectionBuilder::push_layer`), for two reasons:
///
/// - **Dilation stays inside the block.** Coverage is exactly each chart's
///   interior rect (`for_each_chart_interior_texel`), inset by
///   `CHART_PADDING_TEXELS` (2) inside its placed padded rect. Dilation runs
///   that many passes, each reading only the previous pass's covered texels
///   through 8-neighbours, so pass `n` fills texels within Chebyshev distance
///   `n` of an interior: inside that chart's padded rect. Padded rects never
///   overlap (MaxRects carves each placed footprint from the free space,
///   `MaxRects::carve`) and every chart's padded rect lies inside its cell
///   block, and blocks never overlap in a layer. So a texel of this block
///   reads, in any pass, only covered texels of its own chart; a neighbour
///   outside the block is never covered when read, and skipping it as out of
///   bounds changes no sum. Each neighbour sum keeps its fixed `(outer,
///   inner)` order, so every float sums as on the whole plane.
/// - **The block is the encode unit.** Block origins and extents are
///   multiples of `lcm(4, direction_texel_scale)` (`block_alignment`), so the
///   rect's 4×4 BC6H blocks and its direction-reduction cells are exactly the
///   plane's, each encoded alone, and each cell's `transposed` flag is read
///   at the same texel.
pub(crate) fn block_rect(plane: Option<&CompositedAtlas>, block: &CellBlock) -> CompositedAtlas {
    let Some(plane) = plane else {
        return CompositedAtlas::zeroed(block.width, block.height, 1);
    };
    debug_assert_eq!(plane.layer_count, 1);
    debug_assert!(block.x + block.width <= plane.atlas_width);
    debug_assert!(block.y + block.height <= plane.atlas_height);
    let texels = block.width as usize * block.height as usize;
    let mut rect = CompositedAtlas {
        irradiance: Vec::with_capacity(texels * 4),
        direction: Vec::with_capacity(texels),
        coverage: Vec::with_capacity(texels),
        transposed: Vec::with_capacity(texels),
        atlas_width: block.width,
        atlas_height: block.height,
        layer_count: 1,
    };
    let row = block.width as usize;
    for y in block.y..block.y + block.height {
        let start = y as usize * plane.atlas_width as usize + block.x as usize;
        rect.irradiance
            .extend_from_slice(&plane.irradiance[start * 4..(start + row) * 4]);
        rect.direction
            .extend_from_slice(&plane.direction[start..start + row]);
        rect.coverage
            .extend_from_slice(&plane.coverage[start..start + row]);
        rect.transposed
            .extend_from_slice(&plane.transposed[start..start + row]);
    }
    rect
}

/// Dilate a block rect in place and encode it: its raw irradiance plane
/// (BC6H, or RGBA16F when `uncompressed_irradiance`) and its Rg8 direction
/// plane at `direction_texel_scale`, each already the block's own extent.
///
/// Called holding no permit: dilation and the direction encode are one CPU
/// phase under a `governor` permit, and BC6H block rows encode in parallel
/// bands on the current rayon pool, each under a permit, so `-j` bounds
/// them. The bytes equal a serial close's at any worker count.
pub(crate) fn dilate_and_encode_block(
    rect: &mut CompositedAtlas,
    uncompressed_irradiance: bool,
    direction_texel_scale: u32,
    governor: &Governor,
) -> (Vec<u8>, Vec<u8>) {
    let direction = {
        let _permit = governor.enter();
        rect.dilate();
        encode_direction_plane(rect, direction_texel_scale)
    };
    let irradiance = if uncompressed_irradiance {
        let _permit = governor.enter();
        encode_irradiance_plane(rect, true)
    } else {
        crate::bc6h::encode_bc6h_rgb_from_f32_rgba_parallel(
            &rect.irradiance,
            rect.atlas_width,
            rect.atlas_height,
            || governor.enter(),
        )
    };
    (irradiance, direction)
}

/// Bytes per texel of a block rect ([`block_rect`]): irradiance RGBA f32,
/// direction, coverage and transposed.
const RECT_BYTES_PER_TEXEL: u64 = 16 + std::mem::size_of::<Vec3>() as u64 + 1 + 1;
/// One dilation pass's snapshots of a rect: coverage, irradiance, direction.
const DILATION_SNAPSHOT_BYTES_PER_TEXEL: u64 = 1 + 16 + std::mem::size_of::<Vec3>() as u64;

/// The most heap one block's close holds at once above what it found:
/// whichever phase is largest of the rect beside one dilation pass's
/// snapshots, the rect beside its encode outputs and the direction
/// reduction's scratch, and the stored planes being coded (a zstd buffer of
/// `compress_bound` beside its shrunk copy). Exact Vec capacities, so an
/// upper bound on what the counting allocator sees; zstd's own C context is
/// outside it (`StageCache::stream_buffer_bytes` prices that kind of cost
/// where it streams), as are the chart dump's staged copies, a diagnostic.
pub(crate) fn block_close_scratch_bytes(
    block: &CellBlock,
    uncompressed_irradiance: bool,
    direction_texel_scale: u32,
) -> u64 {
    let (width, height) = (u64::from(block.width), u64::from(block.height));
    let texels = width * height;
    let scale = u64::from(direction_texel_scale.max(1));
    let reduced = (width / scale) * (height / scale);
    let irradiance = if uncompressed_irradiance {
        8 * texels
    } else {
        texels
    };
    let rg8 = 2 * reduced;
    // The reduction's Vec3 and coverage outputs live beside the Rg8 it codes.
    let reduction = if scale == 1 {
        0
    } else {
        reduced * (std::mem::size_of::<Vec3>() as u64 + 1)
    };
    let rect = RECT_BYTES_PER_TEXEL * texels;
    let dilating = rect + DILATION_SNAPSHOT_BYTES_PER_TEXEL * texels;
    let encoding = rect + irradiance + reduction + rg8;
    let coding_irradiance = irradiance + rg8 + 2 * stored_bound(irradiance);
    let coding_direction = stored_bound(irradiance) + rg8 + 2 * stored_bound(rg8);
    dilating
        .max(encoding)
        .max(coding_irradiance)
        .max(coding_direction)
}

/// The largest stored form of a `raw`-byte plane under any codec: zstd's
/// worst-case output, which a raw plane never passes.
pub(crate) fn stored_bound(raw: u64) -> u64 {
    zstd::compress_bound(raw as usize) as u64
}
