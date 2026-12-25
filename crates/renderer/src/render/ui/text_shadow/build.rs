// Builds new letters' shadow masks on the GPU: their coverage into one upload
// buffer, then a scratch copy and two axis passes per scratch page.
// See: context/lib/ui.md §5

use bytemuck::{Pod, Zeroable};

use super::atlas::{Mask, Tile, new_packing, place};
use super::mask_plan::{MAX_BLUR_RADIUS, MAX_OUTLINE_RADIUS};
use super::probe::{Probe, Stage};
use super::raster::BYTES_PER_TEXEL;
use crate::render::gpu_create::GpuCreate;
use crate::render::ui::text::TextPrepareStats;
use crate::render::uploads::UploadQueue;
use crate::render::{GpuBuffer, GpuDevice, GpuTexture};

pub(super) const MASK_WGSL: &str = include_str!("../../../shaders/ui_text_shadow_mask.wgsl");

/// Outline distance in r, blur in g.
pub(super) const MASK_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rg8Unorm;
/// What the vertical pass needs of a row; the mask shader names each channel.
const HORIZONTAL_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// Side of a scratch page, in texels. A frame with more new letters than one
/// page holds runs the passes again, page by page. A letter larger than this
/// gets a larger page while it builds.
const SCRATCH_SIZE: u32 = 512;

/// The most coverage staging kept between builds: 300 letters at 4K HUD size
/// fit. Packing a full atlas afresh takes several times as much, once.
const KEPT_COVERAGE: usize = 2 << 20;

/// A placed mask and the coverage to build it from.
pub(super) struct NewMask<'a> {
    pub(super) mask: Mask,
    /// The tile's rows, as `Coverage` holds them.
    pub(super) texels: &'a [u8],
}

/// One letter's quad in both passes. Mirrors `Tile` in the mask shader.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuTile {
    scratch_origin: [u32; 2],
    atlas_origin: [u32; 2],
    outline_size: [u32; 2],
    blur_size: [u32; 2],
    radii: [u32; 2],
    sigma: f32,
}

const TILE_ATTRIBUTES: [wgpu::VertexAttribute; 4] = wgpu::vertex_attr_array![
    0 => Uint32x4,
    1 => Uint32x4,
    2 => Uint32x2,
    3 => Float32,
];

/// One scratch page's share of the upload buffer and of the tiles.
struct Page {
    offset: u64,
    rows: u32,
    tiles: std::ops::Range<u32>,
}

struct Scratch {
    size: u32,
    coverage: GpuTexture,
    coverage_bind_group: wgpu::BindGroup,
    horizontal: GpuTexture,
    horizontal_bind_group: wgpu::BindGroup,
}

pub(super) struct MaskBuilder {
    atlas_size: u32,
    bind_group_layout: wgpu::BindGroupLayout,
    horizontal_pipeline: wgpu::RenderPipeline,
    vertical_pipeline: wgpu::RenderPipeline,
    scratch: Option<Scratch>,
    coverage_buffer: Option<GpuBuffer>,
    tile_buffer: Option<GpuBuffer>,
    /// Reused CPU staging.
    coverage: Vec<u8>,
    tiles: Vec<GpuTile>,
    pages: Vec<Page>,
}

