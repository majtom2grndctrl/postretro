// GPU proofs for cutout surfaces: the depth sweep cuts exactly the texels
// forward would shade as holes, and every pass that redraws a cutout (the
// glossy overlay and the floor layer) leaves its holes open.
// See: context/lib/testing_guide.md · context/lib/rendering_pipeline.md §7.2, §7.3a

use glam::{Mat4, UVec2, Vec2, Vec3, Vec4};
use postretro_level_format::reflection_probes::ReflectionProbeWorldBinding;
use postretro_level_format::surface_class::TextureSurface;
use postretro_render_cpu::fluid_surface::reflection_quality::FluidReflectionQuality;
use postretro_render_cpu::fluid_surface::reflection_style::FluidReflectionStyle;
use postretro_render_cpu::surface_depth::SurfaceDepthQuality;
use postretro_render_data::material::Material;

use super::Renderer;
use super::cutout_depth::{cutout_depth_pipeline, cutout_depth_shader_source};
use super::cutout_frame_test_fixtures::{
    CUTOUT, SceneTexels, TRANSLUCENT, Worn, colour_gap, dump_scene, install, level, pixel_at,
    plain, scene_texels, set_surface, texel_point, upright,
};
use super::fluid_reflection_frame_test_fixtures::{FRAME, View, view_from, view_through};
use super::fluid_reflection_sums_frame_test_fixtures::frame_at;
use super::glossy_floor::GlossyFloorMarchPipelines;
use super::glossy_overlay_frame_test_fixtures::{
    FixtureFace, PROBE_COLOUR, floor_probe, renderer, with_variant,
};
use super::glossy_overlay_gate_frame_fixtures::{install_mover, mover_of, set_mover};
use super::glossy_overlay_room_frame_test_fixtures::RoomMaterial;
use super::gpu_test_harness::offscreen_renderer_or_skip;
use super::see_through_frame_test_fixtures::units;

/// The fence's texels a side: 0.25 m each on [`fence`].
const TEXELS: u32 = 16;
/// Its bars, one texel wide around holes of 3 × 3.
fn on_bar(x: u32, y: u32) -> bool {
    x.is_multiple_of(4) || y.is_multiple_of(4)
}
/// The centre texel of a hole, and one midway along a bar, both near the
/// fence's middle.
const HOLE_TEXEL: Vec2 = Vec2::new(6.5, 6.5);
const BAR_TEXEL: Vec2 = Vec2::new(8.5, 6.5);

/// A green lattice over red holes, so a hole drawn by mistake shows.
fn lattice(x: u32, y: u32) -> [u8; 4] {
    if on_bar(x, y) {
        [40, 220, 60, 255]
    } else {
        [220, 30, 30, 0]
    }
}

/// The lattice's fence, 4 m square at z = 4, over a blue backdrop.
fn fence(bucket: u32) -> FixtureFace {
    upright([-2.0, 2.0], [-2.0, 2.0], 4.0, bucket)
}

fn backdrop(bucket: u32) -> FixtureFace {
    upright([-12.0, 12.0], [-12.0, 12.0], 8.0, bucket)
}

const BACKDROP: Worn = plain(|_, _| [30, 40, 200, 255]);

/// [`BACKDROP`] seen past a fence wearing `material`.
fn fenced(material: RoomMaterial) -> [Worn; 2] {
    [
        BACKDROP,
        Worn {
            material,
            surface: CUTOUT,
            ..BACKDROP
        },
    ]
}

/// The lattice in relief: holes sunk to the depth a cut texel stores, upright
/// bars at the polygon's plane, level bars half sunk. So a ray may enter over
/// a hole and end on a bar's side, or enter over a sunk bar and end in a hole.
const RELIEF: RoomMaterial = RoomMaterial {
    size: TEXELS,
    albedo: lattice,
    slot: |x, y| {
        let height = match (x % 4, y % 4) {
            (0, _) => 127,
            (_, 0) => 191,
            _ => 255,
        };
        [0, height, 0, 255]
    },
    glow: None,
    material: Material::Concrete,
};

/// [`RELIEF`]'s texels with no height.
const FLAT: RoomMaterial = RoomMaterial {
    slot: |_, _| [0, 127, 0, 255],
    ..RELIEF
};

fn head_on() -> View {
    view_from(Vec3::ZERO, Vec3::new(0.0, 0.0, 4.0))
}

