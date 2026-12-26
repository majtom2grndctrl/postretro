// GPU proofs of what stands beside a sky face: lights leave it alone, and fog takes it for a wall.
// See: context/plans/in-progress/living-sky/index.md (Acceptance, Texels)

use postretro_level_loader::{FalloffModel, LightType, MapLight, ShadowType};
use postretro_render_cpu::fog_volume::FogVolume;

use super::*;

/// Over the floor to the foot of the sky ahead.
fn low_view() -> View {
    let eye = Vec3::new(0.0, 1.5, 0.0);
    view_from(eye, eye + Vec3::new(0.0, -0.1, 6.0))
}

/// White, over the floor and an arm's length from the sky face.
fn lamp(is_dynamic: bool) -> MapLight {
    MapLight {
        origin: [0.0, 2.0, 10.5],
        light_type: LightType::Point,
        intensity: 40.0,
        color: [1.0; 3],
        falloff_model: FalloffModel::Linear,
        falloff_range: 14.0,
        cone_angle_inner: 0.0,
        cone_angle_outer: 0.0,
        cone_direction: [0.0, -1.0, 0.0],
        is_dynamic,
        casts_entity_shadows: false,
        animated_slot: None,
        tags: Vec::new(),
        cell_index: 0,
        shadow_type: ShadowType::StaticLightMap,
    }
}

#[test]
fn a_dynamic_and_a_static_light_leave_a_sky_faces_pixels_alone() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let section = worn(every_rule(40.0).level());
    let view = low_view();
    let inverse = view.view_proj.inverse();
    let mut lit_by = |lights: &[MapLight]| {
        let scene = Scene {
            sky: Some(&section),
            lights,
            ..Scene::default()
        };
        scene.install(&mut renderer);
        frame_at(&mut renderer, view, 0.0);
        read_scene(&renderer)
    };
    let dark = lit_by(&[]);
    for lights in [vec![lamp(true)], vec![lamp(true), lamp(false)]] {
        let lit = lit_by(&lights);
        let (mut sky, mut elsewhere) = (0, 0);
        for pixel in pixels() {
            let changed = lit.colour_at(pixel) != dark.colour_at(pixel);
            if ray_at(view, inverse, pixel).is_some() {
                assert!(!changed, "{pixel}");
                sky += 1;
            } else {
                elsewhere += u32::from(changed);
            }
        }
        assert!(sky > 500 && elsewhere > 200, "{sky} {elsewhere}");
    }
}

/// A bank of fog across the view, before the sky and through it.
fn put_fog_before_the_sky(renderer: &mut Renderer) {
    let (min, max) = (Vec3::new(-20.0, -1.0, 6.0), Vec3::new(20.0, 20.0, 18.0));
    let half = (max - min) * 0.5;
    let fog = FogVolume {
        min: min.to_array(),
        density: 0.5,
        max_v: max.to_array(),
        edge_softness: 0.0,
        center: (min + half).to_array(),
        half_diag: half.length(),
        inv_half_ext: half.recip().to_array(),
        shape_mode: 0.0,
        tint: [1.0; 3],
        saturation: 1.0,
        radial_falloff: 0.0,
        glow: 1.0,
        plane_offset: 0,
        plane_count: 0,
        min_brightness: 0.5,
        light_range: 1.0,
        anisotropy: 0.0,
        ambient_scatter: 1.0,
    };
    renderer.upload_fog_volumes(bytemuck::bytes_of(&fog), &[Vec::new()], 1);
    renderer.set_fog_aabbs(&[(min, max)]);
}

// Fog reads the scene depth and nothing else of a surface, so a sky face that
// leaves a wall's depth is fogged as that wall is.
#[test]
fn fog_before_a_sky_face_covers_it_as_it_would_a_wall() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let section = worn(every_rule(40.0).level());
    let view = low_view();
    let inverse = view.view_proj.inverse();
    Scene::default().install(&mut renderer);
    frame_at(&mut renderer, view, 0.0);
    let wall = read_scene(&renderer).depth;

    install(&mut renderer, &section);
    let clear = frame_at(&mut renderer, view, 0.0);
    assert!(read_scene(&renderer).depth == wall, "a sky face is as deep");
    put_fog_before_the_sky(&mut renderer);
    let fogged = frame_at(&mut renderer, view, 0.0);
    let brightness = |frame: &[u8], pixel: UVec2| -> u32 {
        let at = ((pixel.y * FRAME + pixel.x) * 4) as usize;
        frame[at..at + 3].iter().copied().map(u32::from).sum()
    };
    let (mut sky, mut brighter) = (0, 0);
    for pixel in pixels().filter(|&pixel| ray_at(view, inverse, pixel).is_some()) {
        sky += 1;
        brighter += u32::from(brightness(&fogged, pixel) > brightness(&clear, pixel) + 6);
    }
    // A lit window may already be as bright as the frame holds.
    assert!(brighter * 10 > sky * 9, "{brighter} of {sky} sky pixels");
}
