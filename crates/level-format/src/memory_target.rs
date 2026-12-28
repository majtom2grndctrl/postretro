//! The engine's fixed GPU memory target, and what every loaded level shares of
//! it. The build prices a seamless seam's side against these figures, and the
//! runtime checks two levels' pools against the same target.
//! See: context/lib/rendering_pipeline.md §4 (Seam windows, Fit guard)

const MIB: u64 = 1024 * 1024;

/// What a session's GPU memory fits, two levels held at a seam included. Fixed,
/// so every device behaves alike.
pub const GPU_MEMORY_TARGET_BYTES: u64 = 2048 * MIB;

/// Scene and window size the shared figures assume.
pub const SHARED_COST_EXTENT: [u32; 2] = [1920, 1080];

/// Every shadow map the default tier can hold, 308 MiB: 48 spot maps, 8
/// promoted and 3 dynamic spot caches at 1024², and 6 cube maps, 2 promoted and
/// 4 dynamic cube caches of six 512² faces, all of 4-byte depth. A level's
/// lights decide which caches exist; every one counts here, since either level
/// can need it and both then share it.
pub const SHARED_SHADOW_BYTES: u64 =
    DEPTH_BYTES * ((48 + 8 + 3) * 1024 * 1024 + (6 + 2 + 4) * 6 * 512 * 512);

/// The targets every frame draws through at [`SHARED_COST_EXTENT`], about
/// 60 MiB: scene depth and ghost depth, HDR scene colour, the UI layer and its
/// depth, the bloom chain, and the half-size SDF shadow factor.
pub const SHARED_SCREEN_TARGET_BYTES: u64 = {
    let [width, height] = SHARED_COST_EXTENT;
    let full = pixels(width, height) * (2 * DEPTH_BYTES + HDR_BYTES + LDR_BYTES + DEPTH_BYTES);
    let shadow_factor = pixels(width / 2, height / 2) * LDR_BYTES;
    // Down and blur targets of five levels, the first at half size.
    let mut bloom = 0;
    let mut divisor = 2;
    while divisor <= 32 {
        bloom += 2 * HDR_BYTES * pixels(width.div_ceil(divisor), height.div_ceil(divisor));
        divisor *= 2;
    }
    full + shadow_factor + bloom
};

/// The upload thread's staging blocks, eight of 4 MiB. Held while anything
/// loads or resizes, which is while two levels are held.
pub const SHARED_UPLOAD_BLOCK_BYTES: u64 = 8 * 4 * MIB;

/// The most frame staging kept between frames.
pub const SHARED_FRAME_STAGING_BYTES: u64 = 4 * MIB;

/// The atlas UI text shadows draw from, made with the renderer: 2048² texels of
/// two 8-bit channels.
pub const SHARED_TEXT_SHADOW_BYTES: u64 = 2048 * 2048 * 2;

/// Room for every other buffer the device holds: the bone palette, instance and
/// uniform buffers. A renderer with no level holds 0.7 MiB of them.
pub const SHARED_SMALL_RESOURCE_BYTES: u64 = MIB;

/// What the device holds once however many levels are loaded, about 413 MiB: the
/// one figure for the default shadow tier at [`SHARED_COST_EXTENT`]. The
/// renderer's tests hold each part to what it allocates.
///
/// Left out, because only the level on screen has them: fog, fluid and glossy
/// reflection targets. Developer-only buffers are left out too.
pub const SHARED_DEVICE_BYTES: u64 = SHARED_SHADOW_BYTES
    + SHARED_SCREEN_TARGET_BYTES
    + SHARED_UPLOAD_BLOCK_BYTES
    + SHARED_FRAME_STAGING_BYTES
    + SHARED_TEXT_SHADOW_BYTES
    + SHARED_SMALL_RESOURCE_BYTES;

/// Half of what the shared cost leaves: two levels that each hold more cannot
/// both fit.
pub const SEAM_SIDE_BYTES: u64 = (GPU_MEMORY_TARGET_BYTES - SHARED_DEVICE_BYTES) / 2;

const DEPTH_BYTES: u64 = 4;
const LDR_BYTES: u64 = 4;
const HDR_BYTES: u64 = 8;

const fn pixels(width: u32, height: u32) -> u64 {
    width as u64 * height as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shared_cost_leaves_each_side_of_a_seam_about_817_mib() {
        assert_eq!(SHARED_SHADOW_BYTES, 308 * MIB);
        assert_eq!(SHARED_SCREEN_TARGET_BYTES, 62_889_600);
        assert_eq!(SHARED_DEVICE_BYTES, 433_036_928);
        assert_eq!(SEAM_SIDE_BYTES, 857_223_360);
    }
}
