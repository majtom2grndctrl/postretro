// Font weight and style through a whole mod: the committed fixture in both
// runtimes, its rendered frame, and a staged reload of the running UI.
// See: context/lib/ui.md §2, §5

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use postretro_entities::ScriptCtx;
use postretro_foundation::{FontFamilyFiles, FontFiles, FontStyle, FontWeight, ModFontAssets};
use postretro_scripting_core::primitives_registry::PrimitiveRegistry;
use postretro_scripting_core::runtime::{ModManifestResult, ScriptRuntime, ScriptRuntimeConfig};
use postretro_test_log_capture::LogCapture;
use postretro_ui::modal_stack::ScopeTier;
use postretro_ui::text::{FontSystem, build_embedded_font_system, measure_run};
use postretro_ui::theme::UiTheme;
use postretro_ui::tree::{CellValues, ImageSizes, UiDrawData, UiTree};
use postretro_ui::{UiReadSnapshot, UiText, UiTreeEntry};

use crate::App;
use crate::startup::BootState;
use crate::startup::lifecycle::lifecycle_environment_install_tests::commit_staged_manifest;
use crate::startup::lifecycle::tests::test_app;

const SIZE: [u32; 2] = [1280, 720];

fn dev_content() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content/dev")
}

/// Run `source` as a mod's start script, as boot does.
fn initialize(file_name: &str, source: &[u8]) -> ModManifestResult {
    let ctx = ScriptCtx::new();
    let mut primitives = PrimitiveRegistry::new();
    crate::scripting::primitives::register_all(&mut primitives, ctx.clone());
    let mut runtime = ScriptRuntime::new(&primitives, &ScriptRuntimeConfig::default(), &ctx)
        .expect("script runtime constructs");
    let mod_root = tempfile::tempdir().expect("temp mod root");
    std::fs::copy(
        dev_content().join("identity.json"),
        mod_root.path().join("identity.json"),
    )
    .expect("content/dev's identity ledger copies");
    std::fs::write(mod_root.path().join(file_name), source).expect("start script writes");
    runtime
        .run_mod_init(mod_root.path())
        .unwrap_or_else(|error| panic!("{file_name} initializes: {error}"));
    runtime.mod_manifest().expect("mod init commits").clone()
}

fn typescript_fixture() -> ModManifestResult {
    let entry = dev_content().join("scripts/font-weight-fixture.ts");
    let bundled = postretro_script_compiler::bundle_entry(&entry).expect("the fixture bundles");
    initialize("start-script.js", bundled.as_bytes())
}

fn luau_fixture() -> ModManifestResult {
    let source = std::fs::read(dev_content().join("scripts/font-weight-fixture.luau"))
        .expect("the Luau fixture reads");
    initialize("start-script.luau", &source)
}

fn weight(value: u16) -> FontWeight {
    FontWeight::try_from(f64::from(value)).expect("a valid test weight")
}

fn chakra(files: &[(u16, &str)]) -> FontFiles {
    FontFiles::ByWeight(
        files
            .iter()
            .map(|&(value, name)| {
                (
                    weight(value),
                    format!("fonts/chakra-petch/ChakraPetch-{name}.ttf"),
                )
            })
            .collect::<BTreeMap<_, _>>(),
    )
}

