// One level's skies on the GPU: shared image blocks, the skip map, and a record for each sky and eye.
// See: context/lib/rendering_pipeline.md §7.3b · context/lib/resource_management.md §4.9

use glam::Vec3;
use postretro_level_format::sky::{SkyImageFormat, SkySection};
use postretro_render_cpu::sky::images::{BlockRun, FORMATS};
use postretro_render_cpu::sky::{
    DrawnControls, ImageLayout, LevelSky, PackedSky, SkyFrame, SkyMotion, SkyPlan, SkyView,
};

use crate::render::gpu_create::GpuCreate;
use crate::render::queue_writes::QueueWrites;
use crate::render::uploads::UploadQueue;
use crate::render::{GpuBuffer, GpuDevice, GpuTexture};

/// Who looks at the sky in a frame: each sees it from its own place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::render) enum SkyEye {
    Main,
    /// The planar mirror's, under the water.
    Mirror,
}

/// Lives with its level's resource set, and drops with it.
pub(in crate::render) struct SkyLevel {
    level: LevelSky,
    plans: Vec<SkyPlan>,
    /// Parallel to `plans`, one an eye in [`SkyEye`]'s order.
    views: Vec<[SkyRecord; 2]>,
    motion: SkyMotion,
    controls: DrawnControls,
    /// Each control's value at level load.
    starts: Vec<f32>,
    /// Off only where a capture or a test asks: skipping changes no pixel.
    skipping: bool,
    _images: [GpuTexture; FORMATS.len()],
    _skip_map: GpuBuffer,
}

/// One sky's record for one eye, with every binding its draw needs.
struct SkyRecord {
    record: GpuBuffer,
    bind_group: wgpu::BindGroup,
}

impl SkyLevel {
    pub(super) fn new(
        device: &GpuDevice,
        writes: &dyn QueueWrites,
        layout: &wgpu::BindGroupLayout,
        section: &SkySection,
    ) -> Self {
        let blocks = ImageLayout::of(section);
        let images = FORMATS.map(|format| new_blocks(device, writes, &blocks, format));
        // Each image goes up and is let go before the next is decoded.
        let level = LevelSky::read(section, |index, image| {
            let texture = &images[image.format as usize];
            blocks.lay(index, image, |run| {
                write_blocks(writes, texture, image.format, &run);
            });
        });
        let packed = PackedSky::new(&level, &blocks);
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
        let record = |label| {
            let record = device.new_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: size_of::<SkyFrame>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let texture = |binding: u32, view| wgpu::BindGroupEntry {
                binding,
                resource: wgpu::BindingResource::TextureView(view),
            };
            let bind_group = device.new_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(label),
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
        };
        let records = packed
            .plans
            .iter()
            .map(|_| ["Sky Record", "Sky Mirror Record"].map(record))
            .collect();
        Self {
            controls: DrawnControls::standing_at(level.start_values()),
            starts: level.start_values(),
            level,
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

    pub(in crate::render) fn bind_group(&self, sky: usize, eye: SkyEye) -> &wgpu::BindGroup {
        &self.views[sky][eye as usize].bind_group
    }

    /// Values in the order of the level's controls; any it lacks keep theirs.
    pub(in crate::render) fn set_controls(&mut self, values: &[f32]) {
        self.controls.set_values(values);
    }

    /// Controls `drawn` does not reach, which only a previewed sky can hold,
    /// stand at their starts.
    pub(in crate::render) fn draw_controls(&mut self, drawn: &DrawnControls) {
        self.controls.clone_from(drawn);
        let reached = self.controls.values.len();
        if let Some(rest) = self.starts.get(reached..) {
            self.controls.values.extend_from_slice(rest);
            self.controls.streaks.extend_from_slice(rest);
        }
    }

    /// How far every layer has drifted, for the sky that replaces this one.
    #[cfg(any(test, feature = "dev-tools"))]
    pub(in crate::render) fn carried_motion(&self) -> (Vec<usize>, SkyMotion) {
        (self.shape(), self.motion.clone())
    }

    /// Goes on from `carried`'s drift where every sky has as many layers as it
    /// had; otherwise each layer stands where the clock puts it.
    #[cfg(any(test, feature = "dev-tools"))]
    pub(in crate::render) fn carry_motion(&mut self, (shape, motion): (Vec<usize>, SkyMotion)) {
        if shape == self.shape() {
            self.motion = motion;
        }
    }

    #[cfg(any(test, feature = "dev-tools"))]
    fn shape(&self) -> Vec<usize> {
        self.level
            .skies
            .iter()
            .map(|sky| sky.layers.len())
            .collect()
    }

    /// Colour, normal and order blocks.
    #[cfg(test)]
    pub(super) fn images(&self) -> &[GpuTexture] {
        &self._images
    }

    #[cfg(any(test, feature = "capture"))]
    pub(in crate::render) fn set_skipping(&mut self, skipping: bool) {
        self.skipping = skipping;
    }

    /// Every sky's record as `eye` sees it at `seconds` on the animation clock,
    /// and as `mirror` does where a mirror looks too: one sky, at one moment.
    pub(in crate::render) fn write_views(
        &mut self,
        queue: &UploadQueue,
        eye: Vec3,
        mirror: Option<Vec3>,
        seconds: f64,
    ) {
        self.motion
            .advance_to(seconds, &self.level, &self.controls.values);
        for (index, (plan, views)) in self.plans.iter().zip(&self.views).enumerate() {
            for (view, eye) in views.iter().zip([Some(eye), mirror]) {
                let Some(eye) = eye else {
                    continue;
                };
                let frame = SkyFrame::pack(
                    plan,
                    index,
                    &self.motion,
                    &SkyView {
                        eye,
                        seconds,
                        controls: &self.controls,
                        skipping: self.skipping,
                    },
                );
                queue.write_buffer(&view.record, 0, bytemuck::bytes_of(&frame));
            }
        }
    }
}

/// The texture array one format's images share, clear until they are written.
fn new_blocks(
    device: &GpuDevice,
    writes: &dyn QueueWrites,
    blocks: &ImageLayout,
    format: SkyImageFormat,
) -> GpuTexture {
    let (label, texel) = match format {
        SkyImageFormat::Colour => ("Sky Colour Blocks", wgpu::TextureFormat::Rgba8UnormSrgb),
        SkyImageFormat::Normal => ("Sky Normal Blocks", wgpu::TextureFormat::Rg8Unorm),
        SkyImageFormat::Order => ("Sky Order Blocks", wgpu::TextureFormat::R8Uint),
    };
    let atlas = blocks.atlas(format);
    let texture = device.new_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: atlas.width,
            height: atlas.height,
            depth_or_array_layers: atlas.pages,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: texel,
        usage: wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_DST
            | if cfg!(test) {
                wgpu::TextureUsages::COPY_SRC
            } else {
                wgpu::TextureUsages::empty()
            },
        view_formats: &[],
    });
    writes.zero_new_layers(&texture, 0..atlas.pages);
    texture
}

fn write_blocks(
    writes: &dyn QueueWrites,
    texture: &wgpu::Texture,
    format: SkyImageFormat,
    run: &BlockRun<'_>,
) {
    let [x, y, z] = run.at;
    let bytes_per_row = run.width * format.texel_bytes() as u32;
    let height = run.bytes.len() as u32 / bytes_per_row;
    writes.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: wgpu::Origin3d { x, y, z },
            aspect: wgpu::TextureAspect::All,
        },
        run.bytes,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(bytes_per_row),
            rows_per_image: Some(height),
        },
        wgpu::Extent3d {
            width: run.width,
            height,
            depth_or_array_layers: 1,
        },
    );
}
