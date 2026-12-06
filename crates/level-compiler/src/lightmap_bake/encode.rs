// Lightmap section encode: BC6H/RGBA16F irradiance and reduced Rg8 direction, sliced per cell block.
// See: context/lib/build_pipeline.md §PRL section IDs

use glam::Vec3;
use postretro_level_format::coded_plane::{BlockCodec, store_plane};
use postretro_level_format::lightmap::{
    DIRECTION_TEXEL_BYTES, IRRADIANCE_FORMAT_BC6H, IRRADIANCE_FORMAT_RGBA16F,
    IRRADIANCE_TEXEL_BYTES, LightmapBlock, LightmapMode, LightmapSection, encode_direction_oct,
    f32_to_f16_bits,
};

use super::block_close;
use super::block_layout::BlockLayout;
use super::{CompositedAtlas, MIN_ATLAS_DIMENSION};
use crate::bc6h;
use crate::chart_dump::capture::LightmapCapture;
use crate::governor::Governor;

/// BC texel block edge and bytes per BC6H/BC5 block.
const BC_EDGE: u32 = 4;
const BC_BLOCK_BYTES: usize = 16;

/// Assembles a v4 section one bake layer at a time. The stage closes a layer
/// block by block ([`Self::close_layer_with`]): each block's rect is dilated
/// and encoded alone and its planes coded at once, so the close holds one
/// block's scratch and the finished blocks' stored planes, never a second
/// plane. [`Self::push_layer`] is the whole-plane reference it equals.
pub(crate) struct BlockSectionBuilder<'a> {
    layout: &'a BlockLayout,
    uncompressed_irradiance: bool,
    codec: BlockCodec,
    blocks: Vec<Option<LightmapBlock>>,
    /// `--dump-chart-texels`: reads each layer's encoder input; `None` costs
    /// nothing.
    chart_dump: Option<LightmapCapture<'a>>,
}

impl<'a> BlockSectionBuilder<'a> {
    pub(crate) fn new(
        layout: &'a BlockLayout,
        uncompressed_irradiance: bool,
        codec: BlockCodec,
    ) -> Self {
        Self {
            layout,
            uncompressed_irradiance,
            codec,
            blocks: vec![None; layout.blocks.len()],
            chart_dump: None,
        }
    }

    pub(crate) fn attach_chart_dump(&mut self, capture: LightmapCapture<'a>) {
        self.chart_dump = Some(capture);
    }

    /// Close one folded, undilated bake layer (`None`: no light lit it) block
    /// by block in block-id order, under an unbounded governor: the test
    /// reference of the stage's [`Self::close_layer_with`].
    #[cfg(test)]
    pub(crate) fn close_layer(&mut self, layer: u32, plane: Option<&CompositedAtlas>) {
        self.close_layer_with(layer, plane, &Governor::new(usize::MAX, false));
    }

    /// Close one folded, undilated bake layer (`None`: no light lit it) block
    /// by block in block-id order, holding no permit: each block's rect is
    /// cut under a `governor` permit, then dilated and encoded alone
    /// ([`super::block_close`]), then coded and kept.
    pub(crate) fn close_layer_with(
        &mut self,
        layer: u32,
        plane: Option<&CompositedAtlas>,
        governor: &Governor,
    ) {
        for id in self.layer_blocks(layer) {
            let rect = {
                let _permit = governor.enter();
                self.cut_block(id, plane)
            };
            self.encode_block_with(id, rect, governor);
        }
        self.end_layer();
    }

    /// The block ids of `layer`, ascending: the close's order.
    pub(crate) fn layer_blocks(&self, layer: u32) -> Vec<usize> {
        let layout = self.layout;
        (0..layout.blocks.len())
            .filter(|&id| layout.blocks[id].layer == layer)
            .collect()
    }

    /// Block `id`'s rect of a folded, undilated layer plane (`None`: a
    /// zeroed rect): the close's input, and the block memo's key.
    pub(crate) fn cut_block(&self, id: usize, plane: Option<&CompositedAtlas>) -> CompositedAtlas {
        block_close::block_rect(plane, &self.layout.blocks[id])
    }

    /// Close block `id` from its undilated rect, holding no permit: dilate
    /// and encode it, then code and keep its planes, each CPU phase under a
    /// `governor` permit.
    pub(crate) fn encode_block_with(
        &mut self,
        id: usize,
        mut rect: CompositedAtlas,
        governor: &Governor,
    ) {
        let (irradiance, direction) = self.dilate_and_capture(id, &mut rect, governor);
        let _permit = governor.enter();
        drop(rect);
        self.insert_block(
            id,
            store_plane(self.codec, irradiance),
            store_plane(self.codec, direction),
        );
    }

