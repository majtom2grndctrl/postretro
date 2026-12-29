// Shared headless GPU harness (device, skip policy, kept pipelines, named cases,
// RGBA8 readback) and WGSL text extractors.
// See: context/lib/testing_guide.md §3, §4

use std::cell::RefCell;
use std::collections::HashMap;

use super::uploads::UploadQueue;
use crate::render::GpuDevice;

/// A headless `wgpu` device + queue for offscreen rendering. No surface, no
/// window — the golden tests render into a `COPY_SRC` texture and read it back.
pub(crate) struct GpuCtx {
    pub device: GpuDevice,
    pub queue: wgpu::Queue,
}

/// A [`GpuCtx`] that keeps the pipelines it builds, by shader source.
/// Compiling one outweighs the draws it serves, so a harness that draws many
/// cases through one shader builds its pipeline once a test.
pub(crate) struct PipelineCtx {
    gpu: GpuCtx,
    pipelines: RefCell<HashMap<String, wgpu::RenderPipeline>>,
}

impl PipelineCtx {
    /// [`gpu_or_skip`], keeping pipelines.
    pub fn or_skip(test: &str) -> Option<Self> {
        Some(Self {
            gpu: gpu_or_skip(test)?,
            pipelines: RefCell::default(),
        })
    }

    /// `source`'s pipeline, from `build` when first asked for. Everything
    /// else `build` sets must be the same for every use of `source`.
    pub fn pipeline(
        &self,
        source: &str,
        build: impl FnOnce() -> wgpu::RenderPipeline,
    ) -> wgpu::RenderPipeline {
        let mut built = self.pipelines.borrow_mut();
        if let Some(pipeline) = built.get(source) {
            return pipeline.clone();
        }
        built.entry(source.to_owned()).or_insert(build()).clone()
    }
}

/// A case of one test, on the setup it shares, beside its name.
pub(crate) type NamedCase<T> = (&'static str, fn(&mut T));

/// [`NamedCase`]s from functions. One that fails hides those after it, so the
/// test prints each name before it runs.
macro_rules! named_cases {
    ($($case:ident),+ $(,)?) => {
        [$((stringify!($case), $case)),+]
    };
}
pub(crate) use named_cases;

impl std::ops::Deref for PipelineCtx {
    type Target = GpuCtx;

    fn deref(&self) -> &GpuCtx {
        &self.gpu
    }
}

/// Build a headless device, or `None` when no adapter is available (the
/// headless-CI case, testing_guide §3). Every caller self-skips on `None` so
/// adapter absence can never be the thing that fails CI; `gpu_or_skip` adds the
/// `POSTRETRO_REQUIRE_GPU` override.
pub(crate) fn try_init_gpu() -> Option<GpuCtx> {
    try_init_gpu_with_features(wgpu::Features::empty())
}

pub(crate) fn try_init_gpu_with_features(required_features: wgpu::Features) -> Option<GpuCtx> {
    try_init_gpu_with(required_features, wgpu::Limits::default())
}

/// A device whose reported limits are `required_limits`, so code that sizes
/// itself from `device.limits()` (glyphon's atlas) sees the pinned values.
pub(crate) fn try_init_gpu_with_limits(required_limits: wgpu::Limits) -> Option<GpuCtx> {
    try_init_gpu_with(wgpu::Features::empty(), required_limits)
}

pub(crate) fn try_init_gpu_with(
    required_features: wgpu::Features,
    required_limits: wgpu::Limits,
) -> Option<GpuCtx> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::PRIMARY,
        // Shader debug info is slow to write, and no test reads it. On Vulkan the
        // flag also routes the driver layers' messages to the log; wgpu's own
        // validation stays on.
        flags: wgpu::InstanceFlags::from_build_config() - wgpu::InstanceFlags::DEBUG,
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });
    let adapter = match pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        compatible_surface: None,
        force_fallback_adapter: false,
        apply_limit_buckets: false,
    })) {
        Ok(adapter) => adapter,
        Err(error) => {
            eprintln!("GPU test skipped: no adapter available ({error})");
            return None;
        }
    };
    if !adapter.features().contains(required_features) {
        eprintln!("GPU test skipped: adapter lacks {required_features:?}");
        return None;
    }
    let identity = adapter.get_info();
    eprintln!("[UploadAdapter] {} {:?}", identity.name, identity.backend);
    let (device, queue) =
        match pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("GPU test harness Device"),
            required_features,
            required_limits,
            ..Default::default()
        })) {
            Ok(gpu) => gpu,
            Err(error) => {
                eprintln!("GPU test skipped: device unavailable ({error})");
                return None;
            }
        };
    Some(GpuCtx {
        device: GpuDevice::new(device),
        queue,
    })
}

