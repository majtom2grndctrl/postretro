// The sky shader's wrap against whole-number division, on the adapter that runs it.
// See: context/lib/testing_guide.md §3

use postretro_level_format::sky::MAX_SKY_IMAGE_SIDE;
use wgpu::util::DeviceExt;

use crate::render::gpu_test_harness::{gpu_or_skip, wgsl_function};

/// As far as `wrapped`'s comment in `sky.wgsl` says it is exact.
const REACH: u32 = 1_500_000;
/// The least and most an image has a side, on and off a power of two, and the
/// hardest between: within `REACH`, 5859 fails first, at a division 2.8 ULP out.
const SIZES: [i32; 9] = [
    1,
    3,
    7,
    256,
    1000,
    4095,
    5859,
    MAX_SKY_IMAGE_SIDE as i32 - 1,
    MAX_SKY_IMAGE_SIDE as i32,
];
const GROUP: u32 = 64;

// A float quotient one step out reads off the image, and how exact a division is
// depends on the adapter.
#[test]
fn the_shaders_wrap_is_exact_for_every_cell_in_its_reach() {
    let Some(ctx) = gpu_or_skip("sky wrap") else {
        return;
    };
    let groups = (2 * REACH + 1).div_ceil(GROUP);
    let sizes = SIZES.map(|size| size.to_string()).join(", ");
    let source = format!(
        "@group(0) @binding(0) var<storage, read_write> found: array<atomic<u32>, 2>;\n\
         {wrapped}\n\
         @compute @workgroup_size({GROUP})\n\
         fn main(@builtin(global_invocation_id) id: vec3<u32>) {{\n\
             let value = i32(id.x) - {REACH};\n\
             var sizes = array<i32, {count}>({sizes});\n\
             for (var at = 0u; at < {count}u; at++) {{\n\
                 let size = sizes[at];\n\
                 let whole = ((value % size) + size) % size;\n\
                 atomicAdd(&found[u32(wrapped(value, size) != whole)], 1u);\n\
             }}\n\
         }}\n",
        wrapped = wgsl_function(super::SKY_SHADER_SOURCE, "wrapped"),
        count = SIZES.len(),
    );
    let device = &ctx.device;
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("sky wrap"),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some("sky wrap"),
        layout: None,
        module: &module,
        entry_point: Some("main"),
        compilation_options: Default::default(),
        cache: None,
    });
    let found = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("sky wrap counts"),
        contents: &[0; 8],
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
    });
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("sky wrap readback"),
        size: 8,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: found.as_entire_binding(),
        }],
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_compute_pass(&Default::default());
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &bind, &[]);
        pass.dispatch_workgroups(groups, 1, 1);
    }
    encoder.copy_buffer_to_buffer(&found, 0, &readback, 0, 8);
    ctx.queue.submit([encoder.finish()]);
    let slice = readback.slice(..);
    slice.map_async(wgpu::MapMode::Read, |mapped| mapped.expect("map"));
    device
        .poll(wgpu::PollType::wait_indefinitely())
        .expect("poll");
    let counts: Vec<u32> = bytemuck::pod_collect_to_vec(&slice.get_mapped_range().expect("mapped"));
    let asked = groups * GROUP * SIZES.len() as u32;
    assert_eq!(
        counts,
        [asked, 0],
        "wraps that agree, then those that do not"
    );
}
