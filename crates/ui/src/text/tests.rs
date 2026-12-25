// What draws a requested weight and style, measured by the files the shaped
// glyphs come from, and which texts share shaped words. The host fonts here are
// always fixtures: a machine's own cannot change a result, and none of the
// substitution tests runs without a host face the text stack would otherwise
// prefer.

use std::collections::BTreeMap;
use std::path::PathBuf;

use cosmic_text::fontdb;
use postretro_scripting_core::data_descriptors::{FontFamilyFiles, FontFiles};
use postretro_test_log_capture::LogCapture;

use super::*;

/// The first fallback family cosmic-text tries on Linux, macOS and Windows.
const HOST_FALLBACKS: [&str; 3] = ["Noto Sans", ".SF NS", "Segoe UI"];

const REGULAR: &str = "ChakraPetch-Regular";
const BOLD: &str = "ChakraPetch-Bold";
const ITALIC: &str = "ChakraPetch-Italic";
const BOLD_ITALIC: &str = "ChakraPetch-BoldItalic";

fn fixture_fonts() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content/dev/fonts/chakra-petch")
}

fn fixture_bytes(post_script_name: &str) -> Vec<u8> {
    std::fs::read(fixture_fonts().join(format!("{post_script_name}.ttf"))).expect("fixture font")
}

fn weight(value: u16) -> FontWeight {
    FontWeight::try_from(f64::from(value)).expect("a valid test weight")
}

fn by_weight(files: &[(u16, &str)]) -> FontFiles {
    FontFiles::ByWeight(
        files
            .iter()
            .map(|&(value, name)| (weight(value), format!("{name}.ttf")))
            .collect::<BTreeMap<_, _>>(),
    )
}

fn family(normal: &[(u16, &str)], italic: &[(u16, &str)]) -> FontFamilyFiles {
    FontFamilyFiles {
        normal: by_weight(normal),
        italic: (!italic.is_empty()).then(|| by_weight(italic)),
    }
}

fn request(family: &str, value: u16, style: FontStyle) -> FaceRequest<'_> {
    FaceRequest {
        family,
        weight: weight(value),
        style,
    }
}

/// Load a face as an installed host font: under `families`, at `value`.
fn install_host_face(
    fonts: &mut FontSystem,
    bytes: Vec<u8>,
    families: &[&str],
    value: u16,
    style: fontdb::Style,
) {
    let mut parsed = fontdb::Database::new();
    parsed.load_font_data(bytes);
    let mut info = parsed.faces().next().expect("a host face").clone();
    info.families = families
        .iter()
        .map(|name| ((*name).to_string(), fontdb::Language::English_UnitedStates))
        .collect();
    info.weight = fontdb::Weight(value);
    info.style = style;
    info.post_script_name = format!("Host-{value}-{style:?}");
    fonts.cosmic_mut().db_mut().push_face_info(info);
}

/// The engine's families beside host fallback faces at every weight and style
/// the tests ask for, so a request that leaves its own family finds a host face
/// that matches it exactly.
fn fonts_with_host_fallbacks() -> FontSystem {
    let mut fonts = build_embedded_font_system();
    for value in [1, 400, 500, 550, 600, 700, 900] {
        for style in [fontdb::Style::Normal, fontdb::Style::Italic] {
            install_host_face(
                &mut fonts,
                fixture_bytes(REGULAR),
                &HOST_FALLBACKS,
                value,
                style,
            );
        }
    }
    fonts
}

struct Shaped {
    /// The PostScript name of the file each glyph came from.
    files: Vec<String>,
    weight: u16,
    slanted: bool,
    width: f32,
}

