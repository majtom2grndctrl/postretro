// Cell-block lightmap fixtures shared by the lightmap unit tests and the
// renderer's pool GPU harnesses: an id-22 index, an optional id-42 index, and
// the all-resident payloads the loader would hand install.
// See: context/lib/testing_guide.md §4

use postretro_level_format::lightmap::{
    IRRADIANCE_FORMAT_RGBA16F, LIGHTMAP_POOL_LAYER_EDGE, LightmapBlock, LightmapBlockIndex,
    LightmapBlockPayload, LightmapHeader, LightmapMode, LightmapSection, f32_to_f16_bits,
};
use postretro_level_format::lightmap_pool::{PoolDemand, pool_layer_bytes};
use postretro_level_format::pool_window_cost::WindowedLightmapPools;
use postretro_level_format::shadowmask_atlas::{ShadowmaskAtlasSection, ShadowmaskBlockIndex};

use crate::render::gpu_test_harness::wgsl_function;

const LIGHTMAP_SAMPLE_WGSL: &str = include_str!("../../shaders/lightmap_sample.wgsl");
const FORWARD_WGSL: &str = include_str!("../../shaders/forward.wgsl");

pub(crate) struct BlockFixture {
    pub(crate) index: LightmapBlockIndex,
    pub(crate) shadowmask: Option<ShadowmaskBlockIndex>,
    pub(crate) payloads: Vec<LightmapBlockPayload>,
}

impl BlockFixture {
    /// The same blocks with each absent plane stored as id 42 stores it: no
    /// blob. `planes` holds one presence per block.
    pub(crate) fn with_planes(mut self, planes: &[[bool; 2]]) -> Self {
        let blocks: Vec<[Vec<u8>; 2]> = self
            .payloads
            .iter_mut()
            .zip(planes)
            .map(|(payload, stored)| {
                let groups = payload
                    .shadowmask
                    .as_mut()
                    .expect("the fixture keeps id 42");
                for (group, &stored) in groups.iter_mut().zip(stored) {
                    if !stored {
                        group.clear();
                    }
                }
                groups.clone()
            })
            .collect();
        let extents = self.index.records.iter().map(|r| (r.width, r.height));
        self.shadowmask =
            Some(ShadowmaskAtlasSection::whole_block(Vec::new(), blocks, extents).index());
        self
    }
}

/// forward.wgsl's block-table entry struct, spliced verbatim: a consumer
/// declares `lightmap_block_table` as `array<LightmapBlockEntry>`.
pub(crate) fn lightmap_block_entry_wgsl() -> String {
    crate::render::gpu_test_harness::wgsl_item(FORWARD_WGSL, "struct LightmapBlockEntry {")
        .to_string()
}

/// lightmap_sample.wgsl's block-table decode and shadowmask sampler, spliced
/// verbatim, after the table's entry struct. The consumer declares
/// `lightmap_block_table`, `shadowmask_atlas` and
/// `lightmap_filtering_sampler`.
pub(crate) fn lightmap_block_decode_wgsl() -> String {
    let consts = LIGHTMAP_SAMPLE_WGSL
        .lines()
        .filter(|line| line.starts_with("const LIGHTMAP_"))
        .map(str::to_string);
    let varyings = crate::render::gpu_test_harness::wgsl_item(
        LIGHTMAP_SAMPLE_WGSL,
        "struct LightmapBlockVaryings {",
    )
    .to_string();
    let functions = [
        "lightmap_address_offset",
        "lightmap_address_layer",
        "resolve_lightmap_block",
        "lightmap_unpack_extent",
        "lightmap_block_layer",
        "lightmap_block_resident",
        "lightmap_pool_uv",
        "sample_shadowmask_plane",
        "shadowmask_texel_offset",
        "sample_shadowmask_atlas",
    ]
    .map(|name| wgsl_function(LIGHTMAP_SAMPLE_WGSL, name).to_string());
    std::iter::once(lightmap_block_entry_wgsl())
        .chain(consts)
        .chain([varyings])
        .chain(functions)
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// Per-texel and per-BC-block contents of a fixture.
pub(crate) struct FixtureTexels<'a> {
    /// `(block, x, y)` → RGBA irradiance, stored as Rgba16Float.
    pub(crate) irradiance: &'a dyn Fn(usize, u32, u32) -> [f32; 4],
    /// `(block, direction x, direction y)` → Rg8 octahedral bytes.
    pub(crate) direction: &'a dyn Fn(usize, u32, u32) -> [u8; 2],
    /// `(block, mask slot, BC block x, BC block y)` → the slot's constant
    /// byte over that 4×4 BC block. `None` leaves id 42 out.
    pub(crate) shadowmask: Option<&'a dyn Fn(usize, u32, u32, u32) -> u8>,
}

