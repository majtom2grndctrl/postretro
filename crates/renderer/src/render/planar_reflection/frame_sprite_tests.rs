//! Adapter-backed proof that the planar mirror draws both sprite blends: a
//! cutout covers what is behind it there, an additive sprite adds, and neither
//! shows from under the water.
//! See: context/lib/rendering_pipeline.md §7.3a, §7.4

use glam::Vec3;
use postretro_foundation::ParticleBlend::{self, Additive, Cutout};
use postretro_render_cpu::smoke::SpriteInstance;

use super::frame_content_tests::billboard_renderer;
use crate::render::SpriteCollectionDraw;
use crate::render::cutout_frame_test_fixtures::{SceneTexels, colour_gap, last_scene_texels};
use crate::render::cutout_sprite_frame_test::{CHIP, CHIP_SIZE, halves, register_chip};
use crate::render::fluid_reflection_frame_test_fixtures::capture_checked;

/// The sheet's frames.
const DARK: u32 = 0;
const BRIGHT: u32 = 1;

fn chip(position: Vec3, frame: u32) -> SpriteInstance {
    SpriteInstance {
        frame,
        emissive: frame as f32 * 2.0,
        ..SpriteInstance::plain(position, CHIP_SIZE)
    }
}

// Every sprite is in the mirror's draws alone. The near one is on the mirror
// camera's axis, and the far one's opaque half spans the whole of it.
#[test]
fn planar_mirror_draws_cutout_sprites_over_what_is_behind_them_and_additive_ones_as_light() {
    let Some((mut renderer, view)) = billboard_renderer() else {
        return;
    };
    register_chip(&mut renderer, view, &[[20, 20, 20], [230, 90, 30]]);
    let mut mirror = |sprites: &[(ParticleBlend, SpriteInstance)]| -> SceneTexels {
        let packed: Vec<_> = sprites
            .iter()
            .map(|(blend, sprite)| (*blend, sprite.pack()))
            .collect();
        renderer.set_planar_particle_draws(packed.iter().map(|(blend, instances)| {
            SpriteCollectionDraw {
                collection: CHIP,
                blend: *blend,
                instances,
            }
        }));
        capture_checked(&mut renderer, view);
        last_scene_texels(&renderer)
    };
    let near = Vec3::new(0.0, 1.0, 5.0);
    let far = |frame| SpriteInstance {
        size: CHIP_SIZE * 2.0,
        ..chip(Vec3::new(-CHIP_SIZE * 0.5, 2.0, 6.0), frame)
    };
    let [art, cut] = halves(view, near * Vec3::new(1.0, -1.0, 1.0));
    let red = |frame: &SceneTexels| frame.at(art).x;

    let empty = mirror(&[]);
    let behind = mirror(&[(Cutout, far(BRIGHT))]);
    assert!(red(&behind) > red(&empty) + 0.5, "the far cutout shows");
    let glow = mirror(&[(Additive, far(BRIGHT))]);
    assert!(red(&glow) > red(&empty) + 0.5, "the additive one shows");

    let dark = mirror(&[(Cutout, chip(near, DARK))]);
    let covers = |frame: &SceneTexels, what: &str| {
        let (shown, alone) = (frame.at(art), dark.at(art));
        assert!(colour_gap(shown, alone) < 0.02, "{what}: {shown}, {alone}");
    };
    let covering = mirror(&[(Cutout, chip(near, DARK)), (Cutout, far(BRIGHT))]);
    covers(&covering, "a cutout over a cutout");
    assert!(
        colour_gap(covering.at(cut), behind.at(cut)) < 0.02,
        "the far one shows past the near one's cut half"
    );
    let hiding = mirror(&[(Additive, far(BRIGHT)), (Cutout, chip(near, DARK))]);
    covers(&hiding, "a cutout over an additive sprite");
    let lit = mirror(&[(Additive, chip(near, BRIGHT)), (Cutout, far(BRIGHT))]);
    assert!(red(&lit) > red(&behind) + 0.5, "additive over a cutout");

    let sunk = Vec3::new(0.0, -1.5, 5.0);
    for blend in [Cutout, Additive] {
        let under = mirror(&[(blend, chip(sunk, BRIGHT))]);
        assert_eq!(under.texels, empty.texels, "{blend:?} under the water");
    }
    renderer.release_level_resources();
}