fn shape(fonts: &mut FontSystem, face: FaceRequest<'_>, content: &str) -> Shaped {
    let mut buffer = TextBuffer::new(fonts.cosmic_mut(), Metrics::new(24.0, 30.0));
    buffer.set_size(None, None);
    buffer.set_text(
        content,
        &fonts.attrs(face, content),
        Shaping::Advanced,
        None,
    );
    buffer.shape_until_scroll(fonts.cosmic_mut(), false);
    let run = buffer.layout_runs().next().expect("one line");
    let db = fonts.cosmic.db();
    Shaped {
        files: run
            .glyphs
            .iter()
            .map(|glyph| {
                let face = db.face(glyph.font_id).expect("a loaded face");
                face.post_script_name.clone()
            })
            .collect(),
        weight: run.glyphs[0].font_weight.0,
        slanted: run.glyphs[0]
            .cache_key_flags
            .contains(cosmic_text::CacheKeyFlags::FAKE_ITALIC),
        width: run.glyphs.iter().map(|glyph| glyph.w).sum(),
    }
}

/// The one file that draws all of a plain sample.
fn drawn_file(fonts: &mut FontSystem, face: FaceRequest<'_>) -> String {
    let mut files = shape(fonts, face, "Wave 07").files;
    files.dedup();
    assert_eq!(files.len(), 1, "one file draws the sample, got {files:?}");
    files.remove(0)
}

fn register(fonts: &mut FontSystem, name: &str, files: &FontFamilyFiles) {
    assert!(fonts.register_mod_family(&fixture_fonts(), name, files));
}

// The host faces are only a guard if a request outside the registry does pick
// one: this is what the picking tests would read if the table stopped working.
#[test]
fn an_unpicked_request_for_a_missing_weight_lands_on_the_host_fallback() {
    let mut fonts = build_embedded_font_system();
    install_host_face(
        &mut fonts,
        fixture_bytes(REGULAR),
        &["Titles"],
        400,
        fontdb::Style::Normal,
    );
    install_host_face(
        &mut fonts,
        fixture_bytes(BOLD),
        &HOST_FALLBACKS,
        700,
        fontdb::Style::Normal,
    );
    let drawn = drawn_file(&mut fonts, request("Titles", 700, FontStyle::Normal));
    assert_eq!(drawn, "Host-700-Normal");
}

#[test]
fn a_missing_weight_draws_and_measures_from_its_own_family() {
    let mut fonts = fonts_with_host_fallbacks();
    register(&mut fonts, "Titles", &family(&[(400, REGULAR)], &[]));
    let bold = request("Titles", 700, FontStyle::Normal);
    assert_eq!(drawn_file(&mut fonts, bold), REGULAR);
    let shaped = shape(&mut fonts, bold, "Reactor core");
    let (measured, _) = measure_run(&mut fonts, "Reactor core", 24.0, bold, 1.0);
    assert_eq!(measured, shaped.width);
}

#[test]
fn four_files_each_draw_their_own_weight_and_style_without_a_warning() {
    let mut fonts = fonts_with_host_fallbacks();
    register(
        &mut fonts,
        "Titles",
        &family(
            &[(400, REGULAR), (700, BOLD)],
            &[(400, ITALIC), (700, BOLD_ITALIC)],
        ),
    );
    let capture = LogCapture::start();
    for (value, style, file) in [
        (400, FontStyle::Normal, REGULAR),
        (700, FontStyle::Normal, BOLD),
        (400, FontStyle::Italic, ITALIC),
        (700, FontStyle::Italic, BOLD_ITALIC),
    ] {
        let face = request("Titles", value, style);
        assert_eq!(drawn_file(&mut fonts, face), file);
        let shaped = shape(&mut fonts, face, "Reactor core");
        assert!(!shaped.slanted, "{file} is drawn as the file has it");
        let (measured, _) = measure_run(&mut fonts, "Reactor core", 24.0, face, 1.0);
        assert_eq!(measured, shaped.width, "{file} measures what it draws");
    }
    capture.assert_nothing_above(log::Level::Info);
}

#[test]
fn a_missing_weight_takes_the_nearest_file_and_a_tie_goes_heavier() {
    let mut fonts = fonts_with_host_fallbacks();
    register(
        &mut fonts,
        "Titles",
        &family(&[(400, REGULAR), (700, BOLD)], &[]),
    );
    for (value, file) in [(500, REGULAR), (550, BOLD), (600, BOLD), (900, BOLD)] {
        let drawn = drawn_file(&mut fonts, request("Titles", value, FontStyle::Normal));
        assert_eq!(drawn, file, "weight {value}");
    }
}

