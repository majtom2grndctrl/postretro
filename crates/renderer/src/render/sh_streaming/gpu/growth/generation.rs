//! A growth's next generation: the plan a size becomes, the plain-data spec
//! the upload thread creates it from, and the writes its zeroing makes
//! before it arrives.
//! See: context/lib/rendering_pipeline.md §4 (Bounded SH pool)

use std::collections::BTreeMap;
use std::sync::Arc;

use postretro_render_cpu::sh_volume::SH_GRID_INFO_SIZE;

use super::super::*;
use crate::render::GpuDevice;
use crate::render::gpu_create::GpuCreate;
use crate::render::sh_streaming::dense::DenseFormats;
use crate::render::sh_streaming::direct_compose::StreamingSparseBuffers;
use crate::render::sh_streaming::gpu::indirect::IndirectSparseBuffers;

/// What a growth grows each family to: the families short of the size
/// alone, each clamped to its device limit and the whole map.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(in crate::render::sh_streaming) struct GrowthPlan {
    /// The dense shape, when the dense atlases grow.
    pub(in crate::render::sh_streaming) dense: Option<AtlasShape>,
    /// Each sparse family that grows, to `(entries, f16 tiles)`.
    pub(in crate::render::sh_streaming) sparse: BTreeMap<u32, (u32, u32)>,
}

impl GrowthPlan {
    pub(in crate::render::sh_streaming) fn is_empty(&self) -> bool {
        self.dense.is_none() && self.sparse.is_empty()
    }
}

/// A new generation as plain data: everything the upload thread creates it
/// from, none of it level-sized but the shared layouts it reads there.
pub(in crate::render::sh_streaming) struct GenerationSpec {
    dense: Option<DenseSpec>,
    sparse: Vec<(u32, (u32, u32))>,
    layouts: Arc<SparseComposeLayouts>,
    limits: wgpu::Limits,
}

struct DenseSpec {
    shape: AtlasShape,
    probe_occlusion_enabled: bool,
    formats: DenseFormats,
    grid_info: [u8; SH_GRID_INFO_SIZE],
}

/// A created generation, owned by the frame thread from its arrival until
/// its swap, or dropped whole on the upload thread.
pub(in crate::render::sh_streaming) struct ShGeneration {
    pub(in crate::render::sh_streaming) dense: Option<DenseGeneration>,
    pub(in crate::render::sh_streaming) indirect: Option<IndirectSparseBuffers>,
    pub(in crate::render::sh_streaming) direct_promotion: Option<StreamingSparseBuffers>,
    pub(in crate::render::sh_streaming) direct_animated: Option<StreamingSparseBuffers>,
}

pub(in crate::render::sh_streaming) struct DenseGeneration {
    pub(in crate::render::sh_streaming) shape: AtlasShape,
    pub(in crate::render::sh_streaming) probe_occlusion_enabled: bool,
    pub(in crate::render::sh_streaming) textures: DenseTextures,
    pub(in crate::render::sh_streaming) grid_info: GpuBuffer,
}

/// One write of a generation's zeroing: a whole array layer of a dense
/// texture, or a range of a sparse buffer. A layer is never split: wgpu
/// would clear the rest of an uninitialized layer itself, outside any bound.
#[derive(Clone)]
pub(in crate::render::sh_streaming) enum ZeroItem {
    Layer {
        texture: wgpu::Texture,
        format: wgpu::TextureFormat,
        layer: u32,
    },
    Buffer {
        buffer: wgpu::Buffer,
        offset: u64,
        size: u64,
    },
}

impl ZeroItem {
    pub(in crate::render::sh_streaming) fn bytes(&self) -> u64 {
        match self {
            Self::Layer {
                texture, format, ..
            } => texture_bytes(
                *format,
                wgpu::Extent3d {
                    depth_or_array_layers: 1,
                    ..texture.size()
                },
            ),
            Self::Buffer { size, .. } => *size,
        }
    }