impl MaskBuilder {
    pub(super) fn new(device: &GpuDevice, atlas_size: u32) -> Self {
        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("UI Text Shadow Mask BGL"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            }],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("UI Text Shadow Mask Shader"),
            source: wgpu::ShaderSource::Wgsl(MASK_WGSL.into()),
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("UI Text Shadow Mask Pipeline Layout"),
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size: 0,
        });
        let pipeline = |label, vertex, fragment, format| {
            let constants = [
                ("MAX_OUTLINE_RADIUS", f64::from(MAX_OUTLINE_RADIUS)),
                ("MAX_BLUR_RADIUS", f64::from(MAX_BLUR_RADIUS)),
                ("ATLAS_SIZE", f64::from(atlas_size)),
            ];
            let compilation_options = wgpu::PipelineCompilationOptions {
                constants: &constants,
                ..Default::default()
            };
            device.new_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some(vertex),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: std::mem::size_of::<GpuTile>() as u64,
                        step_mode: wgpu::VertexStepMode::Instance,
                        attributes: &TILE_ATTRIBUTES,
                    })],
                    compilation_options: compilation_options.clone(),
                },
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(fragment),
                    targets: &[Some(format)],
                    compilation_options,
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        Self {
            atlas_size,
            horizontal_pipeline: pipeline(
                "UI Text Shadow Horizontal Pipeline",
                "vs_horizontal",
                "fs_horizontal",
                HORIZONTAL_FORMAT.into(),
            ),
            vertical_pipeline: pipeline(
                "UI Text Shadow Vertical Pipeline",
                "vs_vertical",
                "fs_vertical",
                MASK_FORMAT.into(),
            ),
            bind_group_layout,
            scratch: None,
            coverage_buffer: None,
            tile_buffer: None,
            coverage: Vec::new(),
            tiles: Vec::new(),
            pages: Vec::new(),
        }
    }

    /// Record `new` masks into `atlas`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn record(
        &mut self,
        new: &[NewMask<'_>],
        device: &GpuDevice,
        uploads: &UploadQueue,
        encoder: &mut wgpu::CommandEncoder,
        atlas: &wgpu::TextureView,
        timestamps: Option<wgpu::RenderPassTimestampWrites<'_>>,
        stats: &mut TextPrepareStats,
        probe: &mut Probe,
    ) {
        if new.is_empty() {
            return;
        }
        let size = self.scratch_size(new);
        self.fill_pages(new, size);
        probe.mark(Stage::Pages);

        if self.scratch.as_ref().is_none_or(|s| s.size != size) {
            self.scratch = Some(Scratch::new(device, &self.bind_group_layout, size));
        }
        let scratch = self.scratch.as_ref().expect("scratch created above");
        let coverage_buffer = write_retained(
            device,
            uploads,
            &mut self.coverage_buffer,
            "UI Text Shadow Coverage Buffer",
            wgpu::BufferUsages::COPY_SRC,
            &self.coverage,
        );
        let tile_buffer = write_retained(
            device,
            uploads,
            &mut self.tile_buffer,
            "UI Text Shadow Tile Buffer",
            wgpu::BufferUsages::VERTEX,
            bytemuck::cast_slice(&self.tiles),
        );

        let horizontal_view = scratch.horizontal.create_view(&Default::default());
        let last_page = self.pages.len() - 1;
        for (index, page) in self.pages.iter().enumerate() {
            encoder.copy_buffer_to_texture(
                wgpu::TexelCopyBufferInfo {
                    buffer: coverage_buffer,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: page.offset,
                        bytes_per_row: Some(row_bytes(size)),
                        rows_per_image: None,
                    },
                },
                scratch.coverage.as_image_copy(),
                wgpu::Extent3d {
                    width: size,
                    height: page.rows,
                    depth_or_array_layers: 1,
                },
            );
            // The pair spans the first page's first pass to the last one's last.
            let begin = timestamps.as_ref().filter(|_| index == 0);
            let end = timestamps.as_ref().filter(|_| index == last_page);
            let mut axis_pass = |label, view, load, timestamp_writes, pipeline, bind_group| {
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some(label),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load,
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    timestamp_writes,
                    ..Default::default()
                });
                pass.set_pipeline(pipeline);
                pass.set_bind_group(0, bind_group, &[]);
                pass.set_vertex_buffer(0, tile_buffer.slice(..));
                pass.draw(0..6, page.tiles.clone());
            };
            axis_pass(
                "UI Text Shadow Horizontal Pass",
                &horizontal_view,
                wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                begin.map(|writes| wgpu::RenderPassTimestampWrites {
                    end_of_pass_write_index: None,
                    ..writes.clone()
                }),
                &self.horizontal_pipeline,
                &scratch.coverage_bind_group,
            );
            axis_pass(
                "UI Text Shadow Vertical Pass",
                atlas,
                wgpu::LoadOp::Load,
                end.map(|writes| wgpu::RenderPassTimestampWrites {
                    beginning_of_pass_write_index: None,
                    ..writes.clone()
                }),
                &self.vertical_pipeline,
                &scratch.horizontal_bind_group,
            );
        }
        stats.shadow_masks_built = self.tiles.len() as u32;
        stats.shadow_uploads += 2;
        if self.coverage.len() > KEPT_COVERAGE {
            self.coverage = Vec::new();
            self.coverage_buffer = None;
        }
        if size > SCRATCH_SIZE {
            self.scratch = None;
        }
    }

    /// A page, or room for the largest new tile, each of which already fits the
    /// atlas.
    fn scratch_size(&self, new: &[NewMask<'_>]) -> u32 {
        new.iter()
            .flat_map(|new| new.mask.plan.tile_size(new.mask.letter.size))
            .fold(SCRATCH_SIZE, u32::max)
            .next_power_of_two()
            .min(self.atlas_size)
    }

    /// Lay the new letters out over scratch pages and copy their coverage in.
    fn fill_pages(&mut self, new: &[NewMask<'_>], size: u32) {
        self.coverage.clear();
        self.tiles.clear();
        self.pages.clear();
        let row_bytes = row_bytes(size) as usize;
        let mut packing = new_packing(size);
        let mut page = Page {
            offset: 0,
            rows: 0,
            tiles: 0..0,
        };
        for NewMask { mask, texels } in new {
            let plan = &mask.plan;
            let tile_size = plan.tile_size(mask.letter.size);
            let Tile { origin, .. } = match place(&mut packing, tile_size) {
                Some(tile) => tile,
                None => {
                    let next = Page {
                        offset: self.coverage.len() as u64,
                        rows: 0,
                        tiles: page.tiles.end..page.tiles.end,
                    };
                    self.pages.push(std::mem::replace(&mut page, next));
                    packing.clear();
                    place(&mut packing, tile_size).expect("an empty page holds any new tile")
                }
            };
            page.rows = page.rows.max(origin[1] + tile_size[1]);
            page.tiles.end += 1;
            let page_start = page.offset as usize;
            self.coverage
                .resize(page_start + page.rows as usize * row_bytes, 0);
            let page_texels = &mut self.coverage[page_start..];
            let first = origin[0] as usize * BYTES_PER_TEXEL;
            let tile_row = tile_size[0] as usize * BYTES_PER_TEXEL;
            for (row, texels) in page_texels
                .chunks_mut(row_bytes)
                .skip(origin[1] as usize)
                .zip(texels.chunks_exact(tile_row))
            {
                row[first..first + tile_row].copy_from_slice(texels);
            }
            self.tiles.push(GpuTile {
                scratch_origin: origin,
                atlas_origin: mask.origin,
                outline_size: plan.outline_size(mask.letter.size),
                blur_size: plan.blur.size(mask.letter.size),
                radii: [plan.outline.map_or(0, |o| o.radius), plan.blur.radius],
                sigma: plan.sigma,
            });
        }
        self.pages.push(page);
    }
}

#[cfg(test)]
impl MaskBuilder {
    /// Each tile's outline size and blur size, in texels.
    pub(super) fn last_channel_sizes(&self) -> Vec<[[u32; 2]; 2]> {
        let sizes = |tile: &GpuTile| [tile.outline_size, tile.blur_size];
        self.tiles.iter().map(sizes).collect()
    }

    /// What the last build handed the GPU: every page's coverage, and every
    /// tile's scratch and atlas origins, sizes and radii. The masks depend on
    /// nothing else.
    pub(super) fn last_build(&self) -> (&[u8], &[u8]) {
        (&self.coverage, bytemuck::cast_slice(&self.tiles))
    }

    pub(super) fn last_pages(&self) -> usize {
        self.pages.len()
    }
}

fn row_bytes(scratch_size: u32) -> u32 {
    (scratch_size * BYTES_PER_TEXEL as u32).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
}

/// Write `bytes` to a retained buffer, growing it by doubling when they do not
/// fit.
pub(super) fn write_retained<'a>(
    device: &GpuDevice,
    uploads: &UploadQueue,
    buffer: &'a mut Option<GpuBuffer>,
    label: &'static str,
    usage: wgpu::BufferUsages,
    bytes: &[u8],
) -> &'a GpuBuffer {
    let needed = bytes.len() as u64;
    if buffer.as_ref().is_none_or(|buffer| buffer.size() < needed) {
        let _claim = postretro_memory::family(postretro_memory::Family::Ui);
        *buffer = Some(device.new_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: needed.next_power_of_two(),
            usage: usage | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        }));
    }
    let buffer = buffer.as_ref().expect("buffer created above");
    uploads.write_buffer(buffer, 0, bytes);
    buffer
}

impl Scratch {
    fn new(device: &GpuDevice, layout: &wgpu::BindGroupLayout, size: u32) -> Self {
        let _claim = postretro_memory::family(postretro_memory::Family::Ui);
        let texture = |label, format, usage| {
            let texture = device.new_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width: size,
                    height: size,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: usage | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            let view = texture.create_view(&Default::default());
            let bind_group = device.new_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(label),
                layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                }],
            });
            (texture, bind_group)
        };
        let (coverage, coverage_bind_group) = texture(
            "UI Text Shadow Coverage Scratch",
            MASK_FORMAT,
            wgpu::TextureUsages::COPY_DST,
        );
        let (horizontal, horizontal_bind_group) = texture(
            "UI Text Shadow Horizontal Scratch",
            HORIZONTAL_FORMAT,
            wgpu::TextureUsages::RENDER_ATTACHMENT,
        );
        Self {
            size,
            coverage,
            coverage_bind_group,
            horizontal,
            horizontal_bind_group,
        }
    }
}