#[test]
fn weights_outside_a_family_draw_at_its_nearest_end() {
    let mut fonts = fonts_with_host_fallbacks();
    // A plain path to a static file supplies the weight the file declares.
    let mut black = fixture_bytes(BOLD);
    patch_os2(&mut black, OS2_WEIGHT_CLASS, 900);
    let dir = tempfile::tempdir().expect("temp dir");
    std::fs::write(dir.path().join("Black.ttf"), black).expect("write font");
    assert!(fonts.register_mod_family(dir.path(), "Black", &FontFamilyFiles::single("Black.ttf"),));
    let shaped = shape(
        &mut fonts,
        request("Black", 400, FontStyle::Normal),
        "Wave 07",
    );
    assert_eq!((shaped.files[0].as_str(), shaped.weight), (BOLD, 900));

    for (asked, drawn) in [(1, 100), (900, 800)] {
        let shaped = shape(
            &mut fonts,
            request(UI_MONO_FONT_FAMILY, asked, FontStyle::Normal),
            "Wave 07",
        );
        assert_eq!(shaped.weight, drawn);
        assert!(shaped.files[0].starts_with("JetBrainsMono"), "{asked}");
    }
}

#[test]
fn style_picks_a_side_before_weight() {
    let mut fonts = fonts_with_host_fallbacks();
    register(
        &mut fonts,
        "Titles",
        &family(&[(400, REGULAR), (700, BOLD)], &[(400, ITALIC)]),
    );
    let bold_italic = request("Titles", 700, FontStyle::Italic);
    assert_eq!(drawn_file(&mut fonts, bold_italic), ITALIC);
}

#[test]
fn italic_text_with_no_italic_file_slants_the_upright_at_its_width() {
    let mut fonts = fonts_with_host_fallbacks();
    register(&mut fonts, "Titles", &family(&[(400, REGULAR)], &[]));
    for name in ["Titles", UI_FONT_FAMILY] {
        let upright = shape(
            &mut fonts,
            request(name, 400, FontStyle::Normal),
            "Reactor core",
        );
        let italic = shape(
            &mut fonts,
            request(name, 400, FontStyle::Italic),
            "Reactor core",
        );
        assert_eq!(italic.files, upright.files, "{name}");
        assert_eq!(italic.width, upright.width, "{name}");
        assert!(italic.slanted && !upright.slanted, "{name}");
    }
}

#[test]
fn a_substitution_warns_once_per_request_until_the_next_theme_install() {
    let mut fonts = fonts_with_host_fallbacks();
    register(&mut fonts, "Titles", &family(&[(400, REGULAR)], &[]));
    let capture = LogCapture::start();
    let draw_all = |fonts: &mut FontSystem| {
        for _ in 0..3 {
            for (name, value, style) in [
                ("Titles", 700, FontStyle::Normal),
                ("Titles", 900, FontStyle::Normal),
                ("Titles", 700, FontStyle::Italic),
                ("Titles", 400, FontStyle::Normal),
                (UI_FONT_FAMILY, 650, FontStyle::Normal),
            ] {
                measure_run(fonts, "Wave", 16.0, request(name, value, style), 1.0);
            }
        }
    };
    let expected = [
        "[UI] font 'Titles' has no normal 700 file; drawing normal 400 instead",
        "[UI] font 'Titles' has no normal 900 file; drawing normal 400 instead",
        "[UI] font 'Titles' has no italic 700 file; drawing normal 400, slanted instead",
    ];
    draw_all(&mut fonts);
    assert_warnings(&capture, &expected);
    fonts.rearm_substitution_warnings();
    draw_all(&mut fonts);
    assert_warnings(&capture, &[expected, expected].concat());
}