    /// Close block `id` from its stored planes, which a block memo encoded
    /// from a rect equal to `rect` under this builder's format and codec.
    /// With a chart dump attached the rect is still dilated and encoded, for
    /// the capture alone, so a served block dumps what its encode would.
    pub(crate) fn serve_block_with(
        &mut self,
        id: usize,
        mut rect: CompositedAtlas,
        irradiance: Vec<u8>,
        direction: Vec<u8>,
        governor: &Governor,
    ) {
        if self.chart_dump.is_some() {
            self.dilate_and_capture(id, &mut rect, governor);
        }
        drop(rect);
        self.insert_block(id, irradiance, direction);
    }

    /// Finish a closed layer: its captured charts go to the dump in face
    /// order.
    pub(crate) fn end_layer(&mut self) {
        if let Some(capture) = &mut self.chart_dump {
            capture.flush_layer();
        }
    }

    /// Dilate and encode block `id`'s rect in place, capturing its charts
    /// when a dump is attached; returns the raw irradiance and Rg8 planes.
    fn dilate_and_capture(
        &mut self,
        id: usize,
        rect: &mut CompositedAtlas,
        governor: &Governor,
    ) -> (Vec<u8>, Vec<u8>) {
        let layout = self.layout;
        let (irradiance, direction) = block_close::dilate_and_encode_block(
            rect,
            self.uncompressed_irradiance,
            layout.direction_texel_scale,
            governor,
        );
        if let Some(capture) = &mut self.chart_dump {
            let _permit = governor.enter();
            capture.capture_block(id, layout, rect, &direction);
        }
        (irradiance, direction)
    }

    /// Encode one dilated bake-layer plane whole and keep its blocks, each
    /// sliced from the whole-plane encode: the reference the per-block close
    /// equals byte for byte, used by the standalone layered bake and tests.
    pub(crate) fn push_layer(&mut self, layer: u32, plane: &CompositedAtlas) {
        let scale = self.layout.direction_texel_scale;
        let (irradiance, direction) =
            encode_atlas_layer(plane, self.uncompressed_irradiance, scale);
        if let Some(capture) = &self.chart_dump {
            capture.capture_layer(layer, self.layout, plane, &direction);
        }
        let (irr_unit, irr_unit_bytes) = if self.uncompressed_irradiance {
            (1, IRRADIANCE_TEXEL_BYTES)
        } else {
            (BC_EDGE, BC_BLOCK_BYTES)
        };
        for (slot, block) in self.blocks.iter_mut().zip(&self.layout.blocks) {
            if block.layer != layer {
                continue;
            }
            let irradiance = copy_unit_rect(
                &irradiance,
                plane.atlas_width / irr_unit,
                irr_unit_bytes,
                [block.x, block.y, block.width, block.height].map(|v| v / irr_unit),
            );
            let direction = copy_unit_rect(
                &direction,
                plane.atlas_width / scale,
                DIRECTION_TEXEL_BYTES,
                [block.x, block.y, block.width, block.height].map(|v| v / scale),
            );
            *slot = Some(LightmapBlock {
                cell_id: block.cell_id,
                width: u16::try_from(block.width).expect("blocks fit a pool layer"),
                height: u16::try_from(block.height).expect("blocks fit a pool layer"),
                codec: self.codec,
                irradiance: store_plane(self.codec, irradiance),
                direction: store_plane(self.codec, direction),
            });
        }
    }

    /// The whole-plane reference close of a folded `layer` plane under this
    /// builder's layout, format and codec: each of the layer's blocks with
    /// its id, as [`Self::push_layer`] slices them after dilating a copy of
    /// the whole plane. Test oracle for [`Self::close_layer`].
    #[cfg(test)]
    pub(crate) fn whole_plane_close(
        &self,
        layer: u32,
        plane: &CompositedAtlas,
    ) -> Vec<(usize, LightmapBlock)> {
        let mut oracle = Self::new(self.layout, self.uncompressed_irradiance, self.codec);
        let mut dilated = plane.clone();
        dilated.dilate();
        oracle.push_layer(layer, &dilated);
        oracle
            .blocks
            .into_iter()
            .enumerate()
            .filter_map(|(id, block)| Some((id, block?)))
            .collect()
    }

    /// Block `id` once its layer is encoded or a layer memo supplied it.
    pub(crate) fn block(&self, id: usize) -> Option<&LightmapBlock> {
        self.blocks.get(id)?.as_ref()
    }