/// A GPU, or `None` after saying `test` skipped. Under `POSTRETRO_REQUIRE_GPU`
/// (any non-empty value other than `0`) a missing adapter panics instead, so a
/// run that must prove something on an adapter cannot pass by skipping.
pub(crate) fn gpu_or_skip(test: &str) -> Option<GpuCtx> {
    gpu_with_features_or_skip(test, wgpu::Features::empty())
}

/// [`gpu_or_skip`] for a BC-capable adapter, which the lightmap and shadowmask
/// pools need.
pub(crate) fn bc_gpu_or_skip(test: &str) -> Option<GpuCtx> {
    gpu_with_features_or_skip(test, wgpu::Features::TEXTURE_COMPRESSION_BC)
}

/// [`gpu_or_skip`] for an adapter with both timestamp features GPU timing
/// uses: pass-descriptor and inside-encoder timestamps.
#[cfg(feature = "dev-tools")]
pub(crate) fn timestamp_gpu_or_skip(test: &str) -> Option<GpuCtx> {
    gpu_with_features_or_skip(
        test,
        wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS,
    )
}

fn gpu_with_features_or_skip(test: &str, required_features: wgpu::Features) -> Option<GpuCtx> {
    if let Some(ctx) = try_init_gpu_with_features(required_features) {
        return Some(ctx);
    }
    let adapter = if required_features.is_empty() {
        "GPU adapter".to_string()
    } else {
        format!("GPU adapter with {required_features:?}")
    };
    assert!(
        !gpu_required(),
        "{test}: POSTRETRO_REQUIRE_GPU is set but no {adapter} is available"
    );
    eprintln!("skipping {test}: no {adapter} available");
    None
}

/// Bytes `device` holds in live resources labelled one of `labels`, of
/// `lifetime` alone when one is given.
pub(crate) fn live_label_bytes(
    device: &GpuDevice,
    lifetime: Option<postretro_memory::Lifetime>,
    labels: &[&str],
) -> u64 {
    device
        .ledger()
        .snapshot()
        .rows
        .iter()
        .filter(|row| row.state == postretro_memory::RowState::Live)
        .map(|row| &row.row)
        .filter(|row| lifetime.is_none_or(|lifetime| row.lifetime == lifetime))
        .filter(|row| {
            row.label
                .as_deref()
                .is_some_and(|label| labels.contains(&label))
        })
        .map(|row| row.bytes)
        .sum()
}

fn gpu_required() -> bool {
    std::env::var("POSTRETRO_REQUIRE_GPU").is_ok_and(|value| !value.is_empty() && value != "0")
}

/// A full offscreen renderer, or `None` after saying `test` skipped, under the
/// same `POSTRETRO_REQUIRE_GPU` policy as [`gpu_or_skip`]. An adapter that is
/// present but fails renderer init always fails the test.
pub(crate) fn offscreen_renderer_or_skip(
    test: &str,
    width: u32,
    height: u32,
) -> Option<super::Renderer> {
    renderer_or_skip(test, super::Renderer::new_offscreen_for_test(width, height))
}