fn assert_warnings(capture: &LogCapture, expected: &[&str]) {
    let warnings: Vec<String> = capture
        .records()
        .into_iter()
        .filter(|record| record.level <= log::Level::Warn)
        .map(|record| record.message)
        .collect();
    assert_eq!(warnings, expected);
}

// Offsets into the OS/2 table.
const OS2_WEIGHT_CLASS: usize = 4;
const OS2_WIDTH_CLASS: usize = 6;

fn patch_os2(bytes: &mut [u8], field: usize, value: u16) {
    let record = bytes[12..]
        .as_chunks::<16>()
        .0
        .iter()
        .find(|record| &record[..4] == b"OS/2")
        .expect("an OS/2 table");
    let table = u32::from_be_bytes(record[8..12].try_into().expect("four bytes")) as usize;
    bytes[table + field..table + field + 2].copy_from_slice(&value.to_be_bytes());
}

#[test]
fn files_draw_under_their_keys_whatever_they_declare() {
    let mut fonts = fonts_with_host_fallbacks();
    // Each file declares another weight and style than its key, and the family
    // "Chakra Petch". The upright also declares a condensed width class.
    let mut condensed = fixture_bytes(BOLD_ITALIC);
    patch_os2(&mut condensed, OS2_WIDTH_CLASS, 3);
    let dir = tempfile::tempdir().expect("temp dir");
    std::fs::write(dir.path().join("a.ttf"), condensed).expect("write font");
    std::fs::write(dir.path().join("b.ttf"), fixture_bytes(REGULAR)).expect("write font");
    let files = FontFamilyFiles {
        normal: FontFiles::ByWeight(BTreeMap::from([(weight(400), "a.ttf".to_string())])),
        italic: Some(FontFiles::ByWeight(BTreeMap::from([(
            weight(700),
            "b.ttf".to_string(),
        )]))),
    };
    assert!(fonts.register_mod_family(dir.path(), "Titles", &files));
    for (value, style, file) in [
        (400, FontStyle::Normal, BOLD_ITALIC),
        (700, FontStyle::Italic, REGULAR),
    ] {
        let face = request("Titles", value, style);
        assert_eq!(drawn_file(&mut fonts, face), file);
    }
}

#[test]
fn a_variable_file_under_one_weight_draws_only_there() {
    let mut fonts = fonts_with_host_fallbacks();
    let files = FontFamilyFiles {
        normal: FontFiles::ByWeight(BTreeMap::from([(
            weight(400),
            "InterVariable.ttf".to_string(),
        )])),
        italic: None,
    };
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/fonts");
    assert!(fonts.register_mod_family(&assets, "Body", &files));
    let capture = LogCapture::start();
    let shaped = shape(&mut fonts, request("Body", 700, FontStyle::Normal), "Wave");
    assert_eq!(shaped.weight, 400);
    assert!(shaped.files[0].starts_with("Inter"));
    assert_warnings(
        &capture,
        &["[UI] font 'Body' has no normal 700 file; drawing normal 400 instead"],
    );
}

/// Where `tag`'s directory record starts, and the bytes its table covers.
fn table_record(bytes: &[u8], tag: &[u8; 4]) -> (usize, std::ops::Range<usize>) {
    let read = |at: usize| u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
    let record = (12..)
        .step_by(16)
        .find(|&at| &bytes[at..at + 4] == tag)
        .expect("the table is listed");
    let start = read(record + 8);
    (record, start..start + read(record + 12))
}

