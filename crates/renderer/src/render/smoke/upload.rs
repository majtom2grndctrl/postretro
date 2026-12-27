// Per-frame sprite instance upload: the frame's buffer layout, and the growth
// and writes of the shared instance buffer.
// See: context/lib/rendering_pipeline.md §7.4

use postretro_foundation::ParticleBlend;
use postretro_render_cpu::smoke::SPRITE_INSTANCE_SIZE;

use super::SmokePass;
use super::bindings::{align_up_to_dynamic_offset, build_instance_bind_group};
use crate::render::GpuDevice;
use crate::render::gpu_create::GpuCreate;

/// One collection's sprites of one blend this frame, as packed
/// `SpriteInstance` bytes.
#[derive(Clone, Copy, Debug)]
pub struct SpriteCollectionDraw<'a> {
    pub collection: &'a str,
    pub blend: ParticleBlend,
    pub instances: &'a [u8],
}

/// Per-frame layout for the shared instance buffer: each draw's
/// 256-byte-aligned start offset (the dynamic offset passed at draw time) and
/// its live-sprite count (drives the `count * 6` vertex range). Computed in
/// the draws' order; offsets accumulate by each region's *padded* size.
pub(in crate::render) struct CollectionPlacement<'a> {
    pub(super) collection: &'a str,
    pub(in crate::render) blend: ParticleBlend,
    pub(super) packed_bytes: &'a [u8],
    pub(super) offset: u32,
    pub(super) live_count: u32,
}

/// The byte layout of one frame's collections in the shared instance buffer.
pub(super) struct FrameLayout<'a> {
    /// Per-draw 256-byte-aligned placements, in the draws' order.
    pub(super) placements: Vec<CollectionPlacement<'a>>,
    /// The largest single collection's *padded* region this frame. The group-6
    /// bind-group window must be at least this so every collection's draw stays
    /// inside the bound storage slice (invariant 1). Always a multiple of the
    /// 256-byte storage alignment (it is a max of `align_up_to_dynamic_offset`
    /// values, which are 256-multiples).
    pub(super) frame_max_region: usize,
    /// Start offset of the last collection — the largest dynamic offset
    /// `upload_instances` will pass to `set_bind_group`. wgpu requires every dynamic
    /// offset `<= maximum_dynamic_offset = capacity - window`, so this is the
    /// binding constraint that sizes the buffer (invariant 2).
    pub(super) last_offset: usize,
}

/// Plan the frame's buffer layout. Returns the per-collection placements plus
/// the two values `upload_instances` needs to size the buffer and the dynamic-offset
/// window: `frame_max_region` (the largest padded region) and `last_offset` (the
/// largest dynamic offset). Collections with zero live sprites are skipped.
/// Returns `None` when nothing is drawable this frame.
///
/// Capacity is no longer folded in here: the buffer is sized in `upload_instances`
/// from a *monotonic* window, so the capacity formula lives next to the growth
/// logic that owns the window.
pub(super) fn plan_frame_layout<'a>(draws: &[SpriteCollectionDraw<'a>]) -> Option<FrameLayout<'a>> {
    let mut placements = Vec::new();
    let mut cursor = 0usize;
    let mut frame_max_region = 0usize;
    for draw in draws {
        let live_count = draw.instances.len() / SPRITE_INSTANCE_SIZE;
        if live_count == 0 {
            continue;
        }
        let region = align_up_to_dynamic_offset(live_count * SPRITE_INSTANCE_SIZE);
        frame_max_region = frame_max_region.max(region);
        placements.push(CollectionPlacement {
            collection: draw.collection,
            blend: draw.blend,
            packed_bytes: draw.instances,
            offset: cursor as u32,
            live_count: live_count as u32,
        });
        cursor += region;
    }
    if placements.is_empty() {
        return None;
    }
    let last_offset = placements.last().map(|p| p.offset as usize).unwrap_or(0);
    Some(FrameLayout {
        placements,
        frame_max_region,
        last_offset,
    })
}

impl SmokePass {
    /// Upload every draw's packed sprite instances into the single shared
    /// buffer, once a frame and before the first pass that draws any: a second
    /// upload would overwrite the first. Empty when nothing is drawable.
    ///
    /// **Buffer sizing / growth.** The frame's regions are laid out back-to-back,
    /// each padded up to the 256-byte storage dynamic-offset alignment so its
    /// start offset is a legal dynamic offset (the 32-byte per-instance stride is
    /// unchanged *within* a region). The group-6 bind group binds an explicit
    /// `window` (a monotonic high-water mark of the largest single draw's
    /// padded region), so wgpu's `maximum_dynamic_offset = capacity - window`
    /// stays `>= last_offset`. The buffer is recreated larger when
    /// `last_offset + window` exceeds capacity, and the bind group is rebuilt
    /// when the buffer object or the window changes. There is **no
    /// per-collection cap**.
    pub(in crate::render) fn upload_instances<'c>(
        &mut self,
        device: &GpuDevice,
        queue: &crate::render::uploads::UploadQueue,
        draws: &[SpriteCollectionDraw<'c>],
    ) -> Vec<CollectionPlacement<'c>> {
        let Some(FrameLayout {
            placements,
            frame_max_region,
            last_offset,
        }) = plan_frame_layout(draws)
        else {
            return Vec::new();
        };

        // Size the dynamic-offset window and the buffer so wgpu's per-draw
        // `offset <= maximum_dynamic_offset = capacity - window` holds for every
        // collection:
        //   - `new_window = max(current, frame_max_region)` is monotonic and
        //     covers the largest collection's region (invariant 1).
        //   - `required_capacity = last_offset + new_window` makes
        //     `maximum_dynamic_offset = capacity - new_window >= last_offset`,
        //     and `last_offset` is the largest offset (invariant 2).
        // The buffer grows when capacity is short; the bind group is rebuilt
        // when the buffer object changes OR the window changes.
        let new_window = self.instance_window.max(frame_max_region as u64);
        let required_capacity = last_offset + new_window as usize;
        let need_buffer_grow = required_capacity > self.instance_buffer_capacity;
        let need_bg_rebuild = need_buffer_grow || new_window != self.instance_window;

        if need_buffer_grow {
            let new_capacity = align_up_to_dynamic_offset(required_capacity);
            self.instance_buffer = device.new_buffer(&wgpu::BufferDescriptor {
                label: Some("Sprite Instance Buffer"),
                size: new_capacity as u64,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.instance_buffer_capacity = new_capacity;
        }
        if need_bg_rebuild {
            self.instance_window = new_window;
            self.instance_bind_group = build_instance_bind_group(
                device,
                &self.instance_bind_group_layout,
                &self.instance_buffer,
                self.instance_window,
            );
        }
        // Window never exceeds capacity: window <= last_offset + window =
        // required_capacity <= capacity.
        debug_assert!(self.instance_window <= self.instance_buffer_capacity as u64);

        // Upload each collection at its aligned offset (one write per collection,
        // no full re-upload at offset 0).
        for placement in &placements {
            queue.write_buffer(
                &self.instance_buffer,
                placement.offset as u64,
                placement.packed_bytes,
            );
        }

        placements
    }
}
