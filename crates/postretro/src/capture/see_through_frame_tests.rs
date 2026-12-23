// Frame-level proof of a cutout grate's relief on the compiled
// `see-through-cutouts` dev map, through the capture harness's offscreen
// frames, where Surface Depth can be switched between two frames of one level.
// Compile the map beside its source and run with
// `SEE_THROUGH_CUTOUTS_PRL=<absolute path to see-through-cutouts.prl>
// POSTRETRO_SH_STREAMING=sync-proof`, `--features capture -- --ignored`.
// See: context/lib/rendering_pipeline.md §7.2, §7.3 (Surface Depth)

use glam::Vec3;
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

/// The compiled dev map. An ignored test run without it fails rather than
/// passing on a skip.
fn map() -> String {
    std::env::var("SEE_THROUGH_CUTOUTS_PRL")
        .expect("set SEE_THROUGH_CUTOUTS_PRL to the compiled dev map's absolute path")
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
    let scene = serde_json::json!({
        "map": map(),
        "camera": {
            "position": engine(EYE).to_array(),
            "yaw_deg": YAW_DEG,
            "pitch_deg": 0.0,
            "fov_deg": 60.0
        },
        "resolution": [WIDTH, HEIGHT],
        "output": "unused.png",
        "force_full_resident_sh_compose": true,
    });
    let scene = parse_scene(&scene.to_string()).expect("the scene parses");
    let view_proj = capture_view_projection(&scene.camera, WIDTH, HEIGHT);
    let mut capture = PreparedCapture::prepare(&scene).expect("the capture prepares");
    let mut frame = |quality| {
        capture.renderer_mut().set_surface_depth_quality(quality);
        for _ in 0..WARMUP {
            capture.capture_frame().expect("frame captures");
        }
        capture.capture_frame().expect("frame captures")
    };
    let on = frame(SurfaceDepthQuality::On);
    let off = frame(SurfaceDepthQuality::Off);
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

    let clip = view_proj * (engine(OPEN).extend(1.0));
    let ndc = clip.truncate() / clip.w;
    let column = ((ndc.x + 1.0) * 0.5 * WIDTH as f32) as usize;
    let row = ((1.0 - ndc.y) * 0.5 * HEIGHT as f32) as usize;
    let open = row * WIDTH as usize + column;
    assert!(
        !orange(&on[open]) && !orange(&off[open]),
        "the hole is open at both settings: {:?} on, {:?} off",
        on[open],
        off[open]
    );
}