#[test]
fn an_unusable_file_is_skipped_and_the_rest_of_its_family_serves() {
    let dir = tempfile::tempdir().expect("temp dir");
    std::fs::write(dir.path().join("400.ttf"), fixture_bytes(REGULAR)).expect("write font");
    std::fs::write(dir.path().join("bad.ttf"), b"not a font").expect("write font");
    // Both keep the name table, which is all the font database reads.
    let mut cut = fixture_bytes(BOLD);
    cut.truncate(table_record(&cut, b"name").1.end);
    std::fs::write(dir.path().join("cut.ttf"), cut).expect("write font");
    let mut unmapped = fixture_bytes(BOLD);
    let (record, _) = table_record(&unmapped, b"cmap");
    unmapped[record..record + 4].copy_from_slice(b"xxxx");
    std::fs::write(dir.path().join("unmapped.ttf"), unmapped).expect("write font");
    for bold in ["absent.ttf", "bad.ttf", "cut.ttf", "unmapped.ttf"] {
        let mut fonts = fonts_with_host_fallbacks();
        let files = FontFamilyFiles {
            normal: FontFiles::ByWeight(BTreeMap::from([
                (weight(400), "400.ttf".to_string()),
                (weight(700), bold.to_string()),
            ])),
            italic: None,
        };
        let capture = LogCapture::start();
        assert!(fonts.register_mod_family(dir.path(), "Titles", &files));
        assert!(
            capture.records().iter().any(|record| {
                record.level == log::Level::Warn
                    && record.message.contains("Titles")
                    && record.message.contains(bold)
            }),
            "{bold} is named",
        );
        let drawn = drawn_file(&mut fonts, request("Titles", 700, FontStyle::Normal));
        assert_eq!(drawn, REGULAR, "{bold}");
    }
}

#[test]
fn a_family_with_no_upright_file_left_is_not_registered() {
    let mut fonts = build_embedded_font_system();
    let files = family(&[(400, "Absent")], &[(400, ITALIC)]);
    let generation = fonts.generation();
    assert!(!fonts.register_mod_family(&fixture_fonts(), "Titles", &files));
    assert!(!fonts.family_is_registered("Titles"));
    assert_eq!(fonts.generation(), generation);
}

#[test]
fn the_engine_family_outranks_host_copies_and_a_mod_family_outranks_both() {
    let mut fonts = build_embedded_font_system();
    for (value, style) in [
        (400, fontdb::Style::Normal),
        (600, fontdb::Style::Normal),
        (700, fontdb::Style::Normal),
        (400, fontdb::Style::Italic),
    ] {
        install_host_face(
            &mut fonts,
            fixture_bytes(REGULAR),
            &[UI_FONT_FAMILY],
            value,
            style,
        );
    }
    let requests = [
        (400, FontStyle::Normal),
        (600, FontStyle::Normal),
        (700, FontStyle::Normal),
        (400, FontStyle::Italic),
    ];
    let assert_engine_draws = |fonts: &mut FontSystem| {
        for (value, style) in requests {
            let face = request(UI_FONT_FAMILY, value, style);
            let shaped = shape(fonts, face, "Wave");
            assert!(shaped.files[0].starts_with("Inter"), "{:?}", shaped.files);
            assert_eq!(shaped.weight, value);
            assert_eq!(shaped.slanted, style == FontStyle::Italic);
        }
    };
    assert_engine_draws(&mut fonts);

    let broken = family(&[(400, "Absent")], &[]);
    assert!(!fonts.register_mod_family(&fixture_fonts(), UI_FONT_FAMILY, &broken));
    assert_engine_draws(&mut fonts);

    register(&mut fonts, UI_FONT_FAMILY, &family(&[(400, REGULAR)], &[]));
    for (value, style) in requests {
        let face = request(UI_FONT_FAMILY, value, style);
        assert_eq!(drawn_file(&mut fonts, face), REGULAR);
    }
}

#[test]
fn registering_a_family_again_drops_only_the_files_it_replaces() {
    let mut fonts = build_embedded_font_system();
    let engine_faces = fonts.cosmic.db().faces().count();
    let files = family(&[(400, REGULAR), (700, BOLD)], &[(400, ITALIC)]);
    register(&mut fonts, UI_FONT_FAMILY, &files);
    assert_eq!(fonts.cosmic.db().faces().count(), engine_faces + 3);
    register(&mut fonts, UI_FONT_FAMILY, &family(&[(400, BOLD)], &[]));
    assert_eq!(fonts.cosmic.db().faces().count(), engine_faces + 1);
    let face = request(UI_FONT_FAMILY, 400, FontStyle::Normal);
    assert_eq!(drawn_file(&mut fonts, face), BOLD);
}

