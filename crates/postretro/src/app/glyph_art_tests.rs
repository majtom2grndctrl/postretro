// Glyph tests: per-frame resolution into image, text or nothing, following the
// device family and rebinding; and the mod art loader.
// See: context/lib/ui.md §4

use gilrs::Button;
use log::Level;
use postretro_test_log_capture::LogCapture;
use postretro_ui::descriptor::{AnchoredTree, Widget};
use postretro_ui::modal_stack::ScopeTier;

use super::*;
use crate::input::{AuthorLayer, Command, DeviceClass, GlyphDirs, PhysicalInput, PlayerLayer};
use crate::startup::lifecycle::tests::test_app;

pub(super) fn glyph_tree() -> AnchoredTree {
    serde_json::from_value(serde_json::json!({
        "anchor": "center",
        "offset": [0.0, 0.0],
        "root": {
            "kind": "hstack", "gap": 8.0, "padding": 0.0, "align": "center",
            "children": [
                { "kind": "glyph", "command": "nav_confirm", "id": "confirmGlyph" },
                { "kind": "glyph", "command": "dash" },
                { "kind": "text", "content": "SELECT", "fontSize": 16, "color": "ok" },
            ],
        },
    }))
    .unwrap()
}

pub(super) fn app_with_glyphs() -> App {
    let mut app = test_app();
    let session = app.session.as_mut().unwrap();
    session.bindings.set_author_layer(AuthorLayer {
        glyphs: GlyphDirs {
            keyboard_mouse: Some("ui/glyphs/kbm".into()),
            xbox: Some("ui/glyphs/xbox".into()),
            playstation: Some("ui/glyphs/ps".into()),
            nintendo: None,
        },
        ..AuthorLayer::default()
    });
    session.glyph_art.keys = [
        "ui/glyphs/xbox/south",
        "ui/glyphs/xbox/west",
        "ui/glyphs/ps/south",
    ]
    .into_iter()
    .map(str::to_string)
    .collect();
    app.refresh_effective_bindings();
    app
}

/// The resolved children of the test tree's row.
fn resolve(app: &App) -> Vec<Widget> {
    resolve_row(app, glyph_tree())
}

fn resolve_row(app: &App, row: AnchoredTree) -> Vec<Widget> {
    let mut snapshot = postretro_ui::UiReadSnapshot::with_trees(
        vec![postretro_ui::UiTreeEntry {
            name: "row".into(),
            tier: ScopeTier::Mod,
            descriptor: row,
            capture_mode: postretro_ui::descriptor::CaptureMode::Passthrough,
            on_commit: None,
        }],
        Default::default(),
        Default::default(),
        0.0,
        None,
    );
    resolve_snapshot_glyphs(&mut snapshot, app.session.as_ref().unwrap());
    let Widget::HStack(row) = &snapshot.trees[0].descriptor.root else {
        panic!("row is an hstack");
    };
    row.children.clone()
}

pub(super) fn image_asset(widget: &Widget) -> Option<&str> {
    match widget {
        Widget::Image(image) => Some(image.asset.as_str()),
        _ => None,
    }
}

pub(super) fn set_family(app: &mut App, vendor: Option<u16>) {
    let tracker = &mut app.session.as_mut().unwrap().device_family;
    tracker.note_pad(vendor);
    tracker.end_frame();
}

#[test]
fn a_glyph_draws_the_familys_art_and_an_irrelevant_command_draws_nothing() {
    let mut app = app_with_glyphs();
    set_family(&mut app, Some(0x045E));
    let children = resolve(&app);
    assert_eq!(image_asset(&children[0]), Some("ui/glyphs/xbox/south"));
    let Widget::Image(image) = &children[0] else {
        unreachable!()
    };
    assert_eq!(image.id.as_deref(), Some("confirmGlyph"));
    assert!(
        matches!(children[1], Widget::Spacer(_)),
        "dash is irrelevant without a dash descriptor"
    );
    assert!(matches!(children[2], Widget::Text(_)));

    set_family(&mut app, Some(0x054C));
    assert_eq!(image_asset(&resolve(&app)[0]), Some("ui/glyphs/ps/south"));
}

#[test]
fn missing_art_draws_the_input_name() {
    let mut app = app_with_glyphs();
    // Keyboard-and-mouse art is declared but none loaded.
    app.session
        .as_mut()
        .unwrap()
        .device_family
        .note_keyboard_mouse();
    app.session.as_mut().unwrap().device_family.end_frame();
    match &resolve(&app)[0] {
        Widget::Text(text) => assert_eq!(text.content, "ENTER"),
        other => panic!("expected the input name, got {other:?}"),
    }
}