    /// Write zeros over it through `writes` (the upload thread's metered
    /// queue writes).
    pub(in crate::render::sh_streaming) fn zero(
        &self,
        writes: &dyn crate::render::queue_writes::QueueWrites,
    ) {
        match self {
            Self::Layer {
                texture,
                format,
                layer,
            } => {
                let size = texture.size();
                let (block_width, block_height) = format.block_dimensions();
                let block_bytes = format
                    .block_copy_size(None)
                    .expect("SH pool formats have one aspect");
                let bytes_per_row = size.width.div_ceil(block_width) * block_bytes;
                let rows = size.height.div_ceil(block_height);
                let zeros = vec![0u8; bytes_per_row as usize * rows as usize];
                writes.write_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture,
                        mip_level: 0,
                        origin: wgpu::Origin3d {
                            x: 0,
                            y: 0,
                            z: *layer,
                        },
                        aspect: wgpu::TextureAspect::All,
                    },
                    &zeros,
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(bytes_per_row),
                        rows_per_image: Some(rows),
                    },
                    wgpu::Extent3d {
                        depth_or_array_layers: 1,
                        ..size
                    },
                );
            }
            Self::Buffer {
                buffer,
                offset,
                size,
            } => writes.write_buffer(buffer, *offset, &vec![0u8; *size as usize]),
        }
    }
}

impl StreamingGpuPools {
    /// What `size` grows each family to: only the families it outgrows.
    /// A family whose need passes its device limit or the whole map refuses
    /// the growth here, before anything is created: the growth's refusal.
    pub(in crate::render::sh_streaming) fn growth_plan(
        &self,
        needed: &crate::render::sh_streaming::pool_demand::PoolPlacement,
        wanted: &crate::render::sh_streaming::pool_demand::PoolPlacement,
        sources: &ShStreamSourceMetadata,
    ) -> Result<GrowthPlan, ShResidencyDrainError> {
        let dense = (needed.dense_slots > self.shape.slots)
            .then(|| self.grown_shape(needed.dense_slots, wanted.dense_slots))
            .transpose()?;
        let mut sparse = BTreeMap::new();
        for (&section_id, &need) in &needed.sparse {
            if !self.sparse_is_short(section_id, need) {
                continue;
            }
            let want = wanted.sparse.get(&section_id).copied().unwrap_or(need);
            let growth = SparseGrowth {
                needed: need,
                wanted: want,
            };
            sparse.insert(
                section_id,
                self.sparse_growth_capacity(section_id, growth, sources)?,
            );
        }
        Ok(GrowthPlan { dense, sparse })
    }

    /// The claim a growth's generation reads in: the family and lifetime of
    /// the generation it replaces.
    pub(in crate::render::sh_streaming) fn generation_claim(&self) -> postretro_memory::Claim {
        self.grid_info.claim()
    }

    /// The spec a generation holding `plan` is created from: a few words a
    /// family, and the layouts the level already shares.
    pub(in crate::render::sh_streaming) fn generation_spec(
        &self,
        plan: &GrowthPlan,
        base: &ShStreamBaseMetadata,
        probe_occlusion_enabled: bool,
        depth_tiles: DepthTileGridWords,
    ) -> GenerationSpec {
        let dense = plan.dense.map(|shape| {
            let extent = shape.extent();
            DenseSpec {
                shape,
                probe_occlusion_enabled,
                formats: DenseFormats {
                    base: self.base_format,
                    direct: self.direct_format,
                    composed: self.direct_atlas.is_some(),
                    intermediate: self.direct_intermediate.is_some(),
                },
                grid_info: build_grid_info_bytes(ShGridInfoParams {
                    grid_origin: base.grid_origin,
                    cell_size: base.cell_size,
                    grid_dimensions: base.grid_dimensions,
                    atlas_dimensions: [extent.width, extent.height],
                    tile_dimension: base.tile_dimension,
                    tile_border: base.tile_border,
                    atlas_tiles_per_row: shape.tiles_per_row,
                    physical_tile_stride: STREAMED_SH_PHYSICAL_TILE_STRIDE,
                    tiles_per_layer: shape.tiles_per_layer,
                    atlas_layer_count: shape.layers,
                    present: true,
                    probe_occlusion_enabled,
                    depth_tiles,
                }),
            }
        });
        GenerationSpec {
            dense,
            sparse: plan
                .sparse
                .iter()
                .map(|(&section_id, &capacity)| (section_id, capacity))
                .collect(),
            layouts: Arc::clone(&self.sparse_compose),
            limits: self.limits.clone(),
        }
    }
}