#[test]
fn an_unregistered_family_draws_from_the_host_at_the_weight_asked_for() {
    let mut fonts = build_embedded_font_system();
    for (value, style) in [
        (400, fontdb::Style::Normal),
        (700, fontdb::Style::Normal),
        (700, fontdb::Style::Italic),
    ] {
        let bytes = fixture_bytes(REGULAR);
        install_host_face(&mut fonts, bytes, &["Host Serif"], value, style);
    }
    let capture = LogCapture::start();
    for (value, style, drawn) in [
        (400, FontStyle::Normal, "Host-400-Normal"),
        (700, FontStyle::Normal, "Host-700-Normal"),
        (700, FontStyle::Italic, "Host-700-Italic"),
    ] {
        let face = request("Host Serif", value, style);
        assert_eq!(drawn_file(&mut fonts, face), drawn);
    }
    capture.assert_nothing_above(log::Level::Info);
}

#[test]
fn a_character_the_family_lacks_falls_back_alone() {
    let mut fonts = fonts_with_host_fallbacks();
    for value in [400, 650] {
        // The engine's Inter has no Thai; the host fixture does.
        let face = request(UI_FONT_FAMILY, value, FontStyle::Normal);
        let files = shape(&mut fonts, face, "HPกHP").files;
        let from_host: Vec<bool> = files.iter().map(|file| file.starts_with("Host")).collect();
        assert_eq!(
            from_host,
            [false, false, true, false, false],
            "{value}: {files:?}"
        );
    }
}

// Regression guard: these are the widths of the static cuts the variable files
// replaced, at 32 px.
#[test]
fn weight_400_keeps_the_widths_of_the_static_engine_fonts() {
    let mut fonts = build_embedded_font_system();
    for (family, content, expected) in STATIC_CUT_WIDTHS {
        // Below the threshold for snapped text at every scale here.
        for (size, scale) in [(16.0, 1.0), (16.0, 1.5), (10.0, 3.0)] {
            let face = FaceRequest::regular(family);
            let (width, _) = measure_run(&mut fonts, content, size, face, scale);
            let expected = expected * size / 32.0;
            assert!(
                (width - expected).abs() < 0.01,
                "{family} {content:?} at {size} by {scale}: {width}, was {expected}",
            );
        }
    }
}

/// Taken at 32 px, before large text was snapped.
const STATIC_CUT_WIDTHS: [(&str, &str, f32); 4] = [
    (UI_FONT_FAMILY, "HP 100 / AMMO 9999", 328.875),
    (
        UI_FONT_FAMILY,
        "The quick brown fox jumps over 13 lazy dogs.",
        690.4844,
    ),
    (
        UI_FONT_FAMILY,
        "AVATAR ToWer \u{266a} \u{2014} \u{e9}\u{df}",
        347.39063,
    ),
    (UI_MONO_FONT_FAMILY, "iiii WWWW -> != 0O", 345.6),
];

#[test]
fn a_window_with_no_area_measures_text_at_its_logical_size() {
    let mut fonts = build_embedded_font_system();
    let face = FaceRequest::regular(UI_FONT_FAMILY);
    let mut measure = |scale| measure_run(&mut fonts, "Reactor core", 24.0, face, scale);
    assert_eq!(measure(0.0), measure(1.0));
}

#[test]
fn bold_proportional_text_is_wider_than_regular() {
    let mut fonts = build_embedded_font_system();
    let mut width = |value| {
        let face = request(UI_FONT_FAMILY, value, FontStyle::Normal);
        measure_run(&mut fonts, "Reactor core breach", 24.0, face, 1.0).0
    };
    assert!(width(700) > width(400) + 1.0);
}

// Regression: a fixture font system read the host locale, and cosmic-text's
// "no system locale" warning failed zero-warning tests in a container.
#[test]
fn embedded_font_system_holds_only_engine_faces_and_logs_nothing() {
    let capture = LogCapture::start();
    let fonts = build_embedded_font_system();
    capture.assert_nothing_above(log::Level::Info);
    assert!(fonts.family_is_registered(UI_FONT_FAMILY));
    assert!(fonts.family_is_registered(UI_MONO_FONT_FAMILY));
    assert_eq!(fonts.cosmic.db().faces().count(), 2, "no host faces");
    assert_eq!(fonts.cosmic.locale(), "en-US");
}