/// [`offscreen_renderer_or_skip`] whose install-pipeline build waits on the
/// upload thread until the returned handle is released or dropped.
pub(crate) fn offscreen_renderer_holding_pipeline_build_or_skip(
    test: &str,
    width: u32,
    height: u32,
) -> Option<(
    super::Renderer,
    super::install_pipelines::PipelineBuildRelease,
)> {
    renderer_or_skip(
        test,
        super::Renderer::new_offscreen_holding_pipeline_build(width, height),
    )
}

fn renderer_or_skip<T>(test: &str, built: anyhow::Result<T>) -> Option<T> {
    match built {
        Ok(renderer) => Some(renderer),
        Err(error) if error.to_string().contains("requires a GPU adapter") => {
            assert!(
                !gpu_required(),
                "{test}: POSTRETRO_REQUIRE_GPU is set but no GPU adapter is available ({error:#})"
            );
            eprintln!("skipping {test}: no GPU adapter available");
            None
        }
        Err(error) => {
            panic!("{test}: adapter present but renderer initialization failed: {error:#}")
        }
    }
}

/// A read-back RGBA8 pixel grid, de-padded to a tight `width*4` stride. Carries
/// `height` so callers can iterate full rows/columns (the multi-layer golden's
/// per-band ink scan needs it; the half-split golden only uses `width`).
pub(crate) struct Readback {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

impl Readback {
    /// The RGBA bytes at `(x, y)`.
    pub fn at(&self, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * self.width + x) * 4) as usize;
        [
            self.pixels[i],
            self.pixels[i + 1],
            self.pixels[i + 2],
            self.pixels[i + 3],
        ]
    }
}

/// Copy `texture` to a mappable buffer (respecting the 256-byte row alignment),
/// submit `encoder`, map, and de-pad into a tight `width*4` RGBA8 buffer, wrapped
/// in a `Readback`. Consumes the caller's `encoder` (the texture-to-buffer copy is
/// the last command it records) and blocks on the map via a `pollster`-style
/// channel + `device.poll`.
pub(crate) fn read_texture_rgba8(
    ctx: &GpuCtx,
    texture: &wgpu::Texture,
    width: u32,
    height: u32,
    encoder: wgpu::CommandEncoder,
) -> Readback {
    read_texture_rgba8_with_submit(ctx, texture, width, height, encoder, |command| {
        ctx.queue.submit([command]);
    })
}

/// Read pixels from work whose renderer-owned writes use the deferred batch.
/// Pixel assertions also prove that the upload copies executed before the draws.
pub(crate) fn read_texture_rgba8_staged(
    ctx: &GpuCtx,
    uploads: &UploadQueue,
    texture: &wgpu::Texture,
    width: u32,
    height: u32,
    encoder: wgpu::CommandEncoder,
) -> Readback {
    let before = uploads.counts();
    assert!(
        before.writes > 0,
        "golden must exercise staged renderer writes"
    );
    assert_eq!(before.direct_writes, 0);
    let pixels = read_texture_rgba8_with_submit(ctx, texture, width, height, encoder, |command| {
        uploads.submit([command]);
    });
    let after = uploads.counts();
    assert_eq!(after.submits, before.submits + 1);
    assert_eq!(after.batches, before.batches + 1);
    assert!(after.copies > before.copies);
    uploads.assert_empty("golden frame exit");
    pixels
}

fn read_texture_rgba8_with_submit(
    ctx: &GpuCtx,
    texture: &wgpu::Texture,
    width: u32,
    height: u32,
    mut encoder: wgpu::CommandEncoder,
    submit: impl FnOnce(wgpu::CommandBuffer),
) -> Readback {
    let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    let unpadded = width * 4;
    let padded = unpadded.div_ceil(align) * align;

    let buffer = ctx.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("GPU test harness readback"),
        size: (padded * height) as u64,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });

    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded),
                rows_per_image: Some(height),
            },
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
    submit(encoder.finish());

    let slice = buffer.slice(..);
    let (tx, rx) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |r| {
        tx.send(r).ok();
    });
    ctx.device
        .poll(wgpu::PollType::wait_indefinitely())
        .expect("poll");
    rx.recv().expect("map channel").expect("map ok");

    let data = slice
        .get_mapped_range()
        .expect("buffer mapped for readback");
    let mut tight = Vec::with_capacity((unpadded * height) as usize);
    for row in 0..height {
        let start = (row * padded) as usize;
        tight.extend_from_slice(&data[start..start + unpadded as usize]);
    }
    drop(data);
    buffer.unmap();

    Readback {
        width,
        height,
        pixels: tight,
    }
}