/// Draw the cutout sweep from here on with `line` of its shader replaced, and
/// return the pipeline it had.
fn rewrite_sweep(renderer: &mut Renderer, line: &str, by: &str) -> wgpu::RenderPipeline {
    let source = cutout_depth_shader_source();
    assert_eq!(source.matches(line).count(), 1, "{line}");
    let kept = &renderer.full().cutout_depth_pipeline;
    let rewritten = cutout_depth_pipeline(
        &renderer.device,
        &kept.get_bind_group_layout(0),
        &kept.get_bind_group_layout(1),
        &source.replace(line, by),
    );
    std::mem::replace(&mut renderer.full_mut().cutout_depth_pipeline, rewritten)
}

/// Pixels where `cut`, a frame of a cutout fence, is not what its opaque twin
/// `solid` and the fence-less `open` say: the twin's own texel where forward
/// read at least half alpha there, the scene behind everywhere else. Forward
/// writes the texel's alpha beside its colour, so the twin names both.
fn misses(cut: &SceneTexels, solid: &SceneTexels, open: &SceneTexels) -> usize {
    cut.texels
        .iter()
        .zip(&solid.texels)
        .zip(&open.texels)
        // Alpha stored as f16 cannot say which side of the cut a tie fell.
        .filter(|((_, solid), _)| (solid.w - 0.5).abs() > 0.01)
        .filter(|((cut, solid), open)| {
            let want = if solid.w >= 0.5 { **solid } else { **open };
            colour_gap(**cut, want) > 2.0e-3
        })
        .count()
}

// The depth sweep and forward run the same march, so what the sweep cuts is
// what forward would shade as a hole, texel for texel, at every angle and at
// both settings. The twin is the same cutout under a sweep that discards
// nothing, so forward shades its holes too. A fence of an opaque material is no
// twin at every angle: a solid's relief fades nearer than a cutout's. Where
// neither fades, it must be the same fence.
//
// With relief on, a hole's inner walls draw where the flat lattice is open; at
// Off they are gone, the frame that of a fence with no height. A sweep that
// cuts at the unmarched texel is the control.
#[test]
fn cutout_fence_cuts_the_texels_its_opaque_twin_shades_as_holes() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    renderer.set_ambient_floor(1.0);
    let ahead = Vec3::new(0.0, 0.0, 4.0);
    let views = [
        head_on(),
        view_from(Vec3::new(-3.0, 0.8, 1.0), ahead),
        view_from(Vec3::new(3.6, 1.6, 2.2), ahead),
    ];
    install(&mut renderer, &[backdrop(0)], &fenced(RELIEF), None, &[]);
    let open = views.map(|view| scene_texels(&mut renderer, view));
    let faces = [backdrop(0), fence(1)];
    install(&mut renderer, &faces, &fenced(FLAT), None, &[]);
    renderer.set_surface_depth(SurfaceDepthQuality::Off);
    let unsunk = views.map(|view| scene_texels(&mut renderer, view));
    install(&mut renderer, &faces, &fenced(RELIEF), None, &[]);
    let mut twins = Vec::new();
    for quality in [SurfaceDepthQuality::On, SurfaceDepthQuality::Off] {
        renderer.set_surface_depth(quality);
        for (index, (view, open)) in views.into_iter().zip(&open).enumerate() {
            let production = rewrite_sweep(&mut renderer, "discard;", "");
            let solid = scene_texels(&mut renderer, view);
            renderer.full_mut().cutout_depth_pipeline = production;
            let cut = scene_texels(&mut renderer, view);
            assert_eq!(
                misses(&cut, &solid, open),
                0,
                "view {index}, Surface Depth {quality:?}"
            );
            set_surface(&mut renderer, 1, TextureSurface::Opaque);
            let material = scene_texels(&mut renderer, view);
            set_surface(&mut renderer, 1, CUTOUT);
            let missed = misses(&cut, &material, open);
            eprintln!(
                "[CutoutFrame] view {index}, {quality:?}: {missed} pixels off an opaque material's"
            );
            // The far end of view 2's fence passes 1.2 texels a pixel, where a
            // solid starts to fade.
            if index < 2 || quality == SurfaceDepthQuality::Off {
                assert_eq!(missed, 0, "view {index}, Surface Depth {quality:?}");
            }
            dump_scene(&format!("fence-{index}-{quality:?}-cut"), &cut);
            dump_scene(&format!("fence-{index}-{quality:?}-opaque-twin"), &solid);
            let holes = solid.texels.iter().filter(|texel| texel.w < 0.5).count();
            assert!(holes >= 100, "view {index} looks through {holes} pixels");
            let carved = cut
                .texels
                .iter()
                .zip(&unsunk[index].texels)
                .filter(|(cut, unsunk)| colour_gap(**cut, **unsunk) > 1.0e-3)
                .count();
            match quality {
                SurfaceDepthQuality::Off => {
                    assert_eq!(carved, 0, "view {index}: Off is the fence with no height");
                }
                SurfaceDepthQuality::On => assert!(
                    index == 0 || carved >= 40,
                    "view {index}: On carves {carved} pixels"
                ),
            }
            twins.push(solid);
        }
    }
    let (relief, flat) = twins.split_at(views.len());
    for index in 1..views.len() {
        let walls = relief[index]
            .texels
            .iter()
            .zip(&flat[index].texels)
            .filter(|(relief, flat)| relief.w >= 0.5 && flat.w < 0.5)
            .count();
        eprintln!("[CutoutFrame] view {index}: {walls} wall pixels");
        assert!(walls >= 40, "view {index} shows {walls} wall pixels");
    }

    // Control: the sweep with its march taken out.
    rewrite_sweep(
        &mut renderer,
        "let shade_uv = depth.uv;",
        "let shade_uv = in.uv;",
    );
    renderer.set_surface_depth(SurfaceDepthQuality::On);
    for index in 1..views.len() {
        let cut = scene_texels(&mut renderer, views[index]);
        let missed = misses(&cut, &relief[index], &open[index]);
        eprintln!("[CutoutFrame] view {index}: an unmarched cut misses {missed} pixels");
        assert!(
            missed >= 40,
            "view {index}: an unmarched cut misses {missed} pixels"
        );
    }
    renderer.release_level_resources();
}

