// GPU proofs for glass on its own: what a pane adds to and leaves of the
// scene behind it, when its pass opens, and what it stays out of.
// See: context/lib/testing_guide.md · context/lib/rendering_pipeline.md §7.3a

use glam::{Vec2, Vec3, Vec4};
use postretro_foundation::ParticleBlend;
use postretro_level_format::surface_class::{SeeThroughRules, TextureSurface};
use postretro_level_loader::{FalloffModel, LightType, MapLight, ShadowType};
use postretro_render_cpu::fluid_surface::reflection_quality::FluidReflectionQuality;
use postretro_render_cpu::fluid_surface::reflection_style::FluidReflectionStyle;
use postretro_render_cpu::surface_depth::{SurfaceDepthQuality, SurfaceDepthTier};
use postretro_render_data::material::Material;
use postretro_visibility::{CameraCullVisibility, VisibilityPath, VisibleCells};

use super::cutout_frame_test_fixtures::{
    CUTOUT, SceneTexels, TRANSLUCENT, Worn, colour_gap, install, install_lit, last_scene_texels,
    level, pixel_at, plain, scene_texels, texel_point, upright,
};
use super::fluid_reflection_frame_test_fixtures::{FRAME, View, view_from};
use super::fluid_reflection_sums_frame_test_fixtures::frame_at;
use super::glossy_overlay_frame_test_fixtures::{FixtureFace, floor_probe, renderer};
use super::glossy_overlay_room_frame_test_fixtures::RoomMaterial;
use super::gpu_test_harness::offscreen_renderer_or_skip;
use super::see_through_frame_test_fixtures::{
    GREEN, RED, Unit, dump, glass, install_scene, room, show, units,
};
use super::{
    ClearColor, FirstPersonPass, FrameScene, Renderer, ShSampleRegionSets, SpriteCollectionDraw,
    SpriteCollectionRegistration,
};

/// Every surface shows its texture's colour.
pub(super) fn glass_renderer() -> Option<Renderer> {
    let mut renderer = renderer()?;
    renderer.set_ambient_floor(1.0);
    Some(renderer)
}

fn head_on() -> View {
    view_from(Vec3::ZERO, Vec3::new(0.0, 0.0, 4.0))
}

/// Sorted-stage passes opened so far.
fn passes(renderer: &Renderer) -> u32 {
    renderer.full().sorted_stage.passes
}

#[test]
fn a_pane_alone_opens_the_sorted_pass_and_a_frame_with_no_unit_in_view_opens_none() {
    let Some(mut renderer) = glass_renderer() else {
        return;
    };
    let away = view_from(Vec3::ZERO, Vec3::new(0.0, 0.0, -4.0));
    let pane = Unit::Pane(upright([-1.0, 1.0], [-1.0, 1.0], 4.0, RED));
    let water = Unit::water_top([-2.0, 2.0], [2.0, 6.0], -1.0);
    let point = Vec3::new(0.1, 0.1, 4.0);
    let pixel = pixel_at(head_on(), point, FRAME);

    let mut opened = |units: &[Unit], view| {
        install_scene(&mut renderer, units);
        let before = passes(&renderer);
        let frame = scene_texels(&mut renderer, view);
        (passes(&renderer) - before, frame)
    };
    let (count, empty) = opened(&[], head_on());
    assert_eq!(count, 0, "an opaque level");
    let (count, tinted) = opened(&[pane], head_on());
    assert_eq!(count, 1, "a pane and no fluid");
    assert!(colour_gap(tinted.at(pixel), empty.at(pixel)) > 0.05);
    assert_eq!(opened(&[pane], away).0, 0, "a pane behind the eye");
    assert_eq!(opened(&[water], head_on()).0, 1, "water and no pane");
    assert_eq!(opened(&[water], away).0, 0, "water behind the eye");
    assert_eq!(opened(&[water, pane], head_on()).0, 1, "one pass for both");
    renderer.release_level_resources();
}

