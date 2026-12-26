// Frame-level proofs of Surface Depth by class on compiled dev maps, a cutout
// grate's relief and opaque glass's flatness, through the capture harness's
// offscreen frames, where Surface Depth can be switched between two frames of
// one level. Compile each map beside its source and run with
// `SEE_THROUGH_CUTOUTS_PRL=<absolute path to see-through-cutouts.prl>
// SPECULAR_TEXEL_PRL=<absolute path to specular-texel-sharpness.prl>
// POSTRETRO_SH_STREAMING=sync-proof`, `--features capture -- --ignored`.
// See: context/lib/rendering_pipeline.md §7.2, §7.3 (Surface Depth)

use glam::{Mat4, Vec3};
use postretro_render_cpu::surface_depth::SurfaceDepthQuality;

use super::prepared::PreparedCapture;
use super::scene::parse_scene;
use super::setup::capture_view_projection;

const UNIT: f32 = 0.0254;
const WIDTH: u32 = 480;
const HEIGHT: u32 = 270;
/// Frames rendered before any comparison, so streamed SH has settled.
const WARMUP: usize = 3;
/// The eye, map units: off the grate's south-east corner, about 55° from its
/// south face's normal, looking at that face's middle over 2.7 m.
const EYE: [f32; 3] = [150.0, 180.0, 32.0];
const YAW_DEG: f32 = 145.0;
/// A point of the south face in a hole, near its side toward the eye: the
/// sight line through it clears the far side at any relief.
const OPEN: [f32; 3] = [60.0, 240.0, 42.0];

/// A map-space point (TrenchBroom units, Z up) in engine metres.
fn engine([x, y, z]: [f32; 3]) -> Vec3 {
    Vec3::new(-y, z, -x) * UNIT
}

/// The compiled dev map `variable` names. An ignored test run without it fails
/// rather than passing on a skip.
fn map(variable: &str) -> String {
    std::env::var(variable)
        .unwrap_or_else(|_| panic!("set {variable} to the compiled dev map's absolute path"))
}

/// Frames of `map` from map-space `eye`, level, at Surface Depth On, then Off,
/// and their view-projection.
fn on_and_off(map: String, eye: [f32; 3], yaw_deg: f32) -> ([Vec<u8>; 2], Mat4) {
    let scene = serde_json::json!({
        "map": map,
        "camera": {
            "position": engine(eye).to_array(),
            "yaw_deg": yaw_deg,
            "pitch_deg": 0.0,
            "fov_deg": 60.0
        },
        "resolution": [WIDTH, HEIGHT],
        "output": "unused.png",
        "force_full_resident_sh_compose": true,
    });
    let scene = parse_scene(&scene.to_string()).expect("the scene parses");
    let mut capture = PreparedCapture::prepare(&scene).expect("the capture prepares");
    let frames = [SurfaceDepthQuality::On, SurfaceDepthQuality::Off].map(|quality| {
        capture.renderer_mut().set_surface_depth(quality);
        for _ in 0..WARMUP {
            capture.capture_frame().expect("frame captures");
        }
        capture.capture_frame().expect("frame captures")
    });
    let view_proj = capture_view_projection(&scene.camera, WIDTH, HEIGHT);
    (frames, view_proj)
}

/// The index of the pixel that shows map-space `point`, which must be in view.
fn pixel_of(view_proj: Mat4, point: [f32; 3]) -> usize {
    let clip = view_proj * (engine(point).extend(1.0));
    let ndc = clip.truncate() / clip.w;
    assert!(
        clip.w > 0.0 && ndc.x.abs() < 1.0 && ndc.y.abs() < 1.0,
        "{point:?} is in view: {ndc}"
    );
    let column = ((ndc.x + 1.0) * 0.5 * WIDTH as f32) as usize;
    let row = ((1.0 - ndc.y) * 0.5 * HEIGHT as f32) as usize;
    row * WIDTH as usize + column
}

/// Whether a pixel shows the grate, the one orange thing in view.
fn orange(pixel: &[u8; 4]) -> bool {
    let [r, g, b, _] = *pixel;
    r > g.saturating_add(8) && g > b
}

/// With `SEE_THROUGH_FRAME_DUMP` set to a directory, write `frame` there as a
/// PNG named `label`, to look at.
fn dump(label: &str, frame: &[u8]) {
    let Ok(dir) = std::env::var("SEE_THROUGH_FRAME_DUMP") else {
        return;
    };
    image::RgbaImage::from_raw(WIDTH, HEIGHT, frame.to_vec())
        .expect("an RGBA frame")
        .save(std::path::Path::new(&dir).join(format!("{label}.png")))
        .expect("the dump writes");
}

