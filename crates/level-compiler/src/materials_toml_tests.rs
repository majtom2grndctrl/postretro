use super::*;
use log::Level;
use postretro_level_format::emissive::EMISSIVE_VALUE_CEILING;
use postretro_test_log_capture::LogCapture;

const PATH: &str = "mod/materials.toml";

fn parse(text: &str) -> MaterialsToml {
    MaterialsToml::parse(PathBuf::from(PATH), text)
}

fn emissive(parsed: &MaterialsToml, name: &str) -> Option<f32> {
    parsed
        .entry(&normalize_map_texture_name(name))
        .and_then(|entry| entry.emissive)
}

#[test]
fn texture_tables_set_emissive_silently() {
    let capture = LogCapture::start();
    let parsed = parse(
        "# Glow strengths\n\
         \"inline/sign\" = { emissive = 0 }\n\
         [\"neon/glow_panel\"]\n\
         emissive = 4.0\n\
         \n\
         [\"signs/bar\"]\n\
         emissive = 2\n",
    );
    assert_eq!(emissive(&parsed, "neon/glow_panel"), Some(4.0));
    assert_eq!(
        emissive(&parsed, "signs/bar"),
        Some(2.0),
        "an integer is a number"
    );
    assert_eq!(emissive(&parsed, "inline/sign"), Some(0.0), "0 is valid");
    assert_eq!(parsed.entry("signs/bar").unwrap().line, 6);
    capture.assert_nothing_above(Level::Info);
}

#[test]
fn an_absent_file_is_silent_and_holds_no_entry() {
    let capture = LogCapture::start();
    let root = tempfile::tempdir().unwrap();
    let parsed = MaterialsToml::load(root.path());
    assert!(parsed.entry("signs/bar").is_none());
    assert_eq!(parsed.path(), root.path().join(MATERIALS_TOML));
    capture.assert_nothing_above(Level::Info);
}

#[test]
fn load_reads_the_file_under_the_content_root() {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(
        root.path().join(MATERIALS_TOML),
        "[\"signs/bar\"]\nemissive = 3\n",
    )
    .unwrap();
    assert_eq!(
        emissive(&MaterialsToml::load(root.path()), "signs/bar"),
        Some(3.0)
    );
}

// Pin P53: a syntax error leaves every texture at its default.
#[test]
fn a_syntax_error_warns_naming_file_and_line_and_drops_every_entry() {
    let capture = LogCapture::start();
    let parsed = parse("[\"signs/bar\"]\nemissive = 4\n\n[\"broken\"\nemissive = 2\n");
    assert!(parsed.entry("signs/bar").is_none(), "no entry survives");
    capture.assert_logged_once(Level::Warn, "mod/materials.toml:4: syntax error:");
    capture.assert_logged_once(
        Level::Warn,
        "every texture takes its default emissive strength",
    );
}

#[test]
fn an_unreadable_file_warns_that_classes_and_rules_fall_back_too() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join(MATERIALS_TOML);
    let fallbacks = |capture: &LogCapture| {
        for lost in [
            "emissive strength",
            "class from its alpha",
            "shots and sight",
        ] {
            capture.assert_logged_once(Level::Warn, lost);
        }
    };

    let capture = LogCapture::start();
    parse("[\"broken\"\n");
    fallbacks(&capture);
    drop(capture);

    std::fs::write(&path, [0xFF]).unwrap();
    let capture = LogCapture::start();
    MaterialsToml::load(root.path());
    fallbacks(&capture);
    drop(capture);

    // A folder of that name exists and cannot be read as a file.
    std::fs::remove_file(&path).unwrap();
    std::fs::create_dir(&path).unwrap();
    let capture = LogCapture::start();
    MaterialsToml::load(root.path());
    fallbacks(&capture);
}

// Pin P54: byte-identical headers are a TOML syntax error.
#[test]
fn a_repeated_identical_header_is_a_syntax_error() {
    let capture = LogCapture::start();
    let parsed = parse("[\"signs/bar\"]\nemissive = 4\n[\"signs/bar\"]\nemissive = 2\n");
    assert!(parsed.entry("signs/bar").is_none());
    capture.assert_logged_once(Level::Warn, "mod/materials.toml:3: syntax error:");
}