// A unit's id is an index into its level, so one kept over a level change
// would draw another level's face or none.
#[test]
fn a_new_level_queues_only_its_own_units_on_its_first_frame() {
    let Some(mut renderer) = glass_renderer() else {
        return;
    };
    let view = head_on();
    let left = Unit::Pane(upright([-1.6, -0.4], [-1.0, 1.0], 4.0, RED));
    let behind = Unit::Pane(upright([-1.6, -0.4], [-1.0, 1.0], 5.0, RED));
    let right = Unit::Pane(upright([0.4, 1.6], [-1.0, 1.0], 4.0, GREEN));
    let water = Unit::water_top([-2.0, 2.0], [2.0, 6.0], -1.0);
    let [on_left, on_right] = [-1.0, 1.0].map(|x| pixel_at(view, Vec3::new(x, 0.1, 4.0), FRAME));
    // Below both panes' reach and between them.
    let on_water = pixel_at(view, Vec3::new(0.0, -1.0, 4.0), FRAME);

    let empty = show(&mut renderer, &[], view);
    let first = show(&mut renderer, &[left, behind, water], view);
    assert_eq!(units(&renderer), 3);
    assert!(colour_gap(first.at(on_left), empty.at(on_left)) > 0.05);
    assert!(colour_gap(first.at(on_water), empty.at(on_water)) > 0.05);

    install_scene(&mut renderer, &[right]);
    assert_eq!(units(&renderer), 0, "nothing carries over an install");
    let second = scene_texels(&mut renderer, view);
    assert_eq!(units(&renderer), 1);
    assert_eq!(second.at(on_left), empty.at(on_left));
    assert_eq!(second.at(on_water), empty.at(on_water));
    assert!(colour_gap(second.at(on_right), empty.at(on_right)) > 0.05);

    let third = show(&mut renderer, &[water], view);
    assert_eq!(units(&renderer), 1);
    assert_eq!(third.at(on_right), empty.at(on_right));
    assert!(colour_gap(third.at(on_water), empty.at(on_water)) > 0.05);

    let before = passes(&renderer);
    show(&mut renderer, &[], view);
    assert_eq!((units(&renderer), passes(&renderer)), (0, before));
    renderer.release_level_resources();
}

/// Alpha rising over four upright strips, clear to solid.
pub(super) const STRIPS: u32 = 4;
pub(super) const STRIP_ALPHA: [u8; 4] = [0, 85, 170, 255];
pub(super) const FADE: RoomMaterial = RoomMaterial {
    size: STRIPS,
    albedo: |x, _| [230, 60, 20, STRIP_ALPHA[x as usize]],
    slot: |_, _| [0, 127, 0, 255],
    glow: None,
    material: Material::Default,
};
const ROOM: Worn = plain(|_, _| [30, 60, 200, 255]);

/// The blue room with `pane` in it, wearing `material` classed `surface`.
fn install_pane(
    renderer: &mut Renderer,
    pane: Option<FixtureFace>,
    material: RoomMaterial,
    surface: TextureSurface,
    lights: &[MapLight],
) {
    let mut faces = room(0).to_vec();
    faces.extend(pane);
    let worn = [
        ROOM,
        Worn {
            material,
            surface,
            ..ROOM
        },
    ];
    install_lit(renderer, &faces, &worn, None, &[], lights);
}