/// The text of `header` (`fn name(` or `struct Name {`) through the brace that
/// closes it in `source`. A struct keeps its trailing `;`. The WGSL extractors
/// serve harnesses that splice production shader functions into a test shader.
pub(crate) fn wgsl_item<'a>(source: &'a str, header: &str) -> &'a str {
    let start = source
        .find(header)
        .unwrap_or_else(|| panic!("the WGSL source must declare `{header}`"));
    let open = start + source[start..].find('{').expect("item body");
    let mut depth = 0usize;
    for (offset, ch) in source[open..].char_indices() {
        match ch {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    let end = open + offset + 1;
                    let end = if source[end..].starts_with(';') {
                        end + 1
                    } else {
                        end
                    };
                    return &source[start..end];
                }
            }
            _ => {}
        }
    }
    panic!("`{header}` body never closes");
}

/// The text of `fn name(` through its matching closing brace in `source`.
pub(crate) fn wgsl_function<'a>(source: &'a str, name: &str) -> &'a str {
    wgsl_item(source, &format!("fn {name}("))
}

/// The module-scope `const NAME: …;` line of `source`.
pub(crate) fn wgsl_const_line<'a>(source: &'a str, name: &str) -> &'a str {
    source
        .lines()
        .find(|line| line.starts_with(&format!("const {name}:")))
        .unwrap_or_else(|| panic!("the WGSL source must declare `{name}`"))
}

/// The first `size` bytes (a multiple of 16) of a renderer-owned `UNIFORM`
/// buffer as the GPU holds them, read through a compute copy into a storage
/// buffer: production uniforms carry no `COPY_SRC`. Submits and waits.
pub(crate) fn read_uniform_bytes(
    renderer: &super::Renderer,
    buffer: &wgpu::Buffer,
    size: u64,
) -> Vec<u8> {
    assert_eq!(size % 16, 0, "whole vec4 words");
    let words = size / 16;
    let source = format!(
        "struct Words {{ values: array<vec4<u32>, {words}>, }}\n\
         @group(0) @binding(0) var<uniform> input: Words;\n\
         @group(0) @binding(1) var<storage, read_write> output: Words;\n\
         @compute @workgroup_size(1)\n\
         fn main() {{ output = input; }}\n"
    );
    let device = &renderer.device;
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("uniform readback"),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some("uniform readback"),
        layout: None,
        module: &shader,
        entry_point: Some("main"),
        compilation_options: Default::default(),
        cache: None,
    });
    let output = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("uniform readback output"),
        size,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    });
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("uniform readback staging"),
        size,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer,
                    offset: 0,
                    size: std::num::NonZeroU64::new(size),
                }),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: output.as_entire_binding(),
            },
        ],
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: None,
            timestamp_writes: None,
        });
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &bind, &[]);
        pass.dispatch_workgroups(1, 1, 1);
    }
    encoder.copy_buffer_to_buffer(&output, 0, &readback, 0, size);
    renderer
        .queue
        .submit_unbatched([encoder.finish()], "uniform readback");
    let slice = readback.slice(..);
    let (tx, rx) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |result| {
        tx.send(result).ok();
    });
    device
        .poll(wgpu::PollType::wait_indefinitely())
        .expect("poll");
    rx.recv().expect("map callback").expect("map");
    let bytes = slice.get_mapped_range().expect("mapped").to_vec();
    readback.unmap();
    bytes
}