/// Zero-valued texels with a shadowmask: shape-only fixtures.
pub(crate) fn zero_texels() -> FixtureTexels<'static> {
    FixtureTexels {
        irradiance: &|_, _, _| [0.0; 4],
        direction: &|_, _, _| [128, 255],
        shadowmask: Some(&|_, _, _, _| 255),
    }
}

/// A BC4 block whose every texel reads `value`: equal endpoints.
fn constant_bc4(value: u8) -> [u8; 8] {
    [value, value, 0, 0, 0, 0, 0, 0]
}

/// One BC5 plane at `width × height`, each 4×4 BC block constant:
/// `value(channel, bx, by)` for its two channels.
pub(crate) fn constant_bc5_plane(
    width: u32,
    height: u32,
    value: impl Fn(u32, u32, u32) -> u8,
) -> Vec<u8> {
    let mut plane = Vec::new();
    for by in 0..height / 4 {
        for bx in 0..width / 4 {
            plane.extend_from_slice(&constant_bc4(value(0, bx, by)));
            plane.extend_from_slice(&constant_bc4(value(1, bx, by)));
        }
    }
    plane
}

/// What sizes a pool of `demand` to a compiled bound.
pub(crate) fn pool_sizing(header: &LightmapHeader, demand: &PoolDemand) -> WindowedLightmapPools {
    WindowedLightmapPools {
        all_resident: demand
            .all_resident(LIGHTMAP_POOL_LAYER_EDGE)
            .expect("fixture blocks fit a layer"),
        layer_bytes: pool_layer_bytes(header).expect("fixtures store a pool's format"),
    }
}

/// Rgba16Float cell blocks of `extents` with `scale`-texel direction, built
/// through `LightmapSection` so the index's blob ranges are the ones the wire
/// format writes.
pub(crate) fn block_fixture(
    extents: &[(u32, u32)],
    scale: u32,
    texels: &FixtureTexels<'_>,
) -> BlockFixture {
    let blocks: Vec<LightmapBlock> = extents
        .iter()
        .enumerate()
        .map(|(block, &(width, height))| {
            let mut irradiance = Vec::with_capacity((width * height * 8) as usize);
            for y in 0..height {
                for x in 0..width {
                    for channel in (texels.irradiance)(block, x, y) {
                        irradiance.extend_from_slice(&f32_to_f16_bits(channel).to_le_bytes());
                    }
                }
            }
            let mut direction = Vec::new();
            for y in 0..height / scale {
                for x in 0..width / scale {
                    direction.extend_from_slice(&(texels.direction)(block, x, y));
                }
            }
            LightmapBlock {
                codec: postretro_level_format::coded_plane::BlockCodec::Raw,
                cell_id: block as u32,
                width: width as u16,
                height: height as u16,
                irradiance,
                direction,
            }
        })
        .collect();
    let section = LightmapSection {
        direction_texel_scale: scale,
        irradiance_format: IRRADIANCE_FORMAT_RGBA16F,
        mode: LightmapMode::Shadowed,
        blocks,
    };
    let index = section.index();
    let groups: Option<Vec<[Vec<u8>; 2]>> = texels.shadowmask.map(|mask| {
        extents
            .iter()
            .enumerate()
            .map(|(block, &(width, height))| {
                std::array::from_fn(|group| {
                    let mut plane = Vec::new();
                    for by in 0..height / 4 {
                        for bx in 0..width / 4 {
                            let slot = group as u32 * 2;
                            plane.extend_from_slice(&constant_bc4(mask(block, slot, bx, by)));
                            plane.extend_from_slice(&constant_bc4(mask(block, slot + 1, bx, by)));
                        }
                    }
                    plane
                })
            })
            .collect()
    });
    let shadowmask = groups.as_ref().map(|groups| {
        // The pool plans on id 42's presence and blocks; owners ride the
        // vertex stream, so a face-free table serves every pool fixture.
        ShadowmaskAtlasSection::whole_block(
            Vec::new(),
            groups.clone(),
            extents.iter().map(|&(w, h)| (w as u16, h as u16)),
        )
        .index()
    });
    let payloads = section
        .blocks
        .into_iter()
        .enumerate()
        .map(|(block, b)| LightmapBlockPayload {
            irradiance: b.irradiance,
            direction: b.direction,
            shadowmask: groups.as_ref().map(|groups| groups[block].clone()),
        })
        .collect();
    BlockFixture {
        index,
        shadowmask,
        payloads,
    }
}
