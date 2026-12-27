// CPU-only upload plan for a decoded sprite-frame texture array, and its
// device-limit fallbacks.
// See: context/lib/rendering_pipeline.md §7.4

use postretro_render_cpu::smoke::SpriteFrame;

/// CPU-only upload plan for one sprite-frame texture array.
pub(super) struct SpriteArrayPlan<'a> {
    pub(super) frames: &'a [SpriteFrame],
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) requested_frame_count: u32,
    pub(super) fallback: Option<SpriteArrayFallback>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum SpriteArrayFallback {
    FrameLayerLimit,
    InvalidInput,
}

impl SpriteArrayPlan<'_> {
    pub(super) fn frame_count(&self) -> u32 {
        if self.fallback == Some(SpriteArrayFallback::InvalidInput) {
            1
        } else {
            self.frames.len() as u32
        }
    }
}

/// Plan a safe D2-array upload from CPU-normalized frames.
///
/// Collections over the granted array-layer cap retain frame zero as a usable
/// one-layer degradation. Malformed data and extents beyond the active device
/// limit use a 1x1 white one-layer fallback. Returns `None` only when the
/// device cannot accept that fallback.
pub(super) fn plan_sprite_array(
    frames: &[SpriteFrame],
    max_texture_array_layers: u32,
    max_texture_dimension_2d: u32,
) -> Option<SpriteArrayPlan<'_>> {
    if max_texture_array_layers == 0 || max_texture_dimension_2d == 0 {
        return None;
    }
    let Some(first) = frames.first() else {
        return Some(SpriteArrayPlan {
            frames,
            width: 1,
            height: 1,
            requested_frame_count: 0,
            fallback: Some(SpriteArrayFallback::InvalidInput),
        });
    };
    let width = first.width;
    let height = first.height;
    let expected_rgba_bytes = width
        .checked_mul(height)
        .and_then(|pixels| pixels.checked_mul(4))
        .and_then(|bytes| usize::try_from(bytes).ok());
    if width == 0
        || height == 0
        || width > max_texture_dimension_2d
        || height > max_texture_dimension_2d
        || expected_rgba_bytes.is_none()
        || frames.iter().any(|frame| {
            frame.width != width
                || frame.height != height
                || Some(frame.data.len()) != expected_rgba_bytes
        })
    {
        return Some(SpriteArrayPlan {
            frames,
            width: 1,
            height: 1,
            requested_frame_count: frames.len() as u32,
            fallback: Some(SpriteArrayFallback::InvalidInput),
        });
    }

    let requested_frame_count = frames.len() as u32;
    let fallback =
        (!sprite_frame_count_fits_device(requested_frame_count, max_texture_array_layers))
            .then_some(SpriteArrayFallback::FrameLayerLimit);
    let upload_frame_count = if fallback.is_some() { 1 } else { frames.len() };
    Some(SpriteArrayPlan {
        frames: &frames[..upload_frame_count],
        width,
        height,
        requested_frame_count,
        fallback,
    })
}

/// Whether a sprite collection's D2-array texture fits the device limit.
///
/// Kept GPU-free so the rejection boundary can be exercised in headless tests.
pub(super) fn sprite_frame_count_fits_device(
    frame_count: u32,
    max_texture_array_layers: u32,
) -> bool {
    frame_count <= max_texture_array_layers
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

pub(super) fn warn_sprite_array_invalid_input(collection: &str) {
    log::warn!(
        "[Smoke][invalid-sprite-array] Collection '{collection}' has invalid sprite frame data or an extent unsupported by this device; falling back to a 1x1 white array layer"
    );
}