#[test]
fn an_unknown_key_warns_naming_file_and_line_while_the_tables_emissive_applies() {
    let capture = LogCapture::start();
    let parsed = parse("[\"signs/bar\"]\nglow = 9\nemissive = 4\n");
    assert_eq!(emissive(&parsed, "signs/bar"), Some(4.0));
    capture.assert_logged_once(
        Level::Warn,
        "mod/materials.toml:2: unknown key 'glow' in [\"signs/bar\"]; ignored",
    );
}

#[test]
fn a_non_number_value_warns_naming_file_and_line_and_reads_the_default() {
    let capture = LogCapture::start();
    let parsed = parse("[\"signs/bar\"]\n\nemissive = \"bright\"\n");
    assert!(parsed.entry("signs/bar").is_some());
    assert_eq!(
        emissive(&parsed, "signs/bar"),
        None,
        "the texture's default"
    );
    capture.assert_logged_once(
        Level::Warn,
        "mod/materials.toml:3: [\"signs/bar\"] emissive must be a number, found a string",
    );
}

#[test]
fn a_top_level_value_that_is_not_a_table_warns_and_is_ignored() {
    let capture = LogCapture::start();
    let parsed = parse("emissive = 4\n[\"signs/bar\"]\nemissive = 2\n");
    assert_eq!(emissive(&parsed, "signs/bar"), Some(2.0));
    capture.assert_logged_once(
        Level::Warn,
        "mod/materials.toml:1: top-level key 'emissive' is not a texture table; ignored",
    );
}

#[test]
fn bad_values_are_fixed_and_each_warns_by_key_name() {
    let capture = LogCapture::start();
    let parsed = parse(
        "[\"t/a\"]\nemissive = -2\n\
         [\"t/b\"]\nemissive = nan\n\
         [\"t/c\"]\nemissive = inf\n\
         [\"t/d\"]\nemissive = 1000\n\
         [\"t/e\"]\nemissive = 64\n\
         [\"t/f\"]\nemissive = -0.0\n",
    );
    assert_eq!(emissive(&parsed, "t/a"), Some(0.0), "negative reads 0");
    assert_eq!(
        emissive(&parsed, "t/b"),
        None,
        "non-finite reads the default"
    );
    assert_eq!(
        emissive(&parsed, "t/c"),
        None,
        "non-finite reads the default"
    );
    assert_eq!(
        emissive(&parsed, "t/d"),
        Some(EMISSIVE_VALUE_CEILING),
        "past the ceiling reads the ceiling"
    );
    assert_eq!(
        emissive(&parsed, "t/e"),
        Some(64.0),
        "the ceiling itself is valid"
    );
    assert_eq!(
        emissive(&parsed, "t/f").map(f32::to_bits),
        Some(0.0f32.to_bits()),
        "-0 stores as 0"
    );
    capture.assert_logged_once(
        Level::Warn,
        "mod/materials.toml:2: [\"t/a\"] emissive -2 is negative; reading 0",
    );
    capture.assert_logged_once(
        Level::Warn,
        "mod/materials.toml:4: [\"t/b\"] emissive NaN is not finite",
    );
    capture.assert_logged_once(
        Level::Warn,
        "mod/materials.toml:6: [\"t/c\"] emissive inf is not finite",
    );
    capture.assert_logged_once(
        Level::Warn,
        "mod/materials.toml:8: [\"t/d\"] emissive 1000 is above the ceiling 64; reading 64",
    );
    capture.assert_not_logged(Level::Warn, "[\"t/e\"]");
    capture.assert_not_logged(Level::Warn, "[\"t/f\"]");
}

#[test]
fn out_of_range_numbers_read_by_sign_and_inf_keyword_stays_non_finite() {
    let capture = LogCapture::start();
    let parsed = parse(
        "[\"t/a\"]\nemissive = 99999999999999999999\n\
         [\"t/b\"]\nemissive = -99999999999999999999\n\
         [\"t/c\"]\nemissive = 1e400\n\
         [\"t/d\"]\nemissive = -1e400\n\
         [\"t/e\"]\nemissive = -inf\n",
    );
    assert_eq!(emissive(&parsed, "t/a"), Some(EMISSIVE_VALUE_CEILING));
    assert_eq!(emissive(&parsed, "t/b"), Some(0.0));
    assert_eq!(emissive(&parsed, "t/c"), Some(EMISSIVE_VALUE_CEILING));
    assert_eq!(emissive(&parsed, "t/d"), Some(0.0));
    assert_eq!(emissive(&parsed, "t/e"), None);
    capture.assert_logged_once(
        Level::Warn,
        "mod/materials.toml:2: [\"t/a\"] emissive 99999999999999999999 is above the ceiling 64; \
         reading 64",
    );
    capture.assert_logged_once(
        Level::Warn,
        "mod/materials.toml:4: [\"t/b\"] emissive -99999999999999999999 is negative; reading 0",
    );
    capture.assert_logged_once(
        Level::Warn,
        "mod/materials.toml:6: [\"t/c\"] emissive 1e400 is above the ceiling 64; reading 64",
    );
    capture.assert_logged_once(
        Level::Warn,
        "mod/materials.toml:8: [\"t/d\"] emissive -1e400 is negative; reading 0",
    );
    capture.assert_logged_once(
        Level::Warn,
        "mod/materials.toml:10: [\"t/e\"] emissive -inf is not finite",
    );
    capture.assert_not_logged(Level::Warn, "NaN");
}

