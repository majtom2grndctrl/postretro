// GPU proof that a sprite keeps its share of its square however small it draws:
// what a cutout covers, and the light an additive one adds.
// See: context/lib/testing_guide.md · context/lib/rendering_pipeline.md §7.4

use glam::Vec3;
use postretro_foundation::ParticleBlend::{Additive, Cutout};
use postretro_level_format::sprite_mips::sprite_level_count;
use postretro_render_cpu::smoke::SpriteInstance;

use super::cutout_frame_test_fixtures::{Worn, install, plain};
use super::cutout_sprite_frame_test::{frame_with_sprites, register_art};
use super::fluid_reflection_frame_test_fixtures::{FRAME, view_from};
use super::see_through_frame_test::glass_renderer;
use super::see_through_frame_test_fixtures::room;

/// The art's texels a side.
const ART: u32 = 32;
const AT: Vec3 = Vec3::new(0.0, 0.0, 5.0);

/// White speckles in a disc, `kept` of every eleven texels there: at three, a
/// plainly averaged mip holds no texel over the cut.
fn speckled(kept: u32) -> image::RgbaImage {
    image::RgbaImage::from_fn(ART, ART, |x, y| {
        let from_middle = glam::Vec2::new(x as f32, y as f32) + 0.5 - ART as f32 * 0.5;
        let drawn = from_middle.length() < 14.0 && (x * 7 + y * 3) % 11 < kept;
        image::Rgba([255, 255, 255, if drawn { 255 } else { 0 }])
    })
}

/// Metres across for a sprite at [`AT`] to draw `pixels` across.
fn size_of(pixels: u32) -> f32 {
    let frame_across = 2.0 * AT.z * 30.0_f32.to_radians().tan();
    pixels as f32 / FRAME as f32 * frame_across
}

#[test]
fn sprite_covers_and_lights_the_same_share_of_its_square_at_every_drawn_mip() {
    const BLACK: Worn = plain(|_, _| [0, 0, 0, 255]);
    let Some(mut renderer) = glass_renderer() else {
        return;
    };
    // Only the sprite's own glow lights the frame.
    renderer.set_ambient_floor(0.0);
    let view = view_from(Vec3::ZERO, AT);
    install(&mut renderer, &room(0), &[BLACK], None, &[]);
    let arts = [3, 8].map(speckled);
    let shares = arts.each_ref().map(|art| {
        let drawn = art.pixels().filter(|texel| texel[3] == 255).count();
        drawn as f32 / (ART * ART) as f32
    });
    register_art(&mut renderer, view, arts);
    for (frame, full) in shares.into_iter().enumerate() {
        for level in 0..sprite_level_count(ART, ART) {
            // A texel of the level to each pixel.
            let across = ART >> level;
            let sprite = SpriteInstance {
                emissive: 1.0,
                frame: frame as u32,
                ..SpriteInstance::plain(AT, size_of(across))
            };
            let mut light = |blend| {
                let scene = frame_with_sprites(&mut renderer, view, blend, &[sprite]).0;
                scene.texels.iter().map(|texel| texel.x).collect::<Vec<_>>()
            };
            let square = (across * across) as f32;
            let covered = light(Cutout).iter().filter(|&&x| x > 0.5).count() as f32 / square;
            let added = light(Additive).iter().sum::<f32>() / square;
            for (what, share) in [("covers", covered), ("adds", added)] {
                assert!(
                    (share - full).abs() < 0.1,
                    "art {frame} at {across} pixels {what} {share} of its square, not {full}"
                );
            }
        }
    }
    renderer.release_level_resources();
}
