// GPU proofs for movers wearing a see-through texture, docked and mid-travel: a
// gate's holes open and its bars solid, as a fence's are; a glass door tinting
// what is behind it; and a mover of several classes drawing each face by its own.
// See: context/lib/testing_guide.md · context/lib/rendering_pipeline.md §7.2, §7.3a

use glam::{Mat4, UVec2, Vec2, Vec3, Vec4};
use postretro_level_format::surface_class::TextureSurface;
use postretro_level_loader::{FalloffModel, LightType, MapLight, ShadowType};
use postretro_render_cpu::fluid_surface::reflection_quality::FluidReflectionQuality;
use postretro_render_cpu::frame_uniforms::{LightTermMask, SpecularStyle};
use postretro_render_cpu::surface_depth::SurfaceDepthQuality;
use postretro_render_data::material::Material;

use super::Renderer;
use super::cutout_fill_frame_test::{BLUE, FAR, wall_grate};
use super::cutout_frame_test::{
    BACKDROP, BAR_TEXEL, FLAT, HOLE_TEXEL, RELIEF, TEXELS, backdrop, fence, head_on, misses,
};
use super::cutout_frame_test_fixtures::{
    CUTOUT, SceneTexels, TRANSLUCENT, Worn, colour_gap, dump_scene, install, install_lit, level,
    pixel_at, plain, scene_texels, upright,
};
use super::fluid_reflection_frame_test_fixtures::{FRAME, View, read_scene, view_from};
use super::glossy_floor::ColourOutputs;
use super::glossy_overlay_frame_test_fixtures::{FixtureFace, floor_probe};
use super::glossy_overlay_gate_frame_fixtures::{guards, set_mover};
use super::glossy_overlay_room_frame_test_fixtures::RoomMaterial;
use super::see_through_frame_test::{
    CLEAR, CRACKED, FADE, STRIP_ALPHA, STRIPS, glass_renderer, off_axis_view,
};
use super::see_through_frame_test_fixtures::{glass, units};
use super::see_through_mover_frame_test_fixtures::{
    install_door, posed_texel, set_mover_and_bounds,
};