impl GenerationSpec {
    /// Create the generation: on the upload thread in play, on the caller's
    /// in tests. Every size was checked when the plan was made; a failure
    /// here is the device's, and the growth's creation failure.
    pub(in crate::render::sh_streaming) fn create(
        &self,
        device: &GpuDevice,
    ) -> Result<ShGeneration, ShResidencyDrainError> {
        let dense = self.dense.as_ref().map(|spec| DenseGeneration {
            shape: spec.shape,
            probe_occlusion_enabled: spec.probe_occlusion_enabled,
            textures: DenseTextures::create(device, spec.formats, spec.shape),
            grid_info: device.new_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("Streamed SH Grid Info"),
                contents: &spec.grid_info,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            }),
        });
        let mut generation = ShGeneration {
            dense,
            indirect: None,
            direct_promotion: None,
            direct_animated: None,
        };
        for &(section_id, capacity) in &self.sparse {
            match section_id {
                27 => {
                    generation.indirect = Some(IndirectSparseBuffers::new(
                        device,
                        &self.limits,
                        &self.layouts.indirect,
                        Some(capacity),
                    )?);
                }
                DIRECT_DELTA_SECTION => {
                    generation.direct_promotion = Some(StreamingSparseBuffers::new(
                        device,
                        &self.limits,
                        planned_direct_layout(&self.layouts)?,
                        Some(capacity),
                    )?);
                }
                ANIMATED_DIRECT_DELTA_SECTION => {
                    generation.direct_animated = Some(StreamingSparseBuffers::new(
                        device,
                        &self.limits,
                        planned_animated_direct_layout(&self.layouts)?,
                        Some(capacity),
                    )?);
                }
                _ => {
                    return Err(ShResidencyDrainError::GpuCapacity {
                        reason: "streamed SH growth names an unknown sparse family",
                    });
                }
            }
        }
        Ok(generation)
    }
}

impl ShGeneration {
    /// Every write its zeroing makes, in order: each dense texture's every
    /// layer, then each sparse family's row pairs, entries and tiles in
    /// ranges of at most `chunk` bytes. The compaction tables and the grid
    /// uniform were written whole at creation. Before the generation
    /// arrives every item has landed, so no slice copies into, and no
    /// submission binds, a range nothing wrote.
    pub(in crate::render::sh_streaming) fn zero_items(&self, chunk: u64) -> Vec<ZeroItem> {
        let chunk = chunk.max(4) / 4 * 4;
        let mut items = Vec::new();
        if let Some(dense) = &self.dense {
            for (texture, format) in dense.textures.textures() {
                for layer in 0..texture.depth_or_array_layers() {
                    items.push(ZeroItem::Layer {
                        texture: (**texture).clone(),
                        format,
                        layer,
                    });
                }
            }
        }
        for family in self.sparse_buffers() {
            for buffer in [&family.row_pairs, &family.lights, &family.tiles] {
                let size = buffer.size();
                let mut offset = 0;
                while offset < size {
                    let len = chunk.min(size - offset);
                    items.push(ZeroItem::Buffer {
                        buffer: (**buffer).clone(),
                        offset,
                        size: len,
                    });
                    offset += len;
                }
            }
        }
        items
    }

    /// Each sparse family it grows, as handles.
    pub(in crate::render::sh_streaming) fn sparse_buffers(&self) -> Vec<SparseFamilyBuffers> {
        let mut families = Vec::new();
        if let Some(indirect) = &self.indirect {
            families.push(indirect.family_buffers());
        }
        for direct in [&self.direct_promotion, &self.direct_animated]
            .into_iter()
            .flatten()
        {
            families.push(direct.family_buffers());
        }
        families
    }

    /// Each sparse family it grows, by section, as handles.
    pub(in crate::render::sh_streaming) fn sparse_families(
        &self,
    ) -> Vec<(u32, SparseFamilyBuffers)> {
        let mut families = Vec::new();
        if let Some(indirect) = &self.indirect {
            families.push((27, indirect.family_buffers()));
        }
        if let Some(direct) = &self.direct_promotion {
            families.push((DIRECT_DELTA_SECTION, direct.family_buffers()));
        }
        if let Some(direct) = &self.direct_animated {
            families.push((ANIMATED_DIRECT_DELTA_SECTION, direct.family_buffers()));
        }
        families
    }

    /// Bytes the generation allocates, as the memory ledger's rows read it.
    #[cfg(test)]
    pub(in crate::render::sh_streaming) fn bytes(&self) -> u64 {
        let dense = self.dense.as_ref().map_or(0, |dense| {
            dense
                .textures
                .textures()
                .map(|(texture, format)| texture_bytes(format, texture.size()))
                .sum::<u64>()
                + dense.grid_info.size()
        });
        dense
            + self
                .sparse_buffers()
                .iter()
                .map(|family| {
                    family.row_pairs.size()
                        + family.lights.size()
                        + family.tiles.size()
                        + family.compaction_metadata.size()
                })
                .sum::<u64>()
    }
}