// A bar's texel may hold any alpha from half up. Forward carries it into the
// scene's alpha, and the frame is opaque all the same, its bar the colour a
// fully opaque texel gives. A texel under half alpha is a hole.
#[test]
fn cutout_bars_of_partial_alpha_leave_the_frame_opaque() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    renderer.set_ambient_floor(1.0);
    let view = head_on();
    let face = fence(1);
    let partial = RoomMaterial {
        albedo: |x, y| {
            let [r, g, b, a] = lattice(x, y);
            [r, g, b, if a == 255 { 179 } else { 102 }]
        },
        ..FLAT
    };
    let mut frame = |material| {
        install(
            &mut renderer,
            &[backdrop(0), face],
            &fenced(material),
            None,
            &[],
        );
        let scene = scene_texels(&mut renderer, view);
        (scene, frame_at(&mut renderer, view, 0.0))
    };
    let (full_scene, full) = frame(FLAT);
    let (scene, pixels) = frame(partial);
    let bar = pixel_at(view, texel_point(face, TEXELS, BAR_TEXEL), FRAME);
    let hole = pixel_at(view, texel_point(face, TEXELS, HOLE_TEXEL), FRAME);

    assert!(
        (scene.at(bar).w - 179.0 / 255.0).abs() < 0.01,
        "forward writes the bar's own alpha, or the frame proves nothing: {}",
        scene.at(bar).w
    );
    assert!(pixels.as_chunks::<4>().0.iter().all(|px| px[3] == 255));
    assert!(colour_gap(scene.at(bar), scene.at(hole)) > 0.2);
    assert!(colour_gap(scene.at(hole), full_scene.at(hole)) < 1.0e-3);
    for pixel in [bar, hole] {
        let at = ((pixel.y * FRAME + pixel.x) * 4) as usize;
        assert_eq!(pixels[at..at + 4], full[at..at + 4], "pixel {pixel}");
    }
    renderer.release_level_resources();
}

/// One hole of 2 × 2 texels in a frame one texel wide.
const WINDOW: RoomMaterial = RoomMaterial {
    size: 4,
    albedo: |x, y| {
        let hole = (1..3).contains(&x) && (1..3).contains(&y);
        lattice(if hole { 1 } else { 0 }, 1)
    },
    ..FLAT
};