#[test]
fn fixture_declares_the_same_theme_fonts_and_tree_in_both_runtimes() {
    let capture = LogCapture::start();
    let typescript = typescript_fixture();
    let luau = luau_fixture();
    capture.assert_nothing_above(log::Level::Info);

    let upright = chakra(&[(400, "Regular"), (700, "Bold")]);
    let families = HashMap::from([
        (
            "Chakra".to_string(),
            FontFamilyFiles {
                normal: upright.clone(),
                italic: Some(chakra(&[(400, "Italic"), (700, "BoldItalic")])),
            },
        ),
        (
            "Chakra Upright".to_string(),
            FontFamilyFiles {
                normal: upright,
                italic: None,
            },
        ),
        (
            "Chakra Plain".to_string(),
            FontFamilyFiles::single("fonts/chakra-petch/ChakraPetch-Regular.ttf"),
        ),
    ]);
    let font_weights = HashMap::from([
        ("regular".to_string(), weight(400)),
        ("strong".to_string(), weight(700)),
        ("hud.value".to_string(), weight(600)),
    ]);
    for (runtime, manifest) in [("TypeScript", &typescript), ("Luau", &luau)] {
        let fonts = ModFontAssets {
            families: families.clone(),
        };
        assert_eq!(manifest.fonts, fonts, "{runtime}");
        assert_eq!(manifest.theme.font_weights, font_weights, "{runtime}");
        assert_eq!(manifest.ui_trees.len(), 1, "{runtime}");
    }
    assert_eq!(typescript.theme, luau.theme);
    assert_eq!(typescript.ui_trees, luau.ui_trees);
}

/// How much of the frame `text`'s glyphs cover, in whole-pixel units.
fn coverage(frame: &image::RgbaImage, text: &UiText, fonts: &mut FontSystem) -> f64 {
    let (width, height) = measure_run(fonts, &text.content, text.font_size, text.face());
    let [left, top] = text.position.map(|edge| edge as u32);
    let mut lit = 0.0;
    for y in top..top + height.ceil() as u32 {
        for x in left..left + width.ceil() as u32 {
            lit += f64::from(frame.get_pixel(x, y).0[1]) / 255.0;
        }
    }
    lit
}

/// The fixture's one frame, through the windowed UI and resolve passes. With
/// `POSTRETRO_FONT_CAPTURE_DIR` set, also writes it there as a PNG.
#[test]
fn fixture_strong_titles_cover_more_than_regular_ones_in_one_frame() {
    let Some(mut renderer) = crate::level_load::test_support::offscreen_renderer_sized_or_skip(
        "fixture_strong_titles_cover_more_than_regular_ones_in_one_frame",
        SIZE[0],
        SIZE[1],
    ) else {
        return;
    };
    let manifest = typescript_fixture();
    let mut fonts = build_embedded_font_system();
    for (family, files) in &manifest.fonts.families {
        assert!(
            fonts.register_mod_family(&dev_content(), family, files),
            "{family}"
        );
    }
    let theme = UiTheme::engine_default().with_override(&manifest.theme.clone().into());
    let tree = &manifest.ui_trees[0].tree;
    let data = UiTree::from_descriptor(tree, &theme).build_draw_data(
        SIZE,
        &mut fonts,
        &ImageSizes::new(),
        &HashMap::new(),
    );

    renderer.set_ui_theme(theme);
    renderer.set_ui_snapshot(UiReadSnapshot::with_trees(
        vec![UiTreeEntry {
            name: manifest.ui_trees[0].name.clone(),
            tier: ScopeTier::Mod,
            capture_mode: tree.capture_mode,
            descriptor: tree.clone(),
            on_commit: None,
        }],
        HashMap::new(),
        CellValues::new(),
        0.0,
        None,
    ));
    let pixels = renderer
        .capture_world_less_frame(&mut fonts, crate::render::SPLASH_CLEAR_COLOR, 0.0)
        .expect("the frame renders");
    let frame = image::RgbaImage::from_raw(SIZE[0], SIZE[1], pixels).expect("a full frame");
    if let Some(dir) = std::env::var_os("POSTRETRO_FONT_CAPTURE_DIR").map(PathBuf::from) {
        std::fs::create_dir_all(&dir).expect("capture dir");
        frame
            .save(dir.join("font-weight-fixture.png"))
            .expect("capture writes");
    }

    for family in ["Inter", "Chakra"] {
        let titles: Vec<&UiText> = data
            .texts
            .iter()
            .filter(|text| text.family == family && text.content == "NIGHT SHIFT")
            .collect();
        let [strong, regular] = titles[..] else {
            panic!("two {family} titles, got {}", titles.len());
        };
        assert_eq!((strong.weight.get(), regular.weight.get()), (700, 400));
        let (strong, regular) = (
            coverage(&frame, strong, &mut fonts),
            coverage(&frame, regular, &mut fonts),
        );
        assert!(
            regular > 0.0 && strong > regular * 1.1,
            "{family}: strong covers {strong}, regular {regular}",
        );
    }
}