// The pane's own shading is its opaque twin's, scaled by the texel's alpha.
#[test]
fn the_wall_behind_a_pane_shows_through_by_each_texels_alpha() {
    let Some(mut renderer) = glass_renderer() else {
        return;
    };
    let view = head_on();
    let pane = upright([-2.0, 2.0], [-2.0, 2.0], 4.0, 1);
    let mut frame = |pane, surface| {
        install_pane(&mut renderer, pane, FADE, surface, &[]);
        let scene = scene_texels(&mut renderer, view);
        dump(&mut renderer, view, "pane-alpha");
        (scene, frame_at(&mut renderer, view, 0.0))
    };
    let (wall, _) = frame(None, TextureSurface::Opaque);
    let (solid, _) = frame(Some(pane), TextureSurface::Opaque);
    let (clear, pixels) = frame(Some(pane), TRANSLUCENT);
    // The shot rule is no concern of the draw.
    let passes_shots = TextureSurface::Translucent(SeeThroughRules::CUTOUT_DEFAULT);
    assert!(frame(Some(pane), passes_shots).1 == pixels);
    for strip in 0..STRIPS {
        let point = texel_point(pane, STRIPS, Vec2::new(strip as f32 + 0.5, 2.5));
        let pixel = pixel_at(view, point, FRAME);
        let alpha = f32::from(STRIP_ALPHA[strip as usize]) / 255.0;
        let expected = wall.at(pixel).lerp(solid.at(pixel), alpha);
        assert!(
            colour_gap(clear.at(pixel), expected) < 0.005,
            "alpha {alpha}: {} for {expected}",
            clear.at(pixel)
        );
        assert!(
            (clear.at(pixel).w - 1.0).abs() < 1.0e-3,
            "the scene stays opaque: {}",
            clear.at(pixel).w
        );
    }
    let differs = colour_gap(
        solid.at(pixel_at(view, Vec3::new(0.1, 0.1, 4.0), FRAME)),
        wall.at(pixel_at(view, Vec3::new(0.1, 0.1, 4.0), FRAME)),
    );
    assert!(differs > 0.1, "the pane and the wall differ");
    assert!(pixels.as_chunks::<4>().0.iter().all(|px| px[3] == 255));
    renderer.release_level_resources();
}

/// A soft-shadowed static light by the eye, whose highlight on a pane at
/// z = 4 sits in the middle of the view.
fn lamp() -> MapLight {
    MapLight {
        origin: [0.0, 0.3, 0.0],
        light_type: LightType::Point,
        intensity: 2.0,
        color: [1.0; 3],
        falloff_model: FalloffModel::Linear,
        falloff_range: 12.0,
        cone_angle_inner: 0.0,
        cone_angle_outer: 0.0,
        cone_direction: [0.0, 0.0, 1.0],
        is_dynamic: false,
        casts_entity_shadows: false,
        animated_slot: None,
        tags: vec![],
        cell_index: 0,
        shadow_type: ShadowType::Sdf,
    }
}

/// One clear texel with neither highlight nor glow.
pub(super) const CLEAR: RoomMaterial = RoomMaterial {
    size: 1,
    albedo: |_, _| [200, 200, 200, 0],
    slot: |_, _| [0, 127, 60, 255],
    glow: None,
    material: Material::Default,
};

// The texel is wholly clear, so all the pane adds is what sits on the glass:
// as much as the same texel adds to an opaque wall.
#[test]
fn a_clear_texels_highlight_and_glow_keep_their_full_strength() {
    let Some(mut renderer) = glass_renderer() else {
        return;
    };
    let view = head_on();
    let pane = upright([-1.0, 1.0], [-1.0, 1.0], 4.0, 1);
    let pixel = pixel_at(view, Vec3::new(0.05, 0.05, 4.0), FRAME);
    let lights = [lamp()];
    let mut frame = |pane, material, surface, label: &str| {
        install_pane(&mut renderer, pane, material, surface, &lights);
        dump(&mut renderer, view, label);
        scene_texels(&mut renderer, view).at(pixel)
    };
    let wall = frame(None, CLEAR, TextureSurface::Opaque, "clear-none");
    let bare = frame(Some(pane), CLEAR, TextureSurface::Opaque, "clear-solid");
    let clear = frame(Some(pane), CLEAR, TRANSLUCENT, "clear-pane");
    assert!(
        colour_gap(clear, wall) < 0.002,
        "{clear} is the wall's {wall}"
    );

    let shiny = RoomMaterial {
        slot: |_, _| [255, 127, 60, 255],
        ..CLEAR
    };
    let glowing = RoomMaterial {
        glow: Some((|_, _| [0, 220, 60, 255], 1.0)),
        ..CLEAR
    };
    for (material, name) in [(shiny, "highlight"), (glowing, "glow")] {
        let on_wall = frame(Some(pane), material, TextureSurface::Opaque, name) - bare;
        let on_glass = frame(Some(pane), material, TRANSLUCENT, &format!("glass-{name}")) - wall;
        assert!(on_wall.truncate().max_element() > 0.05, "{name}: {on_wall}");
        assert!(
            colour_gap(on_glass, on_wall) < 0.01,
            "{name}: {on_glass} on glass, {on_wall} on a wall"
        );
    }
    renderer.release_level_resources();
}