    /// Place a block a layer memo served, its planes already stored under
    /// this builder's codec.
    pub(crate) fn insert_block(&mut self, id: usize, irradiance: Vec<u8>, direction: Vec<u8>) {
        let block = &self.layout.blocks[id];
        self.blocks[id] = Some(LightmapBlock {
            cell_id: block.cell_id,
            width: u16::try_from(block.width).expect("blocks fit a pool layer"),
            height: u16::try_from(block.height).expect("blocks fit a pool layer"),
            codec: self.codec,
            irradiance,
            direction,
        });
    }

    pub(crate) fn finish(self) -> LightmapSection {
        LightmapSection {
            direction_texel_scale: self.layout.direction_texel_scale,
            irradiance_format: irradiance_format(self.uncompressed_irradiance),
            mode: LightmapMode::Shadowed,
            blocks: self
                .blocks
                .into_iter()
                .enumerate()
                .map(|(id, block)| {
                    block.unwrap_or_else(|| {
                        panic!("lightmap block {id}'s bake layer was never encoded")
                    })
                })
                .collect(),
        }
    }
}

pub(crate) fn irradiance_format(uncompressed_irradiance: bool) -> u32 {
    if uncompressed_irradiance {
        IRRADIANCE_FORMAT_RGBA16F
    } else {
        IRRADIANCE_FORMAT_BC6H
    }
}

/// Copy the `[x, y, width, height]` rect, in units, out of a row-major plane
/// `row_units` units wide at `unit_bytes` per unit. A unit is a texel for raw
/// formats and a 4×4 block for BC formats.
pub(crate) fn copy_unit_rect(
    plane: &[u8],
    row_units: u32,
    unit_bytes: usize,
    [x, y, width, height]: [u32; 4],
) -> Vec<u8> {
    let row_bytes = row_units as usize * unit_bytes;
    let rect_row_bytes = width as usize * unit_bytes;
    let mut out = Vec::with_capacity(rect_row_bytes * height as usize);
    for row in y as usize..(y + height) as usize {
        let start = row * row_bytes + x as usize * unit_bytes;
        out.extend_from_slice(&plane[start..start + rect_row_bytes]);
    }
    out
}

impl CompositedAtlas {
    /// Encode every layer of this atlas into the layout's blocks. The same
    /// per-layer encode and slice the bake uses, so an atlas equal to the
    /// bake's planes yields byte-identical sections.
    #[cfg(test)]
    pub fn encode_section(
        &self,
        layout: &BlockLayout,
        uncompressed_irradiance: bool,
        codec: BlockCodec,
    ) -> LightmapSection {
        let plane = self.atlas_width as usize * self.atlas_height as usize;
        let mut builder = BlockSectionBuilder::new(layout, uncompressed_irradiance, codec);
        for layer in 0..self.layer_count {
            let offset = layer as usize * plane;
            let single = CompositedAtlas {
                irradiance: self.irradiance[offset * 4..(offset + plane) * 4].to_vec(),
                direction: self.direction[offset..offset + plane].to_vec(),
                coverage: self.coverage[offset..offset + plane].to_vec(),
                transposed: self.transposed[offset..offset + plane].to_vec(),
                atlas_width: self.atlas_width,
                atlas_height: self.atlas_height,
                layer_count: 1,
            };
            builder.push_layer(layer, &single);
        }
        builder.finish()
    }
}

/// Encode one already-dilated composited atlas plane.
///
/// The whole-atlas encoder applies these same operations independently to each
/// plane. Keeping this helper plane-only makes the cold path's append order
/// explicit while preserving BC6H blocks, direction reduction, and Rg8 output.
pub(crate) fn encode_atlas_layer(
    atlas: &CompositedAtlas,
    uncompressed_irradiance: bool,
    direction_texel_scale: u32,
) -> (Vec<u8>, Vec<u8>) {
    (
        encode_irradiance_plane(atlas, uncompressed_irradiance),
        encode_direction_plane(atlas, direction_texel_scale),
    )
}

/// One dilated plane's irradiance, serially: BC6H, or RGBA16F when
/// `uncompressed_irradiance`.
pub(super) fn encode_irradiance_plane(
    atlas: &CompositedAtlas,
    uncompressed_irradiance: bool,
) -> Vec<u8> {
    debug_assert_eq!(atlas.layer_count, 1);
    if uncompressed_irradiance {
        encode_irradiance_rgba16f(&atlas.irradiance)
    } else {
        bc6h::encode_bc6h_rgb_from_f32_rgba(
            &atlas.irradiance,
            atlas.atlas_width,
            atlas.atlas_height,
        )
    }
}