/// Each glyph `content` draws, in visual order: its id, where its character
/// starts in the text, and its left edge.
fn glyphs(fonts: &mut FontSystem, content: &str) -> Vec<(u16, usize, f32)> {
    let mut buffer = TextBuffer::new(fonts.cosmic_mut(), Metrics::new(32.0, 40.0));
    buffer.set_size(None, None);
    let face = FaceRequest::regular(UI_FONT_FAMILY);
    let attrs = fonts.attrs(face, content);
    buffer.set_text(content, &attrs, Shaping::Advanced, None);
    buffer.shape_until_scroll(fonts.cosmic_mut(), false);
    let run = buffer.layout_runs().next().expect("one line");
    run.glyphs
        .iter()
        .map(|glyph| (glyph.glyph_id, glyph.start, glyph.x))
        .collect()
}

/// cosmic-text caches a shaped word without its direction, so a symbol shaped in
/// one direction could draw in the other.
#[test]
fn a_symbol_two_texts_run_in_opposite_directions_draws_as_it_does_alone_whichever_shapes_first() {
    for (left_to_right, right_to_left) in [
        ("a >> b", "אב >> גד"),
        // Both hold Hebrew, and each runs `>>` the way it starts.
        ("go >> אב", "אב >> go"),
        ("a >> b", "\u{202e}a >> b"),
        // Arabic digits alone turn what stands between them.
        ("a >> b", "٣ >> ٤"),
        ("a >> b", "ب >> ت"),
        // An embedding and an isolate, with nothing else to turn the symbol.
        ("a >> b", "\u{202b}>>\u{202c}"),
        ("a >> b", "\u{2067}>>\u{2069}"),
    ] {
        let pair = [left_to_right, right_to_left];
        let alone = pair.map(|content| glyphs(&mut build_embedded_font_system(), content));
        let symbols = [0, 1].map(|text: usize| {
            let symbol = pair[text].find(">>").expect("a symbol");
            let mut ids = alone[text].clone();
            ids.retain(|(_, start, _)| (symbol..symbol + 2).contains(start));
            ids.into_iter().map(|(id, _, _)| id).collect::<Vec<_>>()
        });
        assert_ne!(symbols[0], symbols[1], "{pair:?} draw `>>` alike");

        for order in [[0, 1], [1, 0]] {
            let mut fonts = build_embedded_font_system();
            for text in order {
                let drawn = glyphs(&mut fonts, pair[text]);
                let what = format!("{:?} in {order:?}", pair[text]);
                let placed = |glyphs: &[(u16, usize, f32)]| -> Vec<(u16, usize)> {
                    glyphs.iter().map(|&(id, start, _)| (id, start)).collect()
                };
                assert_eq!(placed(&drawn), placed(&alone[text]), "{what}");
                for (drawn, alone) in drawn.iter().zip(&alone[text]) {
                    assert!((drawn.2 - alone.2).abs() < 0.01, "{what}");
                }
            }
        }
    }
}

#[test]
fn a_word_shaped_in_one_ordinary_text_is_reused_in_every_other() {
    let mut fonts = build_embedded_font_system();
    glyphs(&mut fonts, "HP >> 100");
    let face = FaceRequest::regular(UI_FONT_FAMILY);
    for (other, reuses) in [("a >> b", true), ("é >> ß", true), ("אב >> גד", false)] {
        let key = cosmic_text::ShapeRunKey {
            text: ">>".into(),
            default_attrs: cosmic_text::AttrsOwned::new(&fonts.attrs(face, other)),
            attrs_spans: Vec::new(),
        };
        let cached = fonts.cosmic.shape_run_cache.get(&key).is_some();
        assert_eq!(cached, reuses, "{other}");
    }
}