/// Cracks one texel wide and clear, sunk to the material's full depth, around
/// tinted plates of 3 × 3.
const TEXELS: u32 = 16;
fn on_crack(x: u32, y: u32) -> bool {
    x.is_multiple_of(4) || y.is_multiple_of(4)
}
pub(super) const CRACKED: RoomMaterial = RoomMaterial {
    size: TEXELS,
    albedo: |x, y| [240, 120, 20, if on_crack(x, y) { 0 } else { 220 }],
    slot: |x, y| [0, if on_crack(x, y) { 255 } else { 127 }, 0, 255],
    glow: None,
    material: Material::Glass,
};

/// Frames of a pane wearing `material` as `surface` seen 50° off its normal,
/// at Surface Depth On, then Off.
fn off_axis(
    renderer: &mut Renderer,
    material: RoomMaterial,
    surface: TextureSurface,
    label: &str,
) -> [SceneTexels; 2] {
    let view = off_axis_view();
    let pane = upright([-2.0, 2.0], [-2.0, 2.0], 4.0, 1);
    install_pane(renderer, Some(pane), material, surface, &[]);
    [
        (SurfaceDepthQuality::On, "on"),
        (SurfaceDepthQuality::Off, "off"),
    ]
    .map(|(quality, name)| {
        renderer.set_surface_depth(quality);
        dump(renderer, view, &format!("{label}-{name}"));
        scene_texels(renderer, view)
    })
}

pub(super) fn off_axis_view() -> View {
    view_from(Vec3::new(-3.6, 0.8, 1.0), Vec3::new(0.0, 0.0, 4.0))
}

/// Pixels where `test` holds of both frames' colours.
fn count(a: &SceneTexels, b: &SceneTexels, test: impl Fn(Vec4, Vec4) -> bool) -> usize {
    a.texels
        .iter()
        .zip(&b.texels)
        .filter(|&(&a, &b)| test(a, b))
        .count()
}

// A clear crack shows the room; its sunk sides show the plate they cut. So
// off axis the plates grow into the cracks, and with Surface Depth off the
// cracks are clear edge to edge again.
#[test]
fn cracked_glass_shows_its_cracks_inner_walls_with_surface_depth_on_alone() {
    let Some(mut renderer) = glass_renderer() else {
        return;
    };
    let [on, off] = off_axis(&mut renderer, CRACKED, TRANSLUCENT, "cracked");
    let flat = RoomMaterial {
        slot: |_, _| [0, 127, 0, 255],
        ..CRACKED
    };
    let [flat, _] = off_axis(&mut renderer, flat, TRANSLUCENT, "uncracked");
    install_pane(&mut renderer, None, CRACKED, TextureSurface::Opaque, &[]);
    let room = scene_texels(&mut renderer, off_axis_view());

    let clear = |texel: Vec4| colour_gap(texel, room.texels[0]) < 0.01;
    let cracks = count(&off, &off, |off, _| clear(off));
    let walls = count(&on, &off, |on, off| !clear(on) && clear(off));
    assert!(cracks >= 100, "{cracks} pixels of clear crack");
    assert!(walls >= 40, "{walls} pixels of crack wall");
    assert_eq!(
        count(&off, &flat, |a, b| colour_gap(a, b) > 1.0e-3),
        0,
        "Off is the pane with no height map"
    );
    renderer.release_level_resources();
}

