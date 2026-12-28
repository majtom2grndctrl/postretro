// GPU proofs of how sprites meet the scene and each other: a cutout replaces
// what is behind it, an additive one only adds, and depth settles which cutout
// shows whatever order they were spawned in.
// See: context/lib/testing_guide.md · context/lib/rendering_pipeline.md §7.4

use glam::{Vec3, Vec4};
use postretro_foundation::ParticleBlend::{Additive, Cutout};
use postretro_render_cpu::smoke::SpriteInstance;

use super::cutout_frame_test_fixtures::{Worn, colour_gap, install, plain};
use super::cutout_sprite_frame_test::{
    CHIP_SIZE, frame_with_layers, frame_with_sprites, halves, register_chip,
};
use super::fluid_reflection_frame_test_fixtures::view_from;
use super::see_through_frame_test::glass_renderer;
use super::see_through_frame_test_fixtures::room;

const WHITE: Worn = plain(|_, _| [240, 240, 240, 255]);
const BLACK: Worn = plain(|_, _| [0, 0, 0, 255]);
const AT: Vec3 = Vec3::new(0.0, 0.0, 4.0);

#[test]
fn dark_sprite_before_a_bright_wall_darkens_it_as_a_cutout_and_never_as_an_additive_one() {
    let Some(mut renderer) = glass_renderer() else {
        return;
    };
    let view = view_from(Vec3::ZERO, AT);
    install(&mut renderer, &room(0), &[WHITE], None, &[]);
    register_chip(&mut renderer, view, &[[40, 40, 40]]);
    let chip = [SpriteInstance::plain(AT, CHIP_SIZE)];
    let wall = frame_with_sprites(&mut renderer, view, Cutout, &[]).0;
    let covered = frame_with_sprites(&mut renderer, view, Cutout, &chip).0;
    let added = frame_with_sprites(&mut renderer, view, Additive, &chip).0;

    let [art, cut] = halves(view, AT);
    let (lit, dark) = (wall.at(art), covered.at(art));
    assert!(
        dark.truncate().max_element() < lit.truncate().min_element() * 0.2,
        "the chip's own dark colour shows: {dark} over {lit}"
    );
    assert_eq!(covered.at(cut), wall.at(cut), "cut away");
    let mut raised = 0;
    for (added, wall) in added.texels.iter().zip(&wall.texels) {
        let (added, wall) = (added.truncate(), wall.truncate());
        assert!(added.cmpge(wall).all(), "additive took {wall} to {added}");
        raised += usize::from(added != wall);
    }
    assert!(raised > 100, "the additive chip draws: {raised} pixels");
    renderer.release_level_resources();
}

#[test]
fn overlapping_cutout_sprites_draw_the_same_frame_in_either_spawn_order() {
    let Some(mut renderer) = glass_renderer() else {
        return;
    };
    let view = view_from(Vec3::ZERO, AT);
    install(&mut renderer, &room(0), &[BLACK], None, &[]);
    register_chip(&mut renderer, view, &[[230, 60, 20], [20, 200, 60]]);
    let near = SpriteInstance {
        rotation: 0.4,
        ..SpriteInstance::plain(AT, CHIP_SIZE)
    };
    let far = SpriteInstance {
        frame: 1,
        ..SpriteInstance::plain(AT + Vec3::new(0.2, 0.1, 0.5), CHIP_SIZE)
    };
    let mut frame =
        |sprites: &[SpriteInstance]| frame_with_sprites(&mut renderer, view, Cutout, sprites);
    let (alone, _) = frame(&[near]);
    let (behind, _) = frame(&[far]);
    let (empty, _) = frame(&[]);
    let (scene, bytes) = frame(&[near, far]);
    let (swapped, swapped_bytes) = frame(&[far, near]);
    assert_eq!(scene.texels, swapped.texels);
    assert!(bytes == swapped_bytes, "captured frames differ");

    let mut overlaps = 0;
    for (texel, &scene) in scene.texels.iter().enumerate() {
        let [alone, behind, empty] = [&alone, &behind, &empty].map(|frame| frame.texels[texel]);
        let expected = if alone == empty { behind } else { alone };
        assert_eq!(scene, expected, "the near chip covers the far one");
        overlaps += usize::from(alone != empty && behind != empty);
    }
    assert!(overlaps > 20, "they overlap over {overlaps} pixels");
    renderer.release_level_resources();
}

// A burst's chips can hold one depth, and the pool keeps them in no lasting
// order.
#[test]
fn cutout_sprites_at_one_depth_draw_the_same_frame_in_either_spawn_order() {
    let Some(mut renderer) = glass_renderer() else {
        return;
    };
    let view = view_from(Vec3::ZERO, AT);
    install(&mut renderer, &room(0), &[BLACK], None, &[]);
    register_chip(&mut renderer, view, &[[230, 60, 20], [20, 200, 60]]);
    let chips = [(0, 0.0, 0.2), (1, 0.15, 0.7)].map(|(frame, aside, noise_seed)| SpriteInstance {
        frame,
        noise_seed,
        ..SpriteInstance::plain(AT + Vec3::X * aside, CHIP_SIZE)
    });
    let mut frame =
        |sprites: &[SpriteInstance]| frame_with_sprites(&mut renderer, view, Cutout, sprites).0;
    let scene = frame(&chips);
    let swapped = frame(&[chips[1], chips[0]]);
    assert_eq!(scene.texels, swapped.texels);
    renderer.release_level_resources();
}

#[test]
fn additive_sprite_adds_over_a_cutout_one_and_is_hidden_behind_it() {
    let Some(mut renderer) = glass_renderer() else {
        return;
    };
    let view = view_from(Vec3::ZERO, AT);
    install(&mut renderer, &room(0), &[BLACK], None, &[]);
    register_chip(&mut renderer, view, &[[60, 90, 200]]);
    let chip = SpriteInstance::plain(AT, CHIP_SIZE);
    let glow = |z: f32| SpriteInstance {
        emissive: 4.0,
        color: [1.0, 0.5, 0.0],
        ..SpriteInstance::plain(AT + Vec3::Z * z, CHIP_SIZE)
    };
    let [pixel, _] = halves(view, AT);
    let mut shown = |cutouts: &[SpriteInstance], additive: &[SpriteInstance]| -> Vec4 {
        let layers = [(Additive, additive), (Cutout, cutouts)];
        frame_with_layers(&mut renderer, view, &layers).0.at(pixel)
    };
    let covered = shown(&[chip], &[]);
    let light = shown(&[], &[glow(-0.5)]) - shown(&[], &[]);
    assert!(light.x > 0.1, "the glow shows alone: {light}");
    let over = shown(&[chip], &[glow(-0.5)]);
    assert!(
        colour_gap(over, covered + light) < 0.01,
        "{over} is not {covered} and {light}"
    );
    assert_eq!(shown(&[chip], &[glow(0.5)]), covered, "hidden behind it");
    renderer.release_level_resources();
}