#[test]
fn rebinding_confirm_changes_its_glyph_on_the_next_frame() {
    let mut app = app_with_glyphs();
    set_family(&mut app, None);
    assert_eq!(image_asset(&resolve(&app)[0]), Some("ui/glyphs/xbox/south"));
    let mut player = PlayerLayer::default();
    player.rows.insert(
        (Command::NavConfirm, DeviceClass::Gamepad),
        vec![Some(PhysicalInput::GamepadButton(Button::West))],
    );
    app.session
        .as_mut()
        .unwrap()
        .bindings
        .set_player_layer(player);
    app.refresh_effective_bindings();
    assert_eq!(image_asset(&resolve(&app)[0]), Some("ui/glyphs/xbox/west"));
}

#[test]
fn glyph_directories_stay_inside_the_mod() {
    assert!(is_mod_relative("ui/glyphs/xbox"));
    assert!(is_mod_relative("./ui/glyphs"));
    assert!(!is_mod_relative("../other-mod/glyphs"));
    assert!(!is_mod_relative("ui/../../glyphs"));
    assert!(!is_mod_relative("/abs/glyphs"));
    assert!(read_glyph_dir(Path::new("."), "../escape").is_empty());
}

#[test]
fn the_dev_mods_art_decodes_under_input_keyed_names() {
    let mod_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content/dev");
    let images = read_glyph_dir(&mod_root, "ui/glyphs/xbox");
    let south = images
        .iter()
        .find(|(key, ..)| key == "ui/glyphs/xbox/south")
        .expect("the dev mod ships xbox south art");
    assert_eq!((south.2, south.3), (48, 48));
    assert_eq!(south.1.len(), 48 * 48 * 4);
    for family in ["kbm", "xbox", "ps", "nx"] {
        assert!(
            !read_glyph_dir(&mod_root, &format!("ui/glyphs/{family}")).is_empty(),
            "{family} art ships"
        );
    }
}

#[test]
fn swapping_confirm_and_cancel_changes_the_confirm_glyph_the_same_frame() {
    let mut app = app_with_glyphs();
    app.session
        .as_mut()
        .unwrap()
        .glyph_art
        .keys
        .insert("ui/glyphs/xbox/east".to_string());
    set_family(&mut app, Some(0x045E));
    assert_eq!(image_asset(&resolve(&app)[0]), Some("ui/glyphs/xbox/south"));
    // No separate refresh: the options write itself rebuilds the table.
    app.apply_swap_confirm_cancel(true);
    assert_eq!(image_asset(&resolve(&app)[0]), Some("ui/glyphs/xbox/east"));
}

#[test]
fn loaded_glyph_art_is_current_only_for_its_directories_and_reload_generation() {
    let dirs = GlyphDirs {
        xbox: Some("ui/glyphs/xbox".into()),
        ..GlyphDirs::default()
    };
    let mut state = GlyphArtState::default();
    assert!(!state.is_current(&dirs, None), "nothing loaded yet");

    state.loaded = Some((dirs.clone(), Some(3)));
    assert!(state.is_current(&dirs, Some(3)));
    assert!(
        !state.is_current(&dirs, Some(4)),
        "a staged reload in the same directories reloads the art"
    );
    let moved = GlyphDirs {
        xbox: Some("ui/glyphs/pad".into()),
        ..GlyphDirs::default()
    };
    assert!(!state.is_current(&moved, Some(3)));
}

#[test]
fn an_unknown_glyph_command_draws_nothing_and_warns_once() {
    let capture = LogCapture::start();
    let app = app_with_glyphs();
    let tree: AnchoredTree = serde_json::from_value(serde_json::json!({
        "anchor": "center",
        "offset": [0.0, 0.0],
        "root": {
            "kind": "hstack", "gap": 8.0, "padding": 0.0, "align": "center",
            "children": [{ "kind": "glyph", "command": "nav_confrim" }],
        },
    }))
    .unwrap();
    for _ in 0..3 {
        let mut snapshot = postretro_ui::UiReadSnapshot::with_trees(
            vec![postretro_ui::UiTreeEntry {
                name: "row".into(),
                tier: ScopeTier::Mod,
                descriptor: tree.clone(),
                capture_mode: postretro_ui::descriptor::CaptureMode::Passthrough,
                on_commit: None,
            }],
            Default::default(),
            Default::default(),
            0.0,
            None,
        );
        resolve_snapshot_glyphs(&mut snapshot, app.session.as_ref().unwrap());
        let Widget::HStack(row) = &snapshot.trees[0].descriptor.root else {
            panic!("row is an hstack");
        };
        assert!(matches!(row.children[0], Widget::Spacer(_)));
    }
    capture.assert_logged_once(Level::Warn, "unknown command `nav_confrim`");
    // An irrelevant command is a known id: it draws nothing silently.
    resolve(&app);
    capture.assert_not_logged(Level::Warn, "unknown command `dash`");
}