// The panel stands under 5 m off, inside its material's fade distance. A
// quarter of that distance ends short of it, so an opaque panel and a glass one
// draw flat, and back at the authored range they draw the relief they had. A
// cutout keeps its relief throughout: only its texels' size on screen flattens
// it.
#[test]
fn a_short_surface_depth_range_flattens_a_far_opaque_or_glass_panel_and_no_cutout() {
    let Some(mut renderer) = glass_renderer() else {
        return;
    };
    let grate = RoomMaterial {
        material: Material::Grate,
        ..CRACKED
    };
    let solid = RoomMaterial {
        albedo: |x, y| {
            if on_crack(x, y) {
                [20, 20, 20, 255]
            } else {
                [240, 120, 20, 255]
            }
        },
        ..grate
    };
    for (material, surface, label, fades) in [
        (solid, TextureSurface::Opaque, "range-opaque", true),
        (CRACKED, TRANSLUCENT, "range-glass", true),
        (grate, CUTOUT, "range-grate", false),
    ] {
        let [on, off] = off_axis(&mut renderer, material, surface, label);
        renderer.set_surface_depth(SurfaceDepthTier {
            quality: SurfaceDepthQuality::On,
            range: 0.25,
        });
        let short = scene_texels(&mut renderer, off_axis_view());
        renderer.set_surface_depth(SurfaceDepthQuality::On);
        let authored = scene_texels(&mut renderer, off_axis_view());

        let differ = |a: &SceneTexels, b: &SceneTexels| count(a, b, |a, b| a != b);
        assert!(differ(&on, &off) > 0, "{label} has relief at On");
        let expected = if fades { &off } else { &on };
        assert_eq!(differ(&short, expected), 0, "{label} at a short range");
        assert_eq!(differ(&authored, &on), 0, "{label} back at its own range");
    }
    renderer.release_level_resources();
}

// Flat by intent: a height map alone never carves a `glass` texture. The same
// pane classed translucent is the control.
#[test]
fn opaque_glass_with_a_height_map_draws_flat() {
    let Some(mut renderer) = glass_renderer() else {
        return;
    };
    let mut moved = |surface, label| {
        let [on, off] = off_axis(&mut renderer, CRACKED, surface, label);
        count(&on, &off, |a, b| a != b)
    };
    assert_eq!(moved(TextureSurface::Opaque, "opaque-glass"), 0);
    assert!(moved(TRANSLUCENT, "cracked") >= 40);
    renderer.release_level_resources();
}

const PUFF: &str = "glass-proof/puff";

/// One upright billboard instance at `position`, `size` metres across, at age
/// 0 and full opacity.
fn puff(position: Vec3, size: f32) -> Vec<u8> {
    [position.x, position.y, position.z, 0.0, size, 0.0, 1.0, 0.0]
        .iter()
        .flat_map(|value: &f32| value.to_ne_bytes())
        .collect()
}

/// Give the installed level the puffs' sheet. An install drops the last level's
/// sheets, and a sheet needs the install's uploads out of the queue first, which
/// a frame sees to.
fn register_puffs(renderer: &mut Renderer, view: View) {
    scene_texels(renderer, view);
    let content = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content/dev");
    renderer.register_smoke_collection(
        PUFF,
        "smoke_puff_isotropic",
        &content.join("textures"),
        &content.join("cache"),
        SpriteCollectionRegistration {
            baked_sidecar_eligible: false,
            spec_intensity: 0.0,
            spec_exponent: 16.0,
            lifetime: 1.0,
            emissive: 4.0,
        },
    );
}

/// A frame through `view` with `puffs` in it.
fn frame_with_puffs(renderer: &mut Renderer, view: View, puffs: &[u8]) -> SceneTexels {
    let all = VisibleCells::DrawAll;
    let collections = [SpriteCollectionDraw {
        collection: PUFF,
        blend: ParticleBlend::Additive,
        instances: puffs,
    }];
    let live = usize::from(!puffs.is_empty());
    renderer
        .capture_frame_indirect(
            CameraCullVisibility {
                cells: &all,
                path: VisibilityPath::EmptyWorldFallback,
            },
            &[],
            &[],
            &[],
            ShSampleRegionSets {
                visible_cells: &all,
                fog_cells: &[],
                movers: &[],
            },
            None,
            view.view_proj,
            view.eye,
            &collections[..live],
            &[],
            0.0,
            ClearColor {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 1.0,
            },
            FrameScene::World(&Default::default()),
            FirstPersonPass::Omit,
        )
        .frame
        .expect("capture records");
    last_scene_texels(renderer)
}