// Only the static world is see-through today: a mover wearing a cutout or a
// translucent texture draws opaque, its hole showing the texel's own colour,
// and queues no pane. A world brush wearing the same texture beside it, open to
// the wall behind, is the control.
#[test]
fn mover_wearing_a_see_through_texture_draws_opaque() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    renderer.set_ambient_floor(1.0);
    let view = head_on();
    let panel = |x| upright(x, [-1.0, 1.0], 4.0, 0);
    let (brush, door) = (panel([-2.1, -0.1]), panel([0.1, 2.1]));
    let mut geometry = mover_of(&door.corners, [0.0, 0.0, -1.0], [1.0, 0.0, 0.0]);
    let quad = geometry.movers[0].vertices.iter_mut();
    for (vertex, uv) in quad.zip([[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]) {
        vertex.uv = uv;
    }
    let at = |face, texel| pixel_at(view, texel_point(face, WINDOW.size, texel), FRAME);
    let (hole, bar) = (Vec2::splat(2.0), Vec2::new(2.0, 0.5));
    let (brush_hole, door_hole) = (at(brush, hole), at(door, hole));

    for (surface, name, brush_panes) in [(CUTOUT, "cutout", 0), (TRANSLUCENT, "translucent", 1)] {
        let worn = [
            Worn {
                material: WINDOW,
                surface,
                ..BACKDROP
            },
            BACKDROP,
        ];
        install(&mut renderer, &[backdrop(1)], &worn, None, &[]);
        let open = scene_texels(&mut renderer, view);

        install(&mut renderer, &[brush, backdrop(1)], &worn, None, &[]);
        install_mover(&mut renderer, &geometry);
        set_mover(&mut renderer, Some(Mat4::IDENTITY));
        let frame = scene_texels(&mut renderer, view);
        dump_scene(&format!("{name}-mover-draws-opaque"), &frame);
        assert_eq!(units(&renderer), brush_panes, "{name}: the brush's alone");

        eprintln!(
            "[CutoutFrame] {name}: world hole {}, mover hole {}, mover bar {}, wall {}",
            frame.at(brush_hole),
            frame.at(door_hole),
            frame.at(at(door, bar)),
            open.at(door_hole)
        );
        assert!(
            colour_gap(frame.at(brush_hole), open.at(brush_hole)) < 1.0e-3,
            "{name}: the brush shows the wall through its hole"
        );
        let shown = frame.at(door_hole);
        assert!(
            shown.x > 0.5 && shown.y < 0.1 && shown.z < 0.1,
            "the {name} mover shows its clear texel's red: {shown}"
        );
        let shown = frame.at(at(door, bar));
        assert!(shown.y > 0.5 && shown.x < 0.1, "and its bar: {shown}");
        // Mover draws outlive an install, and the next `open` holds none.
        set_mover(&mut renderer, None);
    }
    renderer.release_level_resources();
}

/// The lattice in white under a mirror's specular slot, so a glossy texel
/// shows its probe's colour and nothing of its own.
const MIRROR_LATTICE: RoomMaterial = RoomMaterial {
    albedo: |x, y| [255, 255, 255, lattice(x, y)[3]],
    slot: |_, _| [255, 127, 255, 254],
    ..FLAT
};