// Seen off axis with Surface Depth on, a grate's holes show the sides of its
// bars where the flat lattice shows the room behind. At Off the sides are
// gone; the holes stay open at both settings.
#[test]
#[ignore = "requires a GPU adapter and SEE_THROUGH_CUTOUTS_PRL (see-through-cutouts compiled under content/dev/maps); run under POSTRETRO_SH_STREAMING=sync-proof"]
fn dev_map_grate_shows_inner_walls_in_its_holes_with_surface_depth_on_alone() {
    let ([on, off], view_proj) = on_and_off(map("SEE_THROUGH_CUTOUTS_PRL"), EYE, YAW_DEG);
    dump("grate-on", &on);
    dump("grate-off", &off);

    let (on, off) = (on.as_chunks::<4>().0, off.as_chunks::<4>().0);
    let count = |keep: &dyn Fn(&[u8; 4], &[u8; 4]) -> bool| {
        on.iter().zip(off).filter(|(on, off)| keep(on, off)).count()
    };
    let bars = count(&|_, off| orange(off));
    let walls = count(&|on, off| orange(on) && !orange(off));
    let lost = count(&|on, off| !orange(on) && orange(off));
    eprintln!("[SeeThroughFrame] {bars} bar pixels at Off, {walls} more and {lost} fewer at On");
    assert!(bars > 2000, "the grate is in view: {bars}");
    assert!(
        walls * 10 > bars,
        "relief adds inner walls: {walls} over {bars}"
    );

    let open = pixel_of(view_proj, OPEN);
    assert!(
        !orange(&on[open]) && !orange(&off[open]),
        "the hole is open at both settings: {:?} on, {:?} off",
        on[open],
        off[open]
    );
}

/// Map units: the glass panel on `specular-texel-sharpness`' north wall fills
/// the view, and so does the carved concrete of its south wall.
const PANEL_EYE: [f32; 3] = [64.0, 444.0, 64.0];
const CARVED_EYE: [f32; 3] = [200.0, 60.0, 64.0];
/// Points on two of the panel's tiles, one in each column. Both tiles are sharp
/// ones, whose highlights are too small to whiten them here.
const PANEL_TILES: [[f32; 3]; 2] = [[52.0, 504.0, 76.0], [84.0, 504.0, 50.0]];
/// The movers beside them, seen as squarely: `glass_mover`, 64 units east of the
/// panel and wearing its tiles, and `carved_door`, which fills its view.
const GLASS_MOVER_EYE: [f32; 3] = [128.0, 444.0, 64.0];
const CARVED_DOOR_EYE: [f32; 3] = [336.0, 60.0, 72.0];
const GLASS_MOVER_TILES: [[f32; 3]; 2] = [[116.0, 504.0, 76.0], [148.0, 504.0, 50.0]];

/// Whether a pixel shows a glass tile, sRGB (140, 180, 190): greener than its
/// red by a sixth, as neither the room's greys nor the clear colour is.
fn pale_cyan(pixel: &[u8; 4]) -> bool {
    let [r, g, b, _] = pixel.map(u32::from);
    g * 6 > r * 7 && b > r
}

// Flat by intent: `test/glass_gloss_tiles` has a height map and no `surface`
// key, so it is opaque and never marches. The carved wall is the control.
#[test]
#[ignore = "requires a GPU adapter and SPECULAR_TEXEL_PRL (specular-texel-sharpness compiled under content/dev/maps); run under POSTRETRO_SH_STREAMING=sync-proof"]
fn dev_map_opaque_glass_with_a_height_map_captures_alike_at_surface_depth_on_and_off() {
    let ([on, off], view_proj) = on_and_off(map("SPECULAR_TEXEL_PRL"), PANEL_EYE, 90.0);
    dump("glass-tiles-on", &on);
    dump("glass-tiles-off", &off);
    for tile in PANEL_TILES {
        let shown = on.as_chunks::<4>().0[pixel_of(view_proj, tile)];
        assert!(pale_cyan(&shown), "the panel's tile at {tile:?}: {shown:?}");
    }
    assert!(on == off, "opaque glass marches");

    let ([on, off], _) = on_and_off(map("SPECULAR_TEXEL_PRL"), CARVED_EYE, 270.0);
    dump("carved-on", &on);
    dump("carved-off", &off);
    assert!(on != off, "the carved wall marches at On alone");
}

// The same tiles on a mover, which shades through its own pipelines. The carved
// door is the control: a mover with relief does march.
#[test]
#[ignore = "requires a GPU adapter and SPECULAR_TEXEL_PRL (specular-texel-sharpness compiled under content/dev/maps); run under POSTRETRO_SH_STREAMING=sync-proof"]
fn dev_map_mover_in_opaque_glass_captures_alike_at_surface_depth_on_and_off() {
    let ([on, off], view_proj) = on_and_off(map("SPECULAR_TEXEL_PRL"), GLASS_MOVER_EYE, 90.0);
    dump("glass-mover-on", &on);
    dump("glass-mover-off", &off);
    for tile in GLASS_MOVER_TILES {
        let shown = on.as_chunks::<4>().0[pixel_of(view_proj, tile)];
        assert!(pale_cyan(&shown), "the mover's tile at {tile:?}: {shown:?}");
    }
    assert!(on == off, "a mover in opaque glass marches");

    let ([on, off], _) = on_and_off(map("SPECULAR_TEXEL_PRL"), CARVED_DOOR_EYE, 270.0);
    dump("carved-door-on", &on);
    dump("carved-door-off", &off);
    assert!(on != off, "the carved door marches at On alone");
}