/// A mod whose HUD, frontend menu and one other modal each hold a `strong`
/// word in a family with separate files.
fn reload_mod(strong: u16, style: &str, fonts: &str) -> String {
    let tree = |anchor: &str| {
        format!(
            "{{ anchor: '{anchor}', offset: [20, 20], captureMode: 'passthrough', root: {{ kind: 'text', \
             content: 'REACTOR', fontSize: 40, color: [1, 1, 1, 1], font: 'sign', \
             fontWeight: 'strong', fontStyle: '{style}' }} }}"
        )
    };
    format!(
        "globalThis.__postretroModManifest = {{ name: 'Reload', id: 'reload', version: '1', \
         theme: {{ fonts: {{ sign: 'Inter' }}, fontWeights: {{ strong: {strong} }} }}, \
         fonts: {{ {fonts} }}, \
         frontend: {{ menuTree: 'menu', camera: {{ position: [0, 0, 0], yaw: 0, pitch: 0 }} }}, \
         uiTrees: [{{ name: 'hud', alwaysOn: true, tree: {hud} }}, {{ name: 'menu', tree: {menu} }}, \
         {{ name: 'dialog', tree: {dialog} }}] }};",
        hud = tree("topLeft"),
        menu = tree("bottomLeft"),
        dialog = tree("topRight"),
    )
}

fn reload(app: &mut App, source: &str) {
    let mod_root = tempfile::tempdir().expect("temp mod root");
    std::fs::write(mod_root.path().join("start-script.js"), source).expect("start script writes");
    commit_staged_manifest(app, mod_root.path());
}

/// Draw every tree the player sees through the app's own renderer.
fn frame(app: &mut App) -> image::RgbaImage {
    let session = app.session.as_mut().expect("a session");
    let mut trees = session.modal_stack.always_on_layers();
    trees.extend(session.modal_stack.visible_entries());
    let renderer = app.renderer.as_mut().expect("a renderer");
    renderer.set_ui_snapshot(UiReadSnapshot::with_trees(
        trees,
        HashMap::new(),
        CellValues::new(),
        0.0,
        None,
    ));
    let pixels = renderer
        .capture_world_less_frame(
            &mut session.font_system,
            crate::render::SPLASH_CLEAR_COLOR,
            0.0,
        )
        .expect("the frame renders");
    image::RgbaImage::from_raw(SIZE[0], SIZE[1], pixels).expect("a full frame")
}

/// The rightmost lit column among `rows` in the frame's left half.
fn ink_right_edge(frame: &image::RgbaImage, rows: std::ops::Range<u32>) -> u32 {
    (0..SIZE[0] / 2)
        .rev()
        .find(|&x| rows.clone().any(|y| frame.get_pixel(x, y).0[1] > 128))
        .expect("the word draws")
}

// P1: neither edit touches a tree's structure, so only the theme and
// descriptor gates stand between a stale layout and the player.
#[test]
fn a_staged_reload_of_weight_or_style_remeasures_and_redraws_open_text() {
    let Some(renderer) = crate::level_load::test_support::offscreen_renderer_sized_or_skip(
        "a_staged_reload_of_weight_or_style_remeasures_and_redraws_open_text",
        SIZE[0],
        SIZE[1],
    ) else {
        return;
    };
    let mut app = test_app();
    app.renderer = Some(renderer);
    app.boot_state = BootState::Frontend;
    app.session.as_mut().expect("a session").font_system = build_embedded_font_system();
    // The HUD's word is at the top, the menu's at the bottom.
    let trees = [0..SIZE[1] / 2, SIZE[1] / 2..SIZE[1]];

    reload(&mut app, &reload_mod(400, "normal", ""));
    let light = frame(&mut app);
    reload(&mut app, &reload_mod(900, "normal", ""));
    let heavy = frame(&mut app);
    for rows in trees.clone() {
        assert!(
            ink_right_edge(&heavy, rows.clone()) > ink_right_edge(&light, rows),
            "the heavier word is wider in both trees",
        );
    }

    reload(&mut app, &reload_mod(900, "italic", ""));
    let slanted = frame(&mut app);
    for rows in trees {
        let differs = rows
            .flat_map(|y| (0..SIZE[0] / 2).map(move |x| (x, y)))
            .any(|(x, y)| slanted.get_pixel(x, y) != heavy.get_pixel(x, y));
        assert!(differs, "the slant redraws in both trees");
    }
}

