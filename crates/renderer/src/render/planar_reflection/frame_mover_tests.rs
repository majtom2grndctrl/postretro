//! Adapter-backed proof that water reflects a gate with its holes and a glass
//! door not at all, docked and mid-travel.
//! See: context/lib/rendering_pipeline.md §7.3a

use super::frame_cutout_tests::{STRIPS, WATER_FENCE};
use super::frame_test_fixtures::{full_scale, magenta, read_planar_layer, select};
use crate::render::cutout_frame_test_fixtures::{
    CUTOUT, TRANSLUCENT, Worn, dump_pixels, install, pixel_at, plain, upright,
};
use crate::render::fluid_reflection_frame_test_fixtures::{
    FRAME, base_pool, base_view, capture_checked, green_probe, mirror, read_reflection_target,
    ssr_renderer,
};
use crate::render::fluid_surface_frame_test::look_draw;
use crate::render::glossy_overlay_gate_frame_fixtures::set_mover;
use crate::render::glossy_overlay_room_frame_test_fixtures::RoomMaterial;
use crate::render::see_through_mover_frame_test_fixtures::{install_door, posed_texel};
use crate::render::{Renderer, see_through_frame_test_fixtures::units};
use glam::{Mat4, UVec2, Vec2, Vec3, Vec4};
use postretro_level_format::surface_class::TextureSurface;
use postretro_render_cpu::fluid_surface::reflection_quality::FluidReflectionQuality;
use postretro_render_cpu::fluid_surface::reflection_style::FluidReflectionStyle;

/// The door's dock, and a place along its travel.
fn poses() -> [(&'static str, Mat4); 2] {
    [
        ("docked", Mat4::IDENTITY),
        (
            "mid-travel",
            Mat4::from_translation(Vec3::new(0.3, 0.1, 0.0)),
        ),
    ]
}

/// A renderer whose water reflects at `quality`, at full scale and per pixel.
fn water_renderer(quality: FluidReflectionQuality) -> Option<Renderer> {
    let mut renderer = ssr_renderer()?;
    // Bloom would spill the bars into the holes.
    renderer.full_mut().bloom.set_enabled(false);
    renderer.set_ambient_floor(1.0);
    renderer.set_reflection_quality(quality);
    renderer.set_planar_preset_override(Some(full_scale()));
    // Pixel style reflects per texel of the pool's material, a metre here.
    renderer.set_fluid_reflection_style(FluidReflectionStyle::Smooth);
    Some(renderer)
}

/// The pool before a wall, with a door over its water wearing `material` as
/// `surface`, its mover at `pose` or undrawn.
fn install_waterside_door(
    renderer: &mut Renderer,
    material: RoomMaterial,
    surface: TextureSurface,
    pose: Option<Mat4>,
) {
    let worn = [
        plain(|_, _| [30, 90, 30, 255]),
        Worn {
            material,
            surface,
            ..plain(|_, _| [0; 4])
        },
    ];
    let wall = upright([-6.0, 6.0], [0.0, 4.0], 8.0, 0);
    let (probes, pool) = (green_probe(&[(0, 0)]), base_pool());
    install(renderer, &[wall], &worn, Some(&probes), &[pool]);
    install_door(renderer, &[upright([-1.6, 1.6], [0.05, 1.6], 4.0, 1)]);
    set_mover(renderer, pose);
    renderer.set_fluid_surface_draws(&[look_draw(0, mirror())]);
}

/// The colour of `point` as the pool's water, at y = 0, reflects it.
fn reflected(pixels: &[u8], point: Vec3) -> [u8; 3] {
    let pixel = pixel_at(base_view(), point * Vec3::new(1.0, -1.0, 1.0), FRAME);
    let at = ((pixel.y * FRAME + pixel.x) * 4) as usize;
    [pixels[at], pixels[at + 1], pixels[at + 2]]
}

// The mirror redraws the movers into its own depth and colour. The door classed
// opaque is the control: its clear strips reflect their own texels.
#[test]
fn a_waterside_gate_reflects_with_its_holes_docked_and_mid_travel() {
    let Some(mut renderer) = water_renderer(FluidReflectionQuality::VeryHigh) else {
        return;
    };
    let view = base_view();
    let face = upright([-1.6, 1.6], [0.05, 1.6], 4.0, 1);
    for (at, pose) in poses() {
        let mut frame = |surface, pose, label: &str| {
            install_waterside_door(&mut renderer, WATER_FENCE, surface, pose);
            select(&mut renderer, view, 0.0);
            let before = renderer.planar_reflection_records();
            let pixels = capture_checked(&mut renderer, view);
            assert_eq!(renderer.planar_reflection_records(), before + 1);
            dump_pixels(
                &format!("water-gate-{at}-{label}"),
                UVec2::splat(FRAME),
                &pixels,
            );
            pixels
        };
        let open = frame(CUTOUT, None, "open");
        let cut = frame(CUTOUT, Some(pose), "cut");
        let solid = frame(TextureSurface::Opaque, Some(pose), "solid");

        let near = |a: [u8; 3], b: [u8; 3]| a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 2);
        for strip in 0..STRIPS {
            let texel = Vec2::new(strip as f32 + 0.5, 2.0);
            let point = posed_texel(pose, face, STRIPS, texel);
            let [open, cut, solid] = [&open, &cut, &solid].map(|pixels| reflected(pixels, point));
            eprintln!(
                "[SeeThroughMover] {at}, water strip {strip}: {cut:?}, {open:?} bare, {solid:?} solid"
            );
            if strip.is_multiple_of(2) {
                assert!(magenta(cut) && !magenta(open), "{at}: bar {strip}: {cut:?}");
            } else {
                assert!(
                    near(cut, open),
                    "{at}: hole {strip}: {cut:?}, bare {open:?}"
                );
                assert!(!near(solid, open), "{at}: the control");
            }
        }
    }
    renderer.release_level_resources();
}

