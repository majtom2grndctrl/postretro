// GPU readback of the font-weight fixture mod: its own script, font files and
// tree, drawn through the UI pass. Self-skips when no GPU adapter is present.
// See: context/lib/ui.md §2, §5

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use postretro_entities::ScriptCtx;
use postretro_scripting_core::primitives_registry::PrimitiveRegistry;
use postretro_scripting_core::runtime::{ModManifestResult, ScriptRuntime, ScriptRuntimeConfig};
use postretro_ui::text::{FontSystem, build_embedded_font_system, measure_run};
use postretro_ui::theme::UiTheme;
use postretro_ui::tree::{ImageSizes, UiTree};

use super::UiText;
use super::text_prepare_gate_test::Rig;
use crate::render::gpu_test_harness::{Readback, try_init_gpu};

const SIZE: [u32; 2] = [1280, 720];

fn dev_content() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content/dev")
}

/// The Luau twin, which runs without the TypeScript compiler. The app's
/// fixture test proves both twins author the same data.
fn fixture() -> ModManifestResult {
    let ctx = ScriptCtx::new();
    let mut primitives = PrimitiveRegistry::new();
    postretro_sim::scripting::primitives::register_all(&mut primitives, ctx.clone());
    let mut runtime = ScriptRuntime::new(&primitives, &ScriptRuntimeConfig::default(), &ctx)
        .expect("script runtime constructs");
    let mod_root = tempfile::tempdir().expect("temp mod root");
    for (from, to) in [
        ("identity.json", "identity.json"),
        ("scripts/font-weight-fixture.luau", "start-script.luau"),
    ] {
        std::fs::copy(dev_content().join(from), mod_root.path().join(to))
            .unwrap_or_else(|error| panic!("{from} copies: {error}"));
    }
    runtime
        .run_mod_init(mod_root.path())
        .expect("the fixture initializes");
    runtime.mod_manifest().expect("mod init commits").clone()
}

/// How much of the frame `text`'s glyphs cover, in whole-pixel units.
fn coverage(frame: &Readback, text: &UiText, fonts: &mut FontSystem) -> f64 {
    let (width, height) = measure_run(fonts, &text.content, text.font_size, text.face());
    let [left, top] = text.position.map(|edge| edge as u32);
    let mut lit = 0.0;
    for y in top..top + height.ceil() as u32 {
        for x in left..left + width.ceil() as u32 {
            lit += f64::from(frame.at(x, y)[1]) / 255.0;
        }
    }
    lit
}

/// With `POSTRETRO_FONT_CAPTURE_DIR` set, also writes the frame there as a PNG.
#[test]
fn strong_titles_cover_more_than_regular_ones_in_one_frame() {
    let Some(ctx) = try_init_gpu() else {
        eprintln!("[font_weight_fixture_test] skipping: no GPU adapter available");
        return;
    };
    let manifest = fixture();
    let mut fonts = build_embedded_font_system();
    for (family, files) in &manifest.fonts.families {
        assert!(
            fonts.register_mod_family(&dev_content(), family, files),
            "{family}"
        );
    }
    let theme = UiTheme::engine_default().with_override(&manifest.theme.clone().into());
    let data = UiTree::from_descriptor(&manifest.ui_trees[0].tree, &theme).build_draw_data(
        SIZE,
        &mut fonts,
        &ImageSizes::new(),
        &HashMap::new(),
    );

    let mut rig = Rig::new(ctx);
    rig.font_system = fonts;
    rig.size = SIZE;
    let layers = [data];
    let frame = rig.frame(&layers).pixels;
    if let Some(dir) = std::env::var_os("POSTRETRO_FONT_CAPTURE_DIR").map(PathBuf::from) {
        std::fs::create_dir_all(&dir).expect("capture dir");
        image::save_buffer(
            dir.join("font-weight-fixture.png"),
            &frame.pixels,
            SIZE[0],
            SIZE[1],
            image::ExtendedColorType::Rgba8,
        )
        .expect("capture writes");
    }

    for family in ["Inter", "Chakra"] {
        let titles: Vec<&UiText> = layers[0]
            .texts
            .iter()
            .filter(|text| text.family == family && text.content == "NIGHT SHIFT")
            .collect();
        let [strong, regular] = titles[..] else {
            panic!("two {family} titles, got {}", titles.len());
        };
        assert_eq!((strong.weight.get(), regular.weight.get()), (700, 400));
        let strong = coverage(&frame, strong, &mut rig.font_system);
        let regular = coverage(&frame, regular, &mut rig.font_system);
        assert!(
            regular > 0.0 && strong > regular * 1.1,
            "{family}: strong covers {strong}, regular {regular}",
        );
    }
}