/// One dilated plane's Rg8 direction, reduced to `direction_texel_scale`.
pub(super) fn encode_direction_plane(
    atlas: &CompositedAtlas,
    direction_texel_scale: u32,
) -> Vec<u8> {
    debug_assert_eq!(atlas.layer_count, 1);
    if direction_texel_scale == 1 {
        encode_direction_rg8(&atlas.direction, &atlas.coverage)
    } else {
        let (direction, coverage) = reduce_direction_atlas(
            &atlas.direction,
            &atlas.coverage,
            &atlas.transposed,
            atlas.atlas_width,
            atlas.atlas_height,
            1,
            direction_texel_scale,
        );
        encode_direction_rg8(&direction, &coverage)
    }
}

fn encode_irradiance_rgba16f(data: &[f32]) -> Vec<u8> {
    let texel_count = data.len() / 4;
    let mut out = Vec::with_capacity(texel_count * 8);
    for t in 0..texel_count {
        let r = f32_to_f16_bits(data[t * 4]);
        let g = f32_to_f16_bits(data[t * 4 + 1]);
        let b = f32_to_f16_bits(data[t * 4 + 2]);
        let a = f32_to_f16_bits(data[t * 4 + 3]);
        out.extend_from_slice(&r.to_le_bytes());
        out.extend_from_slice(&g.to_le_bytes());
        out.extend_from_slice(&b.to_le_bytes());
        out.extend_from_slice(&a.to_le_bytes());
    }
    out
}

/// Normalize a programmatic direction scale to a supported power of two.
///
/// The CLI rejects malformed values. This defensive path keeps direct callers
/// from producing a zero-sized direction atlas if they construct a
/// `LightmapConfig` themselves.
pub(crate) fn normalized_direction_texel_scale(scale: u32) -> u32 {
    let bounded = scale.clamp(1, MIN_ATLAS_DIMENSION);
    if bounded.is_power_of_two() {
        bounded
    } else {
        bounded.next_power_of_two()
    }
}

/// Reduce full-resolution dominant directions for the static direction atlas.
///
/// Each output layer reads only its matching input plane. Within a block the
/// loop is fixed row-major in the chart's own orientation — column-major in
/// the atlas when the block's top-left texel is `transposed` — coverage is
/// ORed, and covered cancelling vectors resolve to neutral up rather than
/// normalizing zero. Chart origins on the `factor` grid put every block inside
/// one chart, so a transposed chart reduces bit for bit as it would upright.
pub(super) fn reduce_direction_atlas(
    direction: &[Vec3],
    coverage: &[bool],
    transposed: &[bool],
    atlas_width: u32,
    atlas_height: u32,
    layer_count: u32,
    factor: u32,
) -> (Vec<Vec3>, Vec<bool>) {
    debug_assert!(factor.is_power_of_two());
    debug_assert!(factor > 0);
    debug_assert_eq!(atlas_width % factor, 0);
    debug_assert_eq!(atlas_height % factor, 0);

    let reduced_width = atlas_width / factor;
    let reduced_height = atlas_height / factor;
    let source_plane = atlas_width as usize * atlas_height as usize;
    let reduced_plane = reduced_width as usize * reduced_height as usize;
    let mut reduced_direction = Vec::with_capacity(reduced_plane * layer_count as usize);
    let mut reduced_coverage = Vec::with_capacity(reduced_plane * layer_count as usize);

    for layer in 0..layer_count as usize {
        let layer_start = layer * source_plane;
        for y in 0..reduced_height {
            for x in 0..reduced_width {
                let mut sum = Vec3::ZERO;
                let mut covered = false;
                let turned = transposed[layer_start
                    + (y * factor) as usize * atlas_width as usize
                    + (x * factor) as usize];
                for outer in 0..factor {
                    for inner in 0..factor {
                        let (block_x, block_y) = if turned {
                            (outer, inner)
                        } else {
                            (inner, outer)
                        };
                        let source_x = x * factor + block_x;
                        let source_y = y * factor + block_y;
                        let index = layer_start
                            + source_y as usize * atlas_width as usize
                            + source_x as usize;
                        if coverage[index] {
                            covered = true;
                            sum += direction[index];
                        }
                    }
                }
                reduced_coverage.push(covered);
                reduced_direction.push(if covered && sum.length_squared() > 1.0e-8 {
                    sum.normalize()
                } else {
                    Vec3::Y
                });
            }
        }
    }

    (reduced_direction, reduced_coverage)
}

pub(super) fn encode_direction_rg8(direction: &[Vec3], coverage: &[bool]) -> Vec<u8> {
    let mut out = Vec::with_capacity(direction.len() * 2);
    for (i, d) in direction.iter().enumerate() {
        let bytes = if coverage[i] {
            encode_direction_oct([d.x, d.y, d.z])
        } else {
            // Neutral up-direction: stray bilinear samples return a Lambert-valid vector.
            [128u8, 255]
        };
        out.extend_from_slice(&bytes);
    }
    out
}