// The pane is black and solid, in a black room: drawn after the billboard it
// would black it out, drawn before it changes nothing.
#[test]
fn a_billboard_before_a_pane_draws_untinted_by_it() {
    let Some(mut renderer) = glass_renderer() else {
        return;
    };
    const BLACK: Worn = plain(|_, _| [0, 0, 0, 255]);
    let worn = [BLACK, glass(|_, _| [0, 0, 0, 255])];
    let view = head_on();
    let middle = pixel_at(view, Vec3::new(0.0, 0.0, 3.0), FRAME);
    let mut frame = |pane: Option<FixtureFace>, puffs: &[u8]| {
        let mut faces = room(0).to_vec();
        faces.extend(pane);
        install(&mut renderer, &faces, &worn, None, &[]);
        register_puffs(&mut renderer, view);
        let shown = frame_with_puffs(&mut renderer, view, puffs);
        (shown, units(&renderer))
    };
    let pane = upright([-2.0, 2.0], [-2.0, 2.0], 4.0, 1);
    let puffs = puff(Vec3::new(0.0, 0.0, 3.0), 1.2);
    let (dark, _) = frame(None, &[]);
    let (alone, none) = frame(None, &puffs);
    let (before_glass, panes) = frame(Some(pane), &puffs);
    assert_eq!((none, panes), (0, 1), "the pane draws");
    assert!(
        colour_gap(alone.at(middle), dark.at(middle)) > 0.1,
        "the billboard shows: {}",
        alone.at(middle)
    );
    assert_eq!(
        count(&alone, &before_glass, |a, b| colour_gap(a, b) > 1.0e-3),
        0
    );
    renderer.release_level_resources();
}

/// The floor proof's frame side: the floor layer runs at half of it.
const FLOOR_FRAME: u32 = 256;

// The floor reflects what the pre-pass left, and a pane leaves nothing there.
// The pane classed opaque is the control.
#[test]
fn a_pane_over_a_glossy_floor_is_absent_from_its_reflection() {
    let Some(mut renderer) =
        offscreen_renderer_or_skip("a pane over a glossy floor", FLOOR_FRAME, FLOOR_FRAME)
    else {
        return;
    };
    renderer.full_mut().bloom.set_enabled(false);
    renderer.set_ambient_floor(1.0);
    renderer.set_reflection_quality(FluidReflectionQuality::High);
    renderer.set_fluid_reflection_style(FluidReflectionStyle::Smooth);
    let view = view_from(Vec3::new(0.0, 2.5, 1.0), Vec3::new(0.0, 0.5, 8.0));
    let floor = level([-3.0, 3.0], [1.0, 9.0], 0.0, 0);
    let wall = upright([-3.0, 3.0], [0.0, 4.0], 9.0, 1);
    let pane = upright([-1.0, 1.0], [0.1, 1.6], 6.0, 2);
    let mut frame = |pane: Option<FixtureFace>, surface, label| {
        let worn = [
            Worn {
                material: RoomMaterial::WHITE_MIRROR,
                reflects: true,
                ..ROOM
            },
            ROOM,
            Worn {
                surface,
                ..plain(|_, _| [240, 40, 40, 255])
            },
        ];
        let mut faces = vec![floor, wall];
        faces.extend(pane);
        install(&mut renderer, &faces, &worn, Some(&floor_probe(true)), &[]);
        dump(&mut renderer, view, label);
        scene_texels(&mut renderer, view)
    };
    let open = frame(None, TRANSLUCENT, "floor-open");
    let glass = frame(Some(pane), TRANSLUCENT, "floor-pane");
    let solid = frame(Some(pane), TextureSurface::Opaque, "floor-solid");
    // Points of the pane mirrored in the floor, clear of the pane on screen.
    for x in [-0.6, 0.0, 0.6] {
        for y in [0.4, 0.8, 1.2] {
            let pixel = pixel_at(view, Vec3::new(x, -y, 6.0), FLOOR_FRAME);
            assert!(
                colour_gap(glass.at(pixel), open.at(pixel)) < 0.002,
                "({x}, {y}): {} under glass, {} without",
                glass.at(pixel),
                open.at(pixel)
            );
            assert!(
                colour_gap(solid.at(pixel), open.at(pixel)) > 0.1,
                "({x}, {y}): the opaque pane reflects"
            );
        }
    }
    renderer.release_level_resources();
}