fn drawn_style(app: &App, tree: &str) -> Option<FontStyle> {
    let stack = &app.session.as_ref().expect("a session").modal_stack;
    let entry = stack
        .visible_entries()
        .into_iter()
        .find(|entry| entry.name == tree)
        .expect("the tree is open");
    let postretro_ui::descriptor::Widget::Text(text) = entry.descriptor.root else {
        panic!("a text root");
    };
    text.font_style
}

#[test]
fn an_open_modal_takes_a_reloaded_style_when_it_reopens() {
    let mut app = test_app();
    app.boot_state = BootState::Running;
    reload(&mut app, &reload_mod(700, "normal", ""));
    let push = |app: &mut App| {
        let stack = &mut app.session.as_mut().expect("a session").modal_stack;
        stack.push_named("dialog", None);
    };
    push(&mut app);
    reload(&mut app, &reload_mod(700, "italic", ""));
    assert_eq!(drawn_style(&app, "dialog"), Some(FontStyle::Normal));
    app.session.as_mut().expect("a session").modal_stack.pop();
    push(&mut app);
    assert_eq!(drawn_style(&app, "dialog"), Some(FontStyle::Italic));
}

// P2: staged reloads never carry font files, so a weight a reload adds has no
// face until the next start.
#[test]
fn a_reload_that_adds_a_font_file_keeps_the_boot_faces_until_restart() {
    let regular = "Sign: { 400: 'fonts/chakra-petch/ChakraPetch-Regular.ttf' }";
    let with_bold = "Sign: { 400: 'fonts/chakra-petch/ChakraPetch-Regular.ttf', \
                     700: 'fonts/chakra-petch/ChakraPetch-Bold.ttf' }";
    let source = |fonts: &str| {
        reload_mod(700, "normal", fonts).replace("sign: 'Inter'", "sign: 'Sign'")
    };
    let mut app = test_app();
    app.content_root = dev_content();
    app.session.as_mut().expect("a session").font_system = build_embedded_font_system();
    let install = |app: &mut App, fonts: &str| {
        let manifest = initialize("start-script.js", source(fonts).as_bytes());
        app.install_mod_ui_theme_and_fonts(manifest.theme, manifest.fonts);
    };
    let width = |app: &mut App, value: u16| {
        let face = postretro_ui::text::FaceRequest {
            family: "Sign",
            weight: weight(value),
            style: FontStyle::Normal,
        };
        let fonts = &mut app.session.as_mut().expect("a session").font_system;
        measure_run(fonts, "Reactor core breach", 40.0, face).0
    };
    let substituted = "[UI] font 'Sign' has no normal 700 file; drawing normal 400 instead";

    install(&mut app, regular);
    reload(&mut app, &source(with_bold));
    let capture = LogCapture::start();
    let (at_400, at_700) = (width(&mut app, 400), width(&mut app, 700));
    assert_eq!(at_700, at_400, "700 draws the 400 file");
    capture.assert_logged_once(log::Level::Warn, substituted);

    install(&mut app, with_bold);
    capture.clear();
    let (at_400, at_700) = (width(&mut app, 400), width(&mut app, 700));
    assert_ne!(at_700, at_400, "the new file draws after a restart");
    capture.assert_not_logged(log::Level::Warn, substituted);
}