// At the screen-space tier and the planar one alike, the reflection holds the
// texels it holds with the door gone, while the door itself draws. The door
// classed opaque is the control.
#[test]
fn a_glass_door_is_in_no_reflection_docked_or_mid_travel() {
    let tinted = RoomMaterial {
        albedo: |_, _| [255, 0, 255, 200],
        ..WATER_FENCE
    };
    for quality in [
        FluidReflectionQuality::High,
        FluidReflectionQuality::VeryHigh,
    ] {
        let Some(mut renderer) = water_renderer(quality) else {
            return;
        };
        let planar = quality == FluidReflectionQuality::VeryHigh;
        let view = base_view();
        for (at, pose) in poses() {
            let mut frame = |surface, pose| -> (Vec<u8>, Vec<Vec4>, usize) {
                install_waterside_door(&mut renderer, tinted, surface, pose);
                if planar {
                    select(&mut renderer, view, 0.0);
                }
                let pixels = capture_checked(&mut renderer, view);
                let texels = if planar {
                    read_planar_layer(&renderer).texels
                } else {
                    read_reflection_target(&renderer).texels
                };
                (pixels, texels, units(&renderer))
            };
            let (open, bare, water) = frame(TRANSLUCENT, None);
            let (pixels, reflection, drawn) = frame(TRANSLUCENT, Some(pose));
            let (_, solid, _) = frame(TextureSurface::Opaque, Some(pose));
            let label = format!("water-glass-door-{at}-{quality:?}");
            dump_pixels(&label, UVec2::splat(FRAME), &pixels);

            assert!(reflection == bare, "{label}: the reflection's texels");
            assert!(solid != bare, "{label}: the opaque door reflects");
            assert_eq!(drawn, water + 1, "{label}: the door is one more unit");
            assert!(pixels != open, "{label}: the door draws");
        }
        renderer.release_level_resources();
    }
}