/// A row of `nav_confirm` glyphs, one per `textShadow` value; null leaves the
/// prop out.
fn shadowed_glyphs(fill: [f32; 4], shadows: &[serde_json::Value]) -> AnchoredTree {
    let glyphs: Vec<_> = shadows
        .iter()
        .map(|shadow| {
            serde_json::json!({ "kind": "glyph", "command": "nav_confirm", "textShadow": shadow })
        })
        .collect();
    serde_json::from_value(serde_json::json!({
        "anchor": "center",
        "offset": [0.0, 0.0],
        "root": {
            "kind": "hstack", "gap": 8.0, "padding": 0.0, "align": "center",
            "fill": fill, "children": glyphs,
        },
    }))
    .unwrap()
}

/// What `tree` draws once its glyphs resolve: how many images, and the outline
/// of each text's shadow. A gameplay tree and a presentation template, whose
/// glyphs resolve through the same code, must agree.
fn drawn_glyphs(app: &App, mut tree: AnchoredTree) -> (usize, Vec<Option<f32>>) {
    use postretro_ui::tree::{CellValues, ImageSizes, PresentationTemplateLayout, UiTree};

    let children = resolve_row(app, tree.clone());
    let Widget::HStack(row) = &mut tree.root else {
        panic!("row is an hstack");
    };
    row.children = children;
    let theme = postretro_ui::theme::UiTheme::engine_default();
    let mut fonts = postretro_ui::text::build_embedded_font_system();
    let images: ImageSizes = [("ui/glyphs/xbox/south".to_string(), [32.0, 32.0])].into();
    let size = [1280, 720];
    let in_tree = UiTree::from_descriptor(&tree, &theme).build_draw_data(
        size,
        &mut fonts,
        &images,
        &Default::default(),
    );
    let in_template = PresentationTemplateLayout::from_widget(&tree.root, &theme).build_draw_data(
        size,
        &mut fonts,
        &images,
        0,
        &CellValues::new(),
        0.0,
    );
    let [in_tree, in_template] = [in_tree, in_template].map(|draw| {
        let outlines: Vec<_> = draw
            .texts
            .iter()
            .map(|text| text.shadow.map(|shadow| shadow.outline))
            .collect();
        let images = draw
            .images
            .iter()
            .map(|(_, quads)| quads.instances.len())
            .sum();
        (images, outlines)
    });
    assert_eq!(in_tree, in_template);
    in_tree
}

#[test]
fn a_glyph_label_takes_a_shadow_as_other_text_does() {
    let mut app = app_with_glyphs();
    let tracker = &mut app.session.as_mut().unwrap().device_family;
    tracker.note_keyboard_mouse();
    tracker.end_frame();
    let shadows = [
        serde_json::Value::Null,
        serde_json::json!("none"),
        serde_json::json!("default"),
        serde_json::json!({ "color": [0, 0, 0, 1], "outline": 3 }),
    ];
    // The keyboard has no art, so each glyph draws its input's name.
    assert_eq!(
        drawn_glyphs(&app, shadowed_glyphs([0.0; 4], &shadows)),
        (0, vec![Some(1.0), None, Some(1.0), Some(3.0)])
    );
    assert_eq!(
        drawn_glyphs(&app, shadowed_glyphs([1.0; 4], &shadows)),
        (0, vec![None, None, Some(1.0), Some(3.0)])
    );
}

#[test]
fn a_glyph_drawing_art_ignores_its_text_shadow() {
    let mut app = app_with_glyphs();
    set_family(&mut app, Some(0x045E));
    let capture = LogCapture::start();
    let shadows = [
        serde_json::Value::Null,
        serde_json::json!({ "color": [0, 0, 0, 1], "outline": 3 }),
        serde_json::json!("no.such.shadow"),
    ];
    let art = resolve_row(&app, shadowed_glyphs([0.0; 4], &shadows));
    assert!(art.iter().all(|glyph| *glyph == art[0]), "{art:?}");
    assert_eq!(
        drawn_glyphs(&app, shadowed_glyphs([0.0; 4], &shadows)),
        (3, vec![])
    );
    capture.assert_not_logged(Level::Warn, "textShadow");
}