// A glossy cutout reflects at its texels and nowhere else: a bar shows the
// probe's colour, a hole the wall behind to the last bit, also under an
// overlay that adds a constant to every fragment it draws. Glass whose
// specular map would pass the opt-in draws no overlay fragment.
#[test]
fn glossy_cutout_plate_reflects_on_its_bars_and_glass_joins_no_overlay() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    renderer.set_ambient_floor(0.5);
    renderer.set_reflection_quality(FluidReflectionQuality::High);
    let view = head_on();
    let plate = fence(0);
    let worn = |surface, reflects| {
        [
            Worn {
                material: MIRROR_LATTICE,
                reflects,
                surface,
            },
            BACKDROP,
        ]
    };
    install(
        &mut renderer,
        &[backdrop(1)],
        &worn(CUTOUT, true),
        Some(&floor_probe(false)),
        &[],
    );
    let open = scene_texels(&mut renderer, view);

    let mut frame = |surface, reflects, entry: Option<&str>| {
        install(
            &mut renderer,
            &[plate, backdrop(1)],
            &worn(surface, reflects),
            Some(&floor_probe(true)),
            &[],
        );
        match entry {
            Some(entry) => with_variant(&mut renderer, entry, |renderer| {
                scene_texels(renderer, view)
            }),
            None => scene_texels(&mut renderer, view),
        }
    };
    let bar = pixel_at(view, texel_point(plate, TEXELS, BAR_TEXEL), FRAME);
    let hole = pixel_at(view, texel_point(plate, TEXELS, HOLE_TEXEL), FRAME);

    let reflecting = frame(CUTOUT, true, None);
    let matte = frame(CUTOUT, false, None);
    assert!(
        colour_gap(reflecting.at(bar), PROBE_COLOUR.extend(1.0)) < 0.02,
        "the bar shows its probe: {}",
        reflecting.at(bar)
    );
    assert!(colour_gap(reflecting.at(bar), matte.at(bar)) > 0.1);
    assert_eq!(
        reflecting.at(hole).truncate(),
        open.at(hole).truncate(),
        "the hole shows the wall alone"
    );

    let counted = frame(CUTOUT, true, Some("fs_test_constant"));
    assert!(colour_gap(counted.at(bar), matte.at(bar)) > 0.1);
    assert_eq!(counted.at(hole).truncate(), open.at(hole).truncate());

    dump_scene("plate-reflecting", &reflecting);
    dump_scene("plate-matte", &matte);
    eprintln!(
        "[CutoutFrame] plate bar {}, matte {}, hole {}, wall {}",
        reflecting.at(bar),
        matte.at(bar),
        reflecting.at(hole),
        open.at(hole)
    );

    let glass = frame(TRANSLUCENT, true, Some("fs_test_constant"));
    let matte_glass = frame(TRANSLUCENT, false, None);
    let drawn = |a: &SceneTexels, b: &SceneTexels| {
        let differs = |(a, b): (&Vec4, &Vec4)| colour_gap(*a, *b) > 1.0e-3;
        a.texels
            .iter()
            .zip(&b.texels)
            .filter(|&pair| differs(pair))
            .count()
    };
    assert_eq!(drawn(&glass, &matte_glass), 0, "glass joins no overlay");
    let solid = frame(TextureSurface::Opaque, true, Some("fs_test_constant"));
    let matte_solid = frame(TextureSurface::Opaque, false, None);
    assert!(drawn(&solid, &matte_solid) >= 500, "the control overlays");
    renderer.release_level_resources();
}

/// The floor proof's frame side: small, so a ray to the top of the wall stays
/// inside the march's reach, a fixed count of scene pixels.
const FLOOR_FRAME: u32 = 128;
/// The eye above the floor, looking down it at the far wall. Its sight line
/// to [`UNDER`], a floor point, meets the grate's plane at [`GRATE_Z`], two
/// thirds of the way out. A mirror at the grate's height shows the wall twice that
/// height above what the floor shows on the same line, wherever the wall is;
/// the wall stands close, since the floor's blur widens with the ray, and
/// `UNDER` close to the wall, clear of the band where the two tones blur
/// together.
const FLOOR_EYE: Vec3 = Vec3::new(0.0, 3.0, 0.0);
const UNDER: Vec3 = Vec3::new(0.0, 0.0, 3.2);
const GRATE_Y: f32 = 1.0;
const GRATE_Z: f32 = UNDER.z * 2.0 / 3.0;
const WALL_Z: f32 = 3.5;
const WALL_TOP: f32 = 6.0;

/// The grate: two solid strips beside an open middle, x ∈ [-1, 1]. No bar
/// crosses the ray the floor under the middle reflects, and on screen none
/// covers the wall, which its blur would read.
fn grate(bucket: u32) -> FixtureFace {
    level([-2.0, 2.0], [1.0, 2.3], GRATE_Y, bucket)
}

const GRATE: RoomMaterial = RoomMaterial {
    size: 8,
    albedo: |x, _| [255, 255, 255, if (2..6).contains(&x) { 0 } else { 255 }],
    ..MIRROR_LATTICE
};

/// The far wall, blue to 1.5 m and orange above. It glows far brighter than
/// the lit floor, so whatever else the blur takes in adds little of its own.
const TWO_TONE: RoomMaterial = RoomMaterial {
    size: 4,
    glow: Some((
        |_, y| {
            if y == 0 {
                [20, 40, 200, 255]
            } else {
                [220, 120, 20, 255]
            }
        },
        8.0,
    )),
    albedo: |_, _| [0, 0, 0, 255],
    ..BACKDROP.material
};

/// Whether `colour` is the wall's lower tone, not its upper, nor the probe's.
fn blue(colour: Vec4) -> bool {
    colour.z > 2.0 * colour.x.max(colour.y)
}