#[test]
fn a_non_utf8_file_warns_naming_file_and_line() {
    let root = tempfile::tempdir().unwrap();
    // UTF-16 with a BOM: the first byte is not UTF-8.
    std::fs::write(root.path().join(MATERIALS_TOML), [0xFF, 0xFE, b'[', 0]).unwrap();
    let capture = LogCapture::start();
    let parsed = MaterialsToml::load(root.path());
    assert!(parsed.entry("signs/bar").is_none());
    capture.assert_logged_once(Level::Warn, &format!("{MATERIALS_TOML}:1: cannot read"));
    drop(capture);

    // A bad byte on a later line names that line.
    std::fs::write(
        root.path().join(MATERIALS_TOML),
        b"[\"a\"]\nemissive = 1\n# \xFF\n",
    )
    .unwrap();
    let capture = LogCapture::start();
    MaterialsToml::load(root.path());
    capture.assert_logged_once(Level::Warn, &format!("{MATERIALS_TOML}:3: cannot read"));
}

// Pin P54: two keys that normalize alike warn once, naming both lines; the
// later wins.
#[test]
fn keys_that_normalize_alike_warn_once_naming_both_lines_and_the_later_wins() {
    let capture = LogCapture::start();
    let parsed = parse(
        "[\"signs/bar\"]\nemissive = 4\n\
         [\"Signs/Bar\"]\nemissive = 2\n",
    );
    assert_eq!(emissive(&parsed, "signs/bar"), Some(2.0));
    capture.assert_logged_once(
        Level::Warn,
        "mod/materials.toml: [\"signs/bar\"] (line 1) and [\"Signs/Bar\"] (line 3) name the same \
         texture 'signs/bar'; the later, line 3, wins",
    );

    // Lexical key order is not file order: the later line still wins.
    let capture_root = parse(
        "[\"textures/signs/bar\"]\nemissive = 3\n\
         [\"signs/bar\"]\nemissive = 5\n",
    );
    assert_eq!(emissive(&capture_root, "textures/signs/bar"), Some(5.0));
    capture.assert_logged_once(
        Level::Warn,
        "[\"textures/signs/bar\"] (line 1) and [\"signs/bar\"] (line 3) name the same texture",
    );
}

// A map names a texture `collection/name`; a key with no collection once its
// `textures/` is stripped matches no face. It warns once, naming file and line,
// and holds no entry, so no later warning blames the texture.
#[test]
fn a_bare_key_warns_naming_file_and_line_and_holds_no_entry() {
    let capture = LogCapture::start();
    let parsed = parse(
        "[\"signs/bar\"]\nemissive = 4\n\
         [\"bar\"]\nemissive = 2\n\
         [\"textures/Glow\"]\nemissive = \"bright\"\n",
    );
    assert_eq!(emissive(&parsed, "signs/bar"), Some(4.0));
    assert!(parsed.entry("bar").is_none());
    assert!(parsed.entry("glow").is_none());
    capture.assert_logged_once(
        Level::Warn,
        "mod/materials.toml:3: [\"bar\"] is a bare name, and bare names match no texture; \
         ignored. Name it collection/name, as TrenchBroom shows it",
    );
    capture.assert_logged_once(
        Level::Warn,
        "mod/materials.toml:5: [\"textures/Glow\"] is a bare name",
    );
    capture.assert_not_logged(Level::Warn, "must be a number");
    capture.assert_not_logged(Level::Warn, "signs/bar");
}

/// `name`'s surface, shots and sight, without the lines that set them.
fn surface_keys(
    parsed: &MaterialsToml,
    name: &str,
) -> (
    Option<AuthoredSurface>,
    Option<SurfaceRule>,
    Option<SurfaceRule>,
) {
    let entry = parsed.entry(name).expect("the table holds an entry");
    (
        entry.surface,
        entry.shots.map(|authored| authored.rule),
        entry.sight.map(|authored| authored.rule),
    )
}