/// A mover's dock, and a place along its travel.
fn poses() -> [(&'static str, Mat4); 2] {
    [
        ("docked", Mat4::IDENTITY),
        (
            "mid-travel",
            Mat4::from_translation(Vec3::new(-0.6, 0.4, 0.0)),
        ),
    ]
}

/// The blue wall alone, a mover of `face` before it wearing `material` as
/// `surface`.
fn install_before_wall(
    renderer: &mut Renderer,
    face: FixtureFace,
    material: RoomMaterial,
    surface: TextureSurface,
) {
    let worn = [
        BACKDROP,
        Worn {
            material,
            surface,
            ..BACKDROP
        },
    ];
    install(renderer, &[backdrop(0)], &worn, None, &[]);
    install_door(renderer, &[face]);
}

/// The frame through `view` with the mover at `pose`, or with none.
fn frame(renderer: &mut Renderer, pose: Option<Mat4>, view: View) -> SceneTexels {
    set_mover(renderer, pose);
    scene_texels(renderer, view)
}

/// Pixels two frames colour differently.
fn changed(a: &SceneTexels, b: &SceneTexels) -> usize {
    a.texels
        .iter()
        .zip(&b.texels)
        .filter(|(a, b)| colour_gap(**a, **b) > 2.0e-3)
        .count()
}

// Every pixel of the gate is its opaque twin's texel where that texel is solid
// and the wall behind where it is not. The twin alone fills the holes, so a gate
// drawn opaque, or one whose depth and colour cut different texels, misses.
#[test]
fn a_gate_shows_its_bars_and_the_wall_through_its_holes_docked_and_mid_travel() {
    let Some(mut renderer) = glass_renderer() else {
        return;
    };
    let oblique = view_from(Vec3::new(-3.0, 0.8, 1.0), Vec3::new(0.0, 0.0, 4.0));
    let gate = fence(1);
    for (name, material) in [("flat", FLAT), ("carved", RELIEF)] {
        let mut frames = |surface| {
            install_before_wall(&mut renderer, gate, material, surface);
            poses().map(|(_, pose)| {
                [head_on(), oblique].map(|view| frame(&mut renderer, Some(pose), view))
            })
        };
        let solid = frames(TextureSurface::Opaque);
        let cut = frames(CUTOUT);
        let open = [head_on(), oblique].map(|view| frame(&mut renderer, None, view));
        for (place, (at, pose)) in poses().into_iter().enumerate() {
            for (index, open) in open.iter().enumerate() {
                let (cut, solid) = (&cut[place][index], &solid[place][index]);
                let label = format!("gate-{name}-{at}-{index}");
                dump_scene(&label, cut);
                assert_eq!(misses(cut, solid, open), 0, "{label}");
                let holes = solid.texels.iter().filter(|texel| texel.w < 0.5).count();
                assert!(holes >= 100, "{label}: {holes} pixels of hole");
            }
            let (cut, open) = (&cut[place][0], &open[0]);
            let pixel = |texel| {
                let point = posed_texel(pose, gate, TEXELS, texel);
                pixel_at(head_on(), point, FRAME)
            };
            let (hole, bar) = (pixel(HOLE_TEXEL), pixel(BAR_TEXEL));
            assert!(
                colour_gap(cut.at(hole), open.at(hole)) < 1.0e-3,
                "{name} {at}: the hole shows the wall: {}",
                cut.at(hole)
            );
            let shown = cut.at(bar);
            assert!(
                shown.y > 0.5 && shown.x < 0.1,
                "{name} {at}: the bar shows its green: {shown}"
            );
        }
    }
    renderer.release_level_resources();
}

// The gate's local corners and its pose add to the fence's own corners exactly,
// so the two rasterize alike and any pixel apart is the shader's doing: a march
// or a far fill the one has and the other lacks. At 60° a far grate's walls close
// every hole. Under the ambient floor alone: a wall also takes its lightmap,
// which no mover has.
#[test]
fn a_gate_draws_as_a_fence_in_its_place_does_near_and_far() {
    let Some(mut renderer) = glass_renderer() else {
        return;
    };
    renderer.set_light_term_mask(LightTermMask::AMBIENT_FLOOR);
    let offset = Vec3::new(0.5, 0.25, -1.0);
    for (name, material, degrees, closes) in [
        ("near", RELIEF, 40.0, false),
        ("far", FAR, 40.0, false),
        ("far-filled", FAR, 60.0, true),
    ] {
        let scene = wall_grate(2.0, degrees);
        let worn = [
            BLUE,
            Worn {
                material,
                surface: CUTOUT,
                ..BLUE
            },
        ];
        let grate = FixtureFace {
            bucket: 1,
            ..scene.grate
        };
        install(&mut renderer, &[scene.behind, grate], &worn, None, &[]);
        let fence = frame(&mut renderer, None, scene.view);
        install(&mut renderer, &[scene.behind], &worn, None, &[]);
        let open = frame(&mut renderer, None, scene.view);
        let local = FixtureFace {
            corners: grate
                .corners
                .map(|corner| (Vec3::from(corner) - offset).to_array()),
            ..grate
        };
        install_door(&mut renderer, &[local]);
        let pose = Mat4::from_translation(offset);
        let gate = frame(&mut renderer, Some(pose), scene.view);
        dump_scene(&format!("gate-{name}"), &gate);
        dump_scene(&format!("gate-{name}-fence"), &fence);

        let solid = |frame: &SceneTexels| -> Vec<bool> {
            let shown = frame.texels.iter().zip(&open.texels);
            shown
                .map(|(shown, open)| colour_gap(*shown, *open) > 2.0e-3)
                .collect()
        };
        let (gate_solid, fence_solid) = (solid(&gate), solid(&fence));
        let covers = gate_solid.iter().filter(|solid| **solid).count();
        assert!(covers >= 100, "{name}: the gate draws {covers} pixels");
        assert_eq!(gate_solid, fence_solid, "{name}: the pixels each covers");
        let worst = gate
            .texels
            .iter()
            .zip(&fence.texels)
            .map(|(gate, fence)| colour_gap(*gate, *fence))
            .fold(0.0, f32::max);
        eprintln!("[SeeThroughMover] {name}: {covers} pixels, {worst} apart at worst");
        assert!(worst < 2.0e-3, "{name}: {worst} apart");

        // Off removes the walls that close the holes, and with them the fill.
        renderer.set_surface_depth(SurfaceDepthQuality::Off);
        let flat = frame(&mut renderer, Some(pose), scene.view);
        let flat = solid(&flat).iter().filter(|solid| **solid).count();
        assert!(
            !closes || covers > flat + flat / 10,
            "{name}: {covers} pixels drawn, {flat} at Off"
        );
        renderer.release_level_resources();
        renderer.set_surface_depth(SurfaceDepthQuality::On);
    }
    renderer.release_level_resources();
}

/// The wall and a glossy floor below the gate, whose bucket is 2.
fn install_glossy_floor(renderer: &mut Renderer, material: RoomMaterial, surface: TextureSurface) {
    let worn = [
        Worn {
            material: RoomMaterial::WHITE_MIRROR,
            reflects: true,
            ..BACKDROP
        },
        BACKDROP,
        Worn {
            material,
            surface,
            ..BACKDROP
        },
    ];
    let floor = level([-12.0, 12.0], [0.5, 7.5], -2.2, 0);
    let faces = [floor, backdrop(1)];
    install(renderer, &faces, &worn, Some(&floor_probe(true)), &[]);
    install_door(renderer, &[fence(2)]);
}

// A frame that runs the glossy floor's layer draws movers through the two-output
// form of each pipeline, and marks them for the overlay. A gate takes both, its
// holes open, in both styles; a glass door takes neither.
#[test]
fn a_gate_keeps_its_holes_and_glass_stays_out_on_a_frame_with_a_floor_layer() {
    let Some(mut renderer) = glass_renderer() else {
        return;
    };
    renderer.set_reflection_quality(FluidReflectionQuality::High);
    for style in SpecularStyle::ALL {
        renderer.set_specular_style(style);
        for (name, material) in [("flat", FLAT), ("carved", RELIEF)] {
            let mut draw = |surface, pose| {
                install_glossy_floor(&mut renderer, material, surface);
                let marked = guards(&renderer);
                renderer.full().kinematic_brush.take_bound_outputs();
                let frame = frame(&mut renderer, pose, head_on());
                dump_scene(&format!("floor-gate-{name}-{style:?}"), &frame);
                // The floor, below the eye, reflects the gate or its hole.
                (
                    frame.upper_half(),
                    renderer.full().kinematic_brush.take_bound_outputs(),
                    guards(&renderer) - marked,
                )
            };
            let dock = Some(Mat4::IDENTITY);
            let (open, none, _) = draw(CUTOUT, None);
            assert!(none.is_empty(), "no mover, no mover pass");
            let (solid, ..) = draw(TextureSurface::Opaque, dock);
            let (cut, outputs, marked) = draw(CUTOUT, dock);
            assert_eq!(outputs, [ColourOutputs::HighlightFree]);
            assert_eq!(marked, 1, "the overlay's guard sees the gate");
            assert_eq!(misses(&cut, &solid, &open), 0, "{name}, {style:?}");
            assert!(changed(&solid, &cut) >= 50, "the twin fills the holes");

            let (tinted, outputs, marked) = draw(TRANSLUCENT, dock);
            assert!(outputs.is_empty(), "glass opens no mover pass: {outputs:?}");
            assert_eq!(marked, 0, "glass marks nothing for the overlay");
            assert!(changed(&tinted, &open) >= 50, "the glass draws");
        }
    }
    renderer.release_level_resources();
}

// What a glass door adds is its opaque twin's shading scaled by the texel's
// alpha, over what is behind; it leaves the scene's depth as it was, so what
// reads that depth after it sees the wall.
#[test]
fn the_wall_behind_a_glass_door_shows_through_by_each_texels_alpha() {
    let Some(mut renderer) = glass_renderer() else {
        return;
    };
    let view = head_on();
    let face = fence(1);
    for (at, pose) in poses() {
        install_before_wall(&mut renderer, face, FADE, TextureSurface::Opaque);
        let wall = frame(&mut renderer, None, view);
        let behind = read_scene(&renderer).depth;
        let solid = frame(&mut renderer, Some(pose), view);
        assert!(read_scene(&renderer).depth != behind, "the twin's depth");
        install_before_wall(&mut renderer, face, FADE, TRANSLUCENT);
        let clear = frame(&mut renderer, Some(pose), view);
        dump_scene(&format!("glass-door-{at}"), &clear);
        assert!(read_scene(&renderer).depth == behind, "{at}: glass's depth");
        for strip in 0..STRIPS {
            let texel = Vec2::new(strip as f32 + 0.5, 2.0);
            let pixel = pixel_at(view, posed_texel(pose, face, STRIPS, texel), FRAME);
            let alpha = f32::from(STRIP_ALPHA[strip as usize]) / 255.0;
            let expected = wall.at(pixel).lerp(solid.at(pixel), alpha);
            assert!(
                colour_gap(clear.at(pixel), expected) < 0.005,
                "{at}, alpha {alpha}: {} for {expected}",
                clear.at(pixel)
            );
            if strip > 0 {
                assert!(colour_gap(solid.at(pixel), wall.at(pixel)) > 0.1);
            }
        }
    }
    renderer.release_level_resources();
}

/// A selected static spot at the eye, aimed at the door: its highlight lies in
/// the middle of the door, and it falls short of the wall behind.
fn door_lamp() -> MapLight {
    MapLight {
        origin: [0.0, 0.2, 0.0],
        light_type: LightType::Spot,
        intensity: 2.0,
        color: [1.0; 3],
        falloff_model: FalloffModel::Linear,
        falloff_range: 6.0,
        cone_angle_inner: 0.5,
        cone_angle_outer: 0.7,
        cone_direction: [0.0, 0.0, 1.0],
        is_dynamic: false,
        casts_entity_shadows: true,
        animated_slot: None,
        tags: vec![],
        cell_index: 0,
        shadow_type: ShadowType::StaticLightMap,
    }
}

// The texel is wholly clear, so all the door adds is what sits on its glass: as
// much as the same texel adds to an opaque door. A mover takes a highlight from
// a static light only while the light is promoted, so the door, alone in the
// lamp's reach, must promote it whatever it is made of.
#[test]
fn a_glass_doors_highlight_and_glow_keep_their_full_strength_over_clear_texels() {
    let Some(mut renderer) = glass_renderer() else {
        return;
    };
    let view = head_on();
    let pixel = pixel_at(view, Vec3::new(0.05, 0.05, 4.0), FRAME);
    let lamp = [door_lamp()];
    let shiny = RoomMaterial {
        slot: |_, _| [255, 127, 60, 255],
        ..CLEAR
    };
    let glowing = RoomMaterial {
        glow: Some((|_, _| [0, 220, 60, 255], 1.0)),
        ..CLEAR
    };
    for style in SpecularStyle::ALL {
        renderer.set_specular_style(style);
        let mut shown = |material, surface, pose: Option<Mat4>| {
            let worn = [
                BACKDROP,
                Worn {
                    material,
                    surface,
                    ..BACKDROP
                },
            ];
            install_lit(&mut renderer, &[backdrop(0)], &worn, None, &[], &lamp);
            install_door(&mut renderer, &[fence(1)]);
            set_mover_and_bounds(&mut renderer, pose);
            renderer.start_next_promotions_whole();
            let texel = scene_texels(&mut renderer, view).at(pixel);
            let promoted = renderer.level().promoted_baked_records.len();
            assert_eq!(promoted, usize::from(pose.is_some()), "{surface:?}");
            texel
        };
        let dock = Some(Mat4::IDENTITY);
        let wall = shown(CLEAR, TRANSLUCENT, None);
        let bare = shown(CLEAR, TextureSurface::Opaque, dock);
        let clear = shown(CLEAR, TRANSLUCENT, dock);
        assert!(colour_gap(clear, wall) < 0.002, "{clear}, the wall {wall}");
        for (material, name) in [(shiny, "highlight"), (glowing, "glow")] {
            let on_solid = shown(material, TextureSurface::Opaque, dock) - bare;
            let on_glass = shown(material, TRANSLUCENT, dock) - wall;
            eprintln!(
                "[SeeThroughMover] {name}, {style:?}: {on_solid} on an opaque door, {} apart on glass",
                colour_gap(on_glass, on_solid)
            );
            assert!(
                on_solid.truncate().max_element() > 0.05,
                "{name}, {style:?}: {on_solid}"
            );
            assert!(
                colour_gap(on_glass, on_solid) < 3.0e-3,
                "{name}, {style:?}: {on_glass} on glass, {on_solid} on an opaque door"
            );
        }
    }
    renderer.release_level_resources();
}

// One door with a solid panel, a barred one and a glass one shows each as a door
// of that panel alone does, and each of those builds and binds what its class
// needs and no more. The solid door comes first, on a renderer that has held no
// see-through mover: it must build nothing.
#[test]
fn a_door_of_three_classes_draws_each_panel_as_that_panel_alone() {
    let Some(mut renderer) = glass_renderer() else {
        return;
    };
    let view = head_on();
    let pose = Mat4::from_translation(Vec3::new(0.1, 0.3, 0.0));
    let worn = [
        BACKDROP,
        plain(|_, _| [220, 110, 20, 255]),
        Worn {
            material: FLAT,
            surface: CUTOUT,
            ..BACKDROP
        },
        glass(|_, _| [20, 200, 40, 160]),
    ];
    let panel = |x, bucket| upright(x, [-1.0, 1.0], 4.0, bucket);
    let panels = [
        panel([-1.9, -0.7], 1),
        panel([-0.6, 0.6], 2),
        panel([0.7, 1.9], 3),
    ];
    let mut draw = |faces: &[FixtureFace], pose| {
        install(&mut renderer, &[backdrop(0)], &worn, None, &[]);
        install_door(&mut renderer, faces);
        renderer.full().kinematic_brush.take_bound_outputs();
        let texels = frame(&mut renderer, pose, view);
        let brush = &renderer.full().kinematic_brush;
        let drew = [
            brush.see_through_pipelines().held(),
            brush.take_bound_outputs().len(),
            units(&renderer),
        ];
        (texels, drew)
    };
    let (open, _) = draw(&panels[..1], None);
    // Pipelines held so far, mover passes, sorted units: one a side of a pane.
    let mut alone = Vec::new();
    for (index, expected) in [[0, 1, 0], [1, 1, 0], [3, 0, 1]].into_iter().enumerate() {
        let (texels, drew) = draw(&panels[index..=index], Some(pose));
        assert_eq!(drew, expected, "panel {index}");
        let covers = changed(&texels, &open);
        assert!(covers >= 60, "panel {index} covers {covers} pixels");
        alone.push(texels);
    }
    let (whole, drew) = draw(&panels, Some(pose));
    assert_eq!(drew, [3, 1, 1]);
    dump_scene("door-of-three-classes", &whole);
    for (index, shown) in whole.texels.iter().enumerate() {
        let at = |frame: &SceneTexels| -> Vec4 { frame.texels[index] };
        let own = alone
            .iter()
            .map(at)
            .find(|texel| colour_gap(*texel, at(&open)) > 1.0e-3);
        let expected = own.unwrap_or(at(&open));
        let pixel = UVec2::new(index as u32 % FRAME, index as u32 / FRAME);
        assert!(
            colour_gap(*shown, expected) < 1.0e-3,
            "{pixel}: {shown} for {expected}"
        );
    }
    renderer.release_level_resources();
}

// Flat by intent: a `glass` texture with a height map and no `surface` key is
// opaque and never marches, on a mover as on a wall. Concrete's march over the
// same map is the control.
#[test]
fn a_door_in_opaque_glass_with_a_height_map_draws_alike_at_surface_depth_on_and_off() {
    let Some(mut renderer) = glass_renderer() else {
        return;
    };
    let carved = RoomMaterial {
        material: Material::Concrete,
        ..CRACKED
    };
    for (material, marches) in [(CRACKED, false), (carved, true)] {
        install_before_wall(&mut renderer, fence(1), material, TextureSurface::Opaque);
        for (at, pose) in poses() {
            let [on, off] = [SurfaceDepthQuality::On, SurfaceDepthQuality::Off].map(|quality| {
                renderer.set_surface_depth(quality);
                frame(&mut renderer, Some(pose), off_axis_view())
            });
            let name = material.material;
            assert_eq!(on.texels != off.texels, marches, "{name:?}, {at}");
        }
    }
    renderer.release_level_resources();
}