/// Whether `colour` is the wall's upper tone, not its lower, nor the probe's.
fn orange(colour: Vec4) -> bool {
    colour.x > 2.0 * colour.y.max(colour.z)
}

// The floor layer keeps its own depth, so the march cuts a glossy grate as the
// pre-pass did: under the open middle the floor shows the reflection it shows
// with no grate over it, the wall's lower half, and a strip shows its own, the
// upper. Marching the grate uncut is the control.
#[test]
fn glossy_floor_under_a_glossy_grate_keeps_its_reflection_through_the_hole() {
    let Some(mut renderer) =
        offscreen_renderer_or_skip("a grate over a glossy floor", FLOOR_FRAME, FLOOR_FRAME)
    else {
        return;
    };
    renderer.full_mut().bloom.set_enabled(false);
    renderer.set_reflection_quality(FluidReflectionQuality::High);
    renderer.set_fluid_reflection_style(FluidReflectionStyle::Smooth);
    let view = view_through(FLOOR_EYE, Vec3::new(0.0, 2.05, WALL_Z), 80.0);
    let floor = level([-12.0, 12.0], [0.5, WALL_Z], 0.0, 0);
    let wall = upright([-12.0, 12.0], [0.0, WALL_TOP], WALL_Z, 2);
    let worn = [
        Worn {
            material: RoomMaterial::WHITE_MIRROR,
            reflects: true,
            ..BACKDROP
        },
        Worn {
            material: GRATE,
            reflects: true,
            surface: CUTOUT,
        },
        Worn {
            material: TWO_TONE,
            ..BACKDROP
        },
    ];
    let mut both_bound = floor_probe(true);
    both_bound
        .world_bindings
        .push(ReflectionProbeWorldBinding { face: 1, probe: 0 });
    let hole = pixel_at(view, UNDER, FLOOR_FRAME);
    let bar = pixel_at(view, Vec3::new(1.4, GRATE_Y, GRATE_Z), FLOOR_FRAME);
    let on_wall = |y| pixel_at(view, Vec3::new(0.0, y, WALL_Z), FLOOR_FRAME);
    let (lower, upper) = (on_wall(0.75), on_wall(2.5));

    install(
        &mut renderer,
        &[floor, wall],
        &worn,
        Some(&floor_probe(true)),
        &[],
    );
    let open = scene_texels(&mut renderer, view);
    dump_scene("floor-bare", &open);
    install(
        &mut renderer,
        &[floor, grate(1), wall],
        &worn,
        Some(&both_bound),
        &[],
    );
    let covered = scene_texels(&mut renderer, view);
    dump_scene("floor-under-grate", &covered);
    // Control: every bucket through the uncut entry.
    let uncut =
        renderer
            .full()
            .glossy_overlay
            .floor()
            .march_variant(&renderer.device, "", "fs_smooth");
    renderer
        .full_mut()
        .glossy_overlay
        .floor_mut()
        .swap_march(GlossyFloorMarchPipelines::every(uncut));
    let uncut = scene_texels(&mut renderer, view);
    dump_scene("floor-under-grate-uncut-march", &uncut);
    let around_hole = || (0..25).map(|i| hole + UVec2::new(i % 5, i / 5) - 2);
    let drift = around_hole()
        .map(|pixel| colour_gap(covered.at(pixel), open.at(pixel)))
        .fold(0.0, f32::max);
    eprintln!(
        "[CutoutFrame] mid-hole {} covered, {} bare, {} uncut, worst drift {drift}; bar {}, bare {}; wall {} below, {} above",
        covered.at(hole),
        open.at(hole),
        uncut.at(hole),
        covered.at(bar),
        open.at(bar),
        open.at(lower),
        open.at(upper)
    );

    assert!(blue(open.at(lower)) && orange(open.at(upper)));
    assert!(
        blue(open.at(hole)),
        "the bare floor reflects the wall's lower half: {}",
        open.at(hole)
    );
    assert!(
        drift < 0.01,
        "the floor under the hole keeps its reflection: {} under the grate, {} without it",
        covered.at(hole),
        open.at(hole)
    );
    assert!(blue(open.at(bar)));
    assert!(
        orange(covered.at(bar)),
        "the strip shows its own reflection: {}",
        covered.at(bar)
    );
    assert!(
        orange(uncut.at(hole)),
        "an uncut grate takes the floor's layer: {}",
        uncut.at(hole)
    );
    renderer.release_level_resources();
}
