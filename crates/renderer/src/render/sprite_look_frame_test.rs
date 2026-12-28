// GPU proofs of what a sprite's own instance draws: its colour, its glow and
// its frame, on both blends.
// See: context/lib/testing_guide.md · context/lib/rendering_pipeline.md §7.4

use glam::{UVec2, Vec3};
use postretro_foundation::ParticleBlend;
use postretro_render_cpu::smoke::SpriteInstance;

use super::Renderer;
use super::cutout_frame_test_fixtures::{Worn, install, plain};
use super::cutout_sprite_frame_test::{CHIP_SIZE, frame_with_sprites, halves, register_chip};
use super::fluid_reflection_frame_test_fixtures::{View, view_from};
use super::see_through_frame_test::glass_renderer;
use super::see_through_frame_test_fixtures::room;

const BLENDS: [ParticleBlend; 2] = [ParticleBlend::Additive, ParticleBlend::Cutout];
const AT: Vec3 = Vec3::new(0.0, 0.0, 4.0);

/// A black room, so a sprite's pixel holds its own light on either blend.
struct Stage {
    renderer: Renderer,
    view: View,
    /// In the opaque half of a chip at [`AT`].
    pixel: UVec2,
}

impl Stage {
    /// With a sheet of `frames` ready to draw.
    fn new(frames: &[[u8; 3]]) -> Option<Self> {
        const BLACK: Worn = plain(|_, _| [0, 0, 0, 255]);
        let mut renderer = glass_renderer()?;
        let view = view_from(Vec3::ZERO, AT);
        install(&mut renderer, &room(0), &[BLACK], None, &[]);
        register_chip(&mut renderer, view, frames);
        let [pixel, _] = halves(view, AT);
        Some(Self {
            renderer,
            view,
            pixel,
        })
    }

    fn drawn(&mut self, blend: ParticleBlend, sprites: &[SpriteInstance]) -> Vec3 {
        let (scene, _) = frame_with_sprites(&mut self.renderer, self.view, blend, sprites);
        scene.at(self.pixel).truncate()
    }
}

fn chip() -> SpriteInstance {
    SpriteInstance::plain(AT, CHIP_SIZE)
}

#[track_caller]
fn assert_near(drawn: Vec3, expected: Vec3, what: &str) {
    assert!(
        (drawn - expected).abs().max_element() < 0.02,
        "{what}: {drawn}, not {expected}"
    );
}

#[test]
fn sprite_color_alone_changes_the_drawn_colour_on_both_blends() {
    let Some(mut stage) = Stage::new(&[[255; 3]]) else {
        return;
    };
    for blend in BLENDS {
        let white = stage.drawn(blend, &[chip()]);
        assert!(white.min_element() > 0.1, "{blend:?} shows: {white}");
        for color in [[1.0, 0.25, 0.0], [0.5, 2.0, 0.125]] {
            let tinted = stage.drawn(blend, &[SpriteInstance { color, ..chip() }]);
            assert_near(tinted, white * Vec3::from(color), &format!("{blend:?}"));
        }
    }
    stage.renderer.release_level_resources();
}

#[test]
fn sprite_emissive_lights_its_own_colour_where_no_light_reaches_on_both_blends() {
    let Some(mut stage) = Stage::new(&[[255; 3]]) else {
        return;
    };
    stage.renderer.set_ambient_floor(0.0);
    let color = [1.0, 0.5, 0.25];
    for blend in BLENDS {
        for emissive in [0.0, 2.0] {
            let sprite = SpriteInstance {
                color,
                emissive,
                ..chip()
            };
            let drawn = stage.drawn(blend, &[sprite]);
            let expected = Vec3::from(color) * emissive;
            assert_near(drawn, expected, &format!("{blend:?} at {emissive}"));
        }
    }
    stage.renderer.release_level_resources();
}

// The sprite in front is a cutout whose glow has run out; the one behind still
// glows.
#[test]
fn cutout_sprite_without_glow_is_lit_by_the_room_alone_and_still_covers() {
    let Some(mut stage) = Stage::new(&[[255; 3]]) else {
        return;
    };
    let behind = SpriteInstance {
        emissive: 4.0,
        ..SpriteInstance::plain(AT + Vec3::Z, CHIP_SIZE)
    };
    let lit = stage.drawn(ParticleBlend::Cutout, &[chip()]);
    assert!(lit.min_element() > 0.1, "the room lights it: {lit}");
    let covering = stage.drawn(ParticleBlend::Cutout, &[behind, chip()]);
    assert_near(covering, lit, "over a glowing sprite");

    stage.renderer.set_ambient_floor(0.0);
    let glow = stage.drawn(ParticleBlend::Cutout, &[behind]);
    assert!(glow.min_element() > 1.0, "the one behind shows: {glow}");
    let dark = stage.drawn(ParticleBlend::Cutout, &[behind, chip()]);
    assert_near(dark, Vec3::ZERO, "over a glowing sprite in the dark");
    stage.renderer.release_level_resources();
}

#[test]
fn sprite_frame_selects_its_own_art_on_both_blends() {
    let Some(mut stage) = Stage::new(&[[255, 0, 0], [0, 255, 0], [0, 0, 255]]) else {
        return;
    };
    for blend in BLENDS {
        for (frame, art) in [Vec3::X, Vec3::Y, Vec3::Z].into_iter().enumerate() {
            let sprite = SpriteInstance {
                frame: frame as u32,
                ..chip()
            };
            let drawn = stage.drawn(blend, &[sprite]);
            let shown = drawn.dot(art);
            assert!(shown > 0.1, "{blend:?} frame {frame}: {drawn}");
            assert_near(drawn, art * shown, &format!("{blend:?} frame {frame}"));
        }
    }
    stage.renderer.release_level_resources();
}
