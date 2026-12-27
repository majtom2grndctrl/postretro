// Sprite-sheet loading and the billboard instance layout for particles.
// See: context/lib/rendering_pipeline.md §7.4

use std::path::Path;

use postretro_level_format::sprite_collection::{
    SpriteCollection, find_sprite_collection, is_loose_sprite,
};

mod instance;

pub use instance::{SPRITE_INSTANCE_MEMBERS, SPRITE_INSTANCE_SIZE, SpriteInstance};

// --- Constants ---

/// Soft upper bound on live sprites per emitter, enforced by the emitter
/// bridge (`scripting/frame_systems/emitter_bridge.rs`) when spawning particles.
///
/// This is **not** a render-time cap: the billboard pass sizes its instance
/// buffer to the frame's total live sprites and draws each collection from its
/// own dynamic offset, so a single collection may exceed this value without the
/// silent per-collection truncation that the old fixed 4096-sprite buffer
/// imposed. It only bounds how many particles one emitter spawns.
pub const MAX_SPRITES: usize = 4096;

/// Sprite pixels to a metre of the world where a mod sets none: the grid that
/// sprites with the pixel look are drawn on, and the size of art with none of
/// its own.
pub const DEFAULT_PIXELS_PER_METER: f32 = 32.0;

// --- Sprite sheet loading (CPU side) ---

/// One loaded animation frame for a smoke collection.
#[derive(Debug, Clone)]
pub struct SpriteFrame {
    /// RGBA8 pixel data.
    pub data: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

/// Keep the frames that can share one texture-array extent.
///
/// Collection loaders call this before returning, so downstream animation
/// timing and renderer upload observe the same surviving frame count.
pub fn normalize_sprite_frames(mut frames: Vec<SpriteFrame>) -> Option<Vec<SpriteFrame>> {
    let first = frames.first()?;
    let width = first.width;
    let height = first.height;
    if width == 0 || height == 0 {
        return None;
    }

    let mut frame_index = 0usize;
    frames.retain(|frame| {
        let keep = frame.width == width && frame.height == height;
        if !keep {
            log::warn!(
                "[Smoke] Frame {frame_index} size {}x{} differs from frame 0 {}x{} — dropping",
                frame.width,
                frame.height,
                width,
                height,
            );
        }
        frame_index += 1;
        keep
    });

    (!frames.is_empty()).then_some(frames)
}

/// Decodes the frames an authored sprite names, from the first of
/// `texture_roots` that has it. A `.png` name is one exact file; any other is a
/// collection's. `None` when nothing decodes.
pub fn load_sprite_frames(
    texture_roots: &[impl AsRef<Path>],
    sprite: &str,
) -> Option<Vec<SpriteFrame>> {
    if is_loose_sprite(sprite) {
        let path = texture_roots
            .iter()
            .map(|root| root.as_ref().join(sprite))
            .find(|path| path.is_file())?;
        return load_frame(&path).map(|frame| vec![frame]);
    }
    load_collection_frames(&find_sprite_collection(texture_roots, sprite)?)
}

fn load_frame(path: &Path) -> Option<SpriteFrame> {
    match image::open(path) {
        Ok(image) => {
            let rgba = image.to_rgba8();
            let (width, height) = rgba.dimensions();
            Some(SpriteFrame {
                data: rgba.into_raw(),
                width,
                height,
            })
        }
        Err(err) => {
            log::warn!("[Smoke] Failed to load '{}': {err}", path.display());
            None
        }
    }
}

/// Decodes a collection's diffuse frames. Those returned share the first's
/// dimensions; the rest are dropped with a warning. `None` when none decodes.
pub fn load_collection_frames(collection: &SpriteCollection) -> Option<Vec<SpriteFrame>> {
    let frames: Vec<SpriteFrame> = collection
        .diffuse
        .iter()
        .filter_map(|path| load_frame(path))
        .collect();

    normalize_sprite_frames(frames)
}

// --- Tests ---

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn png_bytes(color: [u8; 4]) -> Vec<u8> {
        let image = image::RgbaImage::from_pixel(1, 1, image::Rgba(color));
        let mut bytes = std::io::Cursor::new(Vec::new());
        image.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
        bytes.into_inner()
    }

    #[test]
    fn sprite_frame_normalization_keeps_only_the_first_frame_extent() {
        // Regression: startup resolved explicit frame cadence from three decoded
        // frames while the renderer uploaded only the two matching layers.
        let frames = vec![
            SpriteFrame {
                data: vec![0; 16],
                width: 2,
                height: 2,
            },
            SpriteFrame {
                data: vec![0; 4],
                width: 1,
                height: 1,
            },
            SpriteFrame {
                data: vec![0; 16],
                width: 2,
                height: 2,
            },
        ];

        let normalized = normalize_sprite_frames(frames).expect("two frames survive");

        assert_eq!(normalized.len(), 2);
        assert!(
            normalized
                .iter()
                .all(|frame| (frame.width, frame.height) == (2, 2))
        );
    }

    #[test]
    fn collection_decode_uses_shared_tie_break_order_for_duplicate_numeric_suffixes() {
        // Regression: the fallback sorted only by numeric suffix, so equal
        // suffixes could disagree with baked array-layer order.
        let texture_root = std::env::temp_dir().join(format!(
            "postretro_smoke_shared_order_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let collection_dir = texture_root.join("smoke");
        fs::create_dir_all(&collection_dir).unwrap();
        fs::write(
            collection_dir.join("smoke_1.png"),
            png_bytes([0, 0, 255, 255]),
        )
        .unwrap();
        fs::write(
            collection_dir.join("smoke_01.png"),
            png_bytes([255, 0, 0, 255]),
        )
        .unwrap();

        let frames = load_sprite_frames(&[&texture_root], "Smoke").expect("frames decode");

        assert_eq!(frames.len(), 2);
        assert_eq!(frames[0].data, [255, 0, 0, 255]);
        assert_eq!(frames[1].data, [0, 0, 255, 255]);
        fs::remove_dir_all(texture_root).unwrap();
    }

    #[test]
    fn reference_projectile_bodies_and_trail_decode_real_frames() {
        let texture_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content/dev/textures");
        for sprite in [
            "projectiles/plasma_blue_orb",
            "projectiles/plasma_blue_diamond",
            "smoke_puff_isotropic",
        ] {
            let frames = load_sprite_frames(&[&texture_root], sprite)
                .unwrap_or_else(|| panic!("reference projectile sprite `{sprite}` must decode"));
            assert_eq!(frames.len(), 1);
            let frame = &frames[0];
            assert_eq!(frame.data.len(), (frame.width * frame.height * 4) as usize);
            assert!(
                frame.data.chunks_exact(4).any(|pixel| pixel[3] > 0),
                "{sprite} has something to draw"
            );
        }
    }
}
