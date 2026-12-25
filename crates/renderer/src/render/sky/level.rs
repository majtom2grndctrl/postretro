// One level's skies on the GPU: shared image blocks, the skip map, and a record for each sky.
// See: context/plans/in-progress/living-sky-contract.md (Draw)

use glam::Vec3;
use postretro_render_cpu::sky::description::SkyImageFormat;
use postretro_render_cpu::sky::images::BlockAtlas;
use postretro_render_cpu::sky::{LevelSky, PackedSky, SkyFrame, SkyMotion, SkyPlan, SkyView};

use crate::render::gpu_create::GpuCreate;
use crate::render::queue_writes::QueueWrites;
use crate::render::uploads::UploadQueue;
use crate::render::{GpuBuffer, GpuDevice, GpuTexture};

/// Lives with its level's resource set, and drops with it.
pub(in crate::render) struct SkyLevel {
    level: LevelSky,
    plans: Vec<SkyPlan>,
    /// Parallel to `plans`.
    views: Vec<SkyRecord>,
    motion: SkyMotion,
    controls: Vec<f32>,
    plays: Vec<u32>,
    /// Off only where a capture or a test asks: skipping changes no pixel.
    skipping: bool,
    _images: [GpuTexture; 3],
    _skip_map: GpuBuffer,
}

/// One sky's record for one eye, with every binding its draw needs. The mirror
/// takes another of its own.
struct SkyRecord {
    record: GpuBuffer,
    bind_group: wgpu::BindGroup,
}

impl SkyLevel {
    pub(super) fn new(
        device: &GpuDevice,
        writes: &dyn QueueWrites,
        layout: &wgpu::BindGroupLayout,
        sky: &LevelSky,
    ) -> Self {
        let packed = PackedSky::new(sky);
        let images = [
            &packed.images.colour,
            &packed.images.normal,
            &packed.images.order,
        ]
        .map(|atlas| upload(device, writes, atlas));
        let views = images.each_ref().map(|image| {
            image.create_view(&wgpu::TextureViewDescriptor {
                // One page alone would view as a plain 2D texture.
                dimension: Some(wgpu::TextureViewDimension::D2Array),
                ..Default::default()
            })
        });
        let skip_map = device.new_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Sky Skip Map"),
            contents: bytemuck::cast_slice(&packed.skip),
            usage: wgpu::BufferUsages::STORAGE,
        });
        let records = packed
            .plans
            .iter()
            .map(|_| {
                let record = device.new_buffer(&wgpu::BufferDescriptor {
                    label: Some("Sky Record"),
                    size: size_of::<SkyFrame>() as u64,
                    usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                let texture = |binding: u32, view| wgpu::BindGroupEntry {
                    binding,
                    resource: wgpu::BindingResource::TextureView(view),
                };
                let bind_group = device.new_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("Sky Bind Group"),
                    layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: record.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: skip_map.as_entire_binding(),
                        },
                        texture(2, &views[0]),
                        texture(3, &views[1]),
                        texture(4, &views[2]),
                    ],
                });
                SkyRecord { record, bind_group }
            })
            .collect();
        Self {
            controls: sky.start_values(),
            plays: vec![0; sky.controls.len()],
            level: sky.clone(),
            plans: packed.plans,
            views: records,
            motion: SkyMotion::default(),
            skipping: true,
            _images: images,
            _skip_map: skip_map,
        }
    }

    /// The sky material bucket `bucket` wears.
    pub(in crate::render) fn sky_of(&self, bucket: u32) -> Option<usize> {
        self.level.sky_of(bucket)
    }

    pub(in crate::render) fn count(&self) -> usize {
        self.views.len()
    }

    pub(in crate::render) fn bind_group(&self, sky: usize) -> &wgpu::BindGroup {
        &self.views[sky].bind_group
    }

    /// Values in the order of the level's controls; any it lacks keep theirs.
    pub(in crate::render) fn set_controls(&mut self, values: &[f32]) {
        for (control, &value) in self.controls.iter_mut().zip(values) {
            *control = value;
        }
    }

    #[cfg(any(test, feature = "capture"))]
    pub(in crate::render) fn set_skipping(&mut self, skipping: bool) {
        self.skipping = skipping;
    }

    /// Every sky's record as `eye` sees it at `seconds` on the animation clock.
    pub(in crate::render) fn write_view(&mut self, queue: &UploadQueue, eye: Vec3, seconds: f64) {
        self.motion.advance_to(seconds, &self.level, &self.controls);
        for (index, (plan, view)) in self.plans.iter().zip(&self.views).enumerate() {
            let frame = SkyFrame::pack(
                plan,
                index,
                &self.motion,
                &SkyView {
                    eye,
                    seconds,
                    controls: &self.controls,
                    plays: &self.plays,
                    skipping: self.skipping,
                },
            );
            queue.write_buffer(&view.record, 0, bytemuck::bytes_of(&frame));
        }
    }
}

fn upload(device: &GpuDevice, writes: &dyn QueueWrites, atlas: &BlockAtlas) -> GpuTexture {
    let (label, format) = match atlas.format {
        SkyImageFormat::Colour => ("Sky Colour Blocks", wgpu::TextureFormat::Rgba8UnormSrgb),
        SkyImageFormat::Normal => ("Sky Normal Blocks", wgpu::TextureFormat::Rg8Unorm),
        SkyImageFormat::Order => ("Sky Order Blocks", wgpu::TextureFormat::R8Uint),
    };
    device.new_texture_with_data(
        writes,
        &wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width: atlas.width,
                height: atlas.height,
                depth_or_array_layers: atlas.pages,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        },
        wgpu::util::TextureDataOrder::LayerMajor,
        &atlas.bytes,
    )
}
