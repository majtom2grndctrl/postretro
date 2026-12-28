// CPU-only upload plan for a decoded sprite-frame texture array, and its
// device-limit fallback.
// See: context/lib/rendering_pipeline.md §7.4

use postretro_render_cpu::smoke::SpriteFrame;

/// CPU-only upload plan for one sprite-frame texture array.
#[derive(Debug)]
pub(super) struct SpriteArrayPlan<'a> {
    /// What uploads: every frame, or the first alone past the layer limit.
    pub(super) frames: &'a [SpriteFrame],
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) requested_frame_count: u32,
}

impl SpriteArrayPlan<'_> {
    pub(super) fn frame_count(&self) -> u32 {
        self.frames.len() as u32
    }

    pub(super) fn over_layer_limit(&self) -> bool {
        self.frame_count() < self.requested_frame_count
    }
}

/// Plan a D2-array upload from CPU-normalized frames whose extent the device
/// takes.
///
/// Collections over the granted array-layer cap retain frame zero as a usable
/// one-layer degradation. `None` for no frames or malformed ones.
pub(super) fn plan_sprite_array(
    frames: &[SpriteFrame],
    max_texture_array_layers: u32,
) -> Option<SpriteArrayPlan<'_>> {
    let first = frames.first()?;
    let width = first.width;
    let height = first.height;
    let rgba_bytes = width
        .checked_mul(height)
        .and_then(|pixels| pixels.checked_mul(4))
        .and_then(|bytes| usize::try_from(bytes).ok())
        .filter(|bytes| *bytes > 0)?;
    if frames.iter().any(|frame| {
        frame.width != width || frame.height != height || frame.data.len() != rgba_bytes
    }) {
        return None;
    }

    let requested_frame_count = frames.len() as u32;
    let fits = requested_frame_count <= max_texture_array_layers;
    Some(SpriteArrayPlan {
        frames: if fits { frames } else { &frames[..1] },
        width,
        height,
        requested_frame_count,
    })
}

pub(super) fn log_sprite_frame_count_past_device_limit(
    collection: &str,
    frame_count: u32,
    max_texture_array_layers: u32,
) {
    log::error!(
        "[Smoke] Collection '{collection}' requires {frame_count} sprite frame array layers, \
         exceeding device maxTextureArrayLayers {max_texture_array_layers}; falling back to frame 0 as one array layer"
    );
}