#[test]
fn surface_shots_and_sight_parse_silently_beside_emissive() {
    let capture = LogCapture::start();
    let parsed = parse(
        "[\"windows/frosted\"]\n\
         surface = \"translucent\"\n\
         sight = \"stop\"\n\
         emissive = 2\n\
         [\"trim/edge\"]\n\
         surface = \"opaque\"\n\
         [\"grates/plate\"]\n\
         shots = \"pass\"\n",
    );
    assert_eq!(
        surface_keys(&parsed, "windows/frosted"),
        (
            Some(AuthoredSurface::Translucent),
            None,
            Some(SurfaceRule::Stop)
        )
    );
    assert_eq!(emissive(&parsed, "windows/frosted"), Some(2.0));
    assert_eq!(
        parsed.entry("windows/frosted").unwrap().sight.unwrap().line,
        3
    );
    assert_eq!(
        surface_keys(&parsed, "trim/edge"),
        (Some(AuthoredSurface::Opaque), None, None)
    );
    assert_eq!(
        surface_keys(&parsed, "grates/plate"),
        (None, Some(SurfaceRule::Pass), None)
    );
    capture.assert_nothing_above(Level::Info);
}

#[test]
fn a_surface_key_outside_its_two_values_warns_with_its_line_and_reads_as_absent() {
    let capture = LogCapture::start();
    let parsed = parse(
        "[\"t/a\"]\nsurface = \"cutout\"\nshots = \"Pass\"\nsight = true\n\
         [\"t/b\"]\nsurface = 1\nsight = \"stop\"\n",
    );
    assert_eq!(surface_keys(&parsed, "t/a"), (None, None, None));
    assert_eq!(
        surface_keys(&parsed, "t/b"),
        (None, None, Some(SurfaceRule::Stop)),
        "a bad key leaves the good one beside it"
    );
    for warning in [
        "mod/materials.toml:2: [\"t/a\"] surface must be \"opaque\" or \"translucent\", found \
         \"cutout\"; the key is ignored. Alpha holes in the diffuse make a cutout; no key does",
        "mod/materials.toml:3: [\"t/a\"] shots must be \"pass\" or \"stop\", found \"Pass\"; the \
         key is ignored",
        "mod/materials.toml:4: [\"t/a\"] sight must be \"pass\" or \"stop\", found a boolean; the \
         key is ignored",
        "mod/materials.toml:6: [\"t/b\"] surface must be \"opaque\" or \"translucent\", found a \
         number; the key is ignored",
    ] {
        capture.assert_logged_once(Level::Warn, warning);
    }
    let warnings = capture.records().len();
    assert_eq!(warnings, 4, "one warning per bad value");
}

#[test]
fn a_sky_key_names_a_sky_and_a_bad_one_warns_with_its_line() {
    let capture = LogCapture::start();
    let longest = "a".repeat(64);
    let parsed = parse(&format!(
        "[\"sky/roof\"]\nemissive = 2\nsky = \"rooftop_01.night:a-b\"\n\
         [\"sky/long\"]\nsky = \"{longest}\"\n"
    ));
    let roof = parsed.entry("sky/roof").unwrap().sky.as_ref().unwrap();
    assert_eq!((roof.name.as_str(), roof.line), ("rooftop_01.night:a-b", 3));
    assert_eq!(emissive(&parsed, "sky/roof"), Some(2.0));
    let long = parsed.entry("sky/long").unwrap().sky.as_ref().unwrap();
    assert_eq!(long.name, longest);
    capture.assert_nothing_above(Level::Info);

    let parsed = parse(&format!(
        "[\"t/a\"]\nsky = \"two words\"\n[\"t/b\"]\nsky = \"\"\n\
         [\"t/c\"]\nsky = \"{longest}a\"\n[\"t/d\"]\nsky = true\n"
    ));
    for (table, line) in [("t/a", 2), ("t/b", 4), ("t/c", 6), ("t/d", 8)] {
        assert!(parsed.entry(table).unwrap().sky.is_none(), "{table}");
        capture.assert_logged_once(
            Level::Warn,
            &format!("mod/materials.toml:{line}: [\"{table}\"] sky must be a sky's name"),
        );
    }
    assert_eq!(capture.records().len(), 4, "one warning per bad value");
}
