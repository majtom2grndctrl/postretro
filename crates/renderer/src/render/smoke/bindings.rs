// Billboard sprite bind-group layout entries, and the group-6 instance window
// with its dynamic-offset alignment.
// See: context/lib/rendering_pipeline.md §7.4

use std::num::NonZeroU64;

use postretro_render_cpu::smoke::SPRITE_INSTANCE_SIZE;

use crate::render::GpuDevice;
use crate::render::gpu_create::GpuCreate;

/// Storage-buffer dynamic-offset alignment required by wgpu / WebGPU
/// (`min_storage_buffer_offset_alignment`, 256 on every targeted backend).
/// Each collection's region in the shared instance buffer starts at a multiple
/// of this so it can be addressed by a group-6 dynamic offset. Instances pack at
/// `SPRITE_INSTANCE_SIZE` *within* a region; the padding after its last one is
/// never drawn.
pub(super) const STORAGE_DYNAMIC_OFFSET_ALIGNMENT: usize = 256;

/// Round `bytes` up to the next multiple of `STORAGE_DYNAMIC_OFFSET_ALIGNMENT`.
pub(in crate::render) fn align_up_to_dynamic_offset(bytes: usize) -> usize {
    bytes.div_ceil(STORAGE_DYNAMIC_OFFSET_ALIGNMENT) * STORAGE_DYNAMIC_OFFSET_ALIGNMENT
}

/// Build the group-6 bind group over a fixed-size *window* of the instance
/// buffer. The binding is declared `has_dynamic_offset: true`, so this single
/// bind group is reused for every collection in a frame —
/// `set_bind_group(6, .., &[offset])` rebases `sprites[0]` in the shader to each
/// collection's 256-byte-aligned region.
///
/// The bound `size` is an explicit window (NOT `as_entire_binding`). wgpu
/// (verified through wgpu-core 30) derives
/// `maximum_dynamic_offset = buffer.size - window` for a binding at offset 0, and
/// `set_bind_group` errors when any dynamic offset exceeds that maximum. With
/// `as_entire_binding` the window equals the whole buffer, so the maximum is 0
/// and any collection at offset ≥ 256 would be rejected. Binding an explicit
/// window strictly smaller than the buffer leaves headroom
/// (`buffer.size - window`) for the per-collection dynamic offsets. The caller
/// guarantees `window <= buffer.size`, `window` is a multiple of the 256-byte
/// storage alignment, and every collection's offset is `<= buffer.size - window`.
/// Rebuilt when the buffer object changes (growth) or the window changes.
pub(in crate::render) fn build_instance_bind_group(
    device: &GpuDevice,
    layout: &wgpu::BindGroupLayout,
    buffer: &wgpu::Buffer,
    window: u64,
) -> wgpu::BindGroup {
    device.new_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("Sprite Instance Bind Group"),
        layout,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                buffer,
                offset: 0,
                size: Some(NonZeroU64::new(window).expect("instance window must be non-zero")),
            }),
        }],
    })
}

/// Group 1 (sprite-frame array) BGL entries: sprite texture (binding 0, FRAGMENT) +
/// sampler (binding 1, FRAGMENT) + draw-params uniform (binding 2,
/// VERTEX | FRAGMENT — both stages read its glint terms) + optional slot
/// arrays (bindings 3/4, FRAGMENT) + pixel-grid uniform (binding 5, VERTEX). No
/// storage buffers here. GPU-free so the billboard vertex storage-buffer budget
/// can sum it without a device.
pub(in crate::render) fn sprite_sheet_bind_group_layout_entries() -> [wgpu::BindGroupLayoutEntry; 6]
{
    [
        wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2Array,
                multisampled: false,
            },
            count: None,
        },
        wgpu::BindGroupLayoutEntry {
            binding: 1,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            count: None,
        },
        wgpu::BindGroupLayoutEntry {
            binding: 2,
            visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        },
        wgpu::BindGroupLayoutEntry {
            binding: 3,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2Array,
                multisampled: false,
            },
            count: None,
        },
        wgpu::BindGroupLayoutEntry {
            binding: 4,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2Array,
                multisampled: false,
            },
            count: None,
        },
        wgpu::BindGroupLayoutEntry {
            binding: 5,
            visibility: wgpu::ShaderStages::VERTEX,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        },
    ]
}

/// Group 6 (sprite instance) BGL entry: the single shared per-sprite instance
/// storage buffer, read by the vertex stage (`sprites[sprite_index]`). This is the
/// only group-6 storage buffer and one of the eight VERTEX-read storage buffers in
/// the Billboard Pipeline Layout (five live in group 2, two in group 3).
/// `VERTEX`-only visibility: the fragment stage never reads instances. GPU-free for the budget sum.
pub(in crate::render) fn sprite_instance_bind_group_layout_entries()
-> [wgpu::BindGroupLayoutEntry; 1] {
    [wgpu::BindGroupLayoutEntry {
        binding: 0,
        visibility: wgpu::ShaderStages::VERTEX,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only: true },
            has_dynamic_offset: true,
            min_binding_size: NonZeroU64::new(SPRITE_INSTANCE_SIZE as u64),
        },
        count: None,
    }]
}
