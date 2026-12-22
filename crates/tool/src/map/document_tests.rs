//! The lossless parser: what it reads, the source text its nodes keep, and
//! what it refuses.
//!
//! See: context/lib/testing_guide.md

use glam::DVec3;

use super::document::{Document, SurfaceField};
use super::test_maps::{entity, map, parse, plain, worldspawn};

fn refusal(text: &str) -> (usize, String) {
    let error = Document::parse(text.to_string()).expect_err("the map is refused");
    (error.line.unwrap_or(0), error.message)
}

#[test]
fn a_trenchbroom_map_parses_into_entities_keys_and_brushes() {
    let text = map(&[
        worldspawn(&[
            plain([0.0; 3], [64.0; 3]),
            plain([64.0, 0.0, 0.0], [128.0, 64.0, 64.0]),
        ]),
        entity(1, &[("classname", "light"), ("origin", "8 8 8")], &[]),
    ]);
    let document = parse(&text);

    assert_eq!(document.entities.len(), 2);
    assert_eq!(document.brush_count(), 2);
    assert_eq!(document.entities[0].classname(), "worldspawn");
    assert_eq!(document.entities[1].property("origin"), Some("8 8 8"));
    assert_eq!(document.entities[1].property("missing"), None);

    let brush = &document.entities[0].brushes[1];
    assert_eq!(brush.faces.len(), 6);
    assert_eq!(brush.faces[0].points[0], DVec3::new(64.0, 0.0, 0.0));
    assert_eq!(brush.faces[0].surface.texture, "wall");
    let label = brush
        .label
        .as_ref()
        .expect("TrenchBroom numbers each brush");
    assert_eq!(label.number, 1);
    assert_eq!(
        (label.before.as_str(), label.after.as_str()),
        ("// brush ", "\n")
    );
}

#[test]
fn every_node_holds_whole_lines_of_the_original_text() {
    let text = map(&[worldspawn(&[plain([0.0; 3], [64.0; 3])])]);
    let document = parse(&text);
    let brush = &document.entities[0].brushes[0];

    let block = document.brush_text(brush);
    assert!(block.starts_with("{\n( 0 0 0 )"));
    assert!(block.ends_with("0 1 1\n}\n"));
    for face in &brush.faces {
        let line = face.source.text.as_deref().expect("a face as read");
        assert!(line.starts_with("( "), "{line:?}");
        assert!(line.ends_with('\n'));
        assert_eq!(line.matches('\n').count(), 1);
    }
}

#[test]
fn crlf_indentation_blank_lines_and_comments_stay_with_their_nodes() {
    let text = "// made by hand\r\n\r\n{\r\n\"classname\" \"worldspawn\"\r\n\
                \t// a note\r\n\t{\r\n\
                \t\t( 0 0 0 ) ( 0 1 0 ) ( 0 0 1 ) wall 0 0 0 1 1\r\n\
                \r\n\
                \t\t// between faces\r\n\
                \t\t( 0 0 0 ) ( 0 0 1 ) ( 1 0 0 ) wall 0 0 0 1 1\r\n\
                \t}\r\n}\r\n";
    let document = parse(text);
    let brush = &document.entities[0].brushes[0];

    assert!(
        brush.label.is_none(),
        "a hand comment is not a brush number"
    );
    assert_eq!(brush.faces.len(), 2);
    assert_eq!(
        brush.faces[0].source.text.as_deref(),
        Some("\t\t( 0 0 0 ) ( 0 1 0 ) ( 0 0 1 ) wall 0 0 0 1 1\r\n")
    );
    assert_eq!(brush.faces[1].source.lead, "\r\n\t\t// between faces\r\n");
    assert_eq!(brush.lead, "\t// a note\r\n");
    let block = document.brush_text(brush);
    assert_eq!(&block[..5], "\t{\r\n\t");
    assert!(block.ends_with("\t}\r\n"));
    assert_eq!(document.entities[0].lead, "// made by hand\r\n\r\n");
    assert_eq!(document.newline, "\r\n");
    assert_eq!(document.source(), text);
    assert_eq!(document.print(), text);
}

#[test]
fn a_brush_comment_counts_only_directly_above_the_brace() {
    let text = "{\n\"classname\" \"worldspawn\"\n// brush 0\n\n{\n}\n// brush 7\n{\n}\n// brush x\n{\n}\n}\n";
    let document = parse(text);
    let labels: Vec<Option<usize>> = document.entities[0]
        .brushes
        .iter()
        .map(|brush| brush.label.as_ref().map(|label| label.number))
        .collect();
    assert_eq!(labels, [None, Some(7), None]);
}

#[test]
fn a_label_written_with_leading_zeros_prints_back_as_read() {
    let text = "// entity 000\n{\n\"classname\" \"worldspawn\"\n// brush 007\n{\n}\n}\n";
    let document = parse(text);
    let entity = &document.entities[0];
    assert_eq!(entity.label.as_ref().map(|label| label.number), Some(0));
    let label = entity.brushes[0].label.as_ref().expect("a brush number");
    assert_eq!(label.number, 7);
    assert_eq!(label.before, "// brush 00");
    assert_eq!(document.print(), text);
}

#[test]
fn new_text_takes_the_line_ending_most_lines_take() {
    let lf = map(&[worldspawn(&[plain([0.0; 3], [64.0; 3])])]);
    assert_eq!(parse(&lf).newline, "\n");
    assert_eq!(parse(&lf.replace('\n', "\r\n")).newline, "\r\n");
    // One CRLF line among LF lines does not decide.
    let stray = lf.replacen('\n', "\r\n", 1);
    assert_eq!(parse(&stray).newline, "\n");
    // A tie goes to the first line's ending.
    assert_eq!(parse("{\r\n}\n").newline, "\r\n");
    assert_eq!(parse("{\n}\r\n").newline, "\n");
}

#[test]
fn both_projection_dialects_and_trailing_fields_parse() {
    let text = "{\n\"classname\" \"worldspawn\"\n{\n\
                ( 0 0 0 ) ( 0 1 0 ) ( 0 0 1 ) \"two words/wall\" [ 0 -1 0 8 ] [ 0 0 -1 0 ] 0 1 1\n\
                ( 0 0 0 ) ( 0 0 1 ) ( 1 0 0 ) wall 16 -0 0.0 1 1e0 0 128 lava\n\
                }\n}\n";
    let document = parse(text);
    let faces = &document.entities[0].brushes[0].faces;

    assert_eq!(faces[0].surface.texture, "two words/wall");
    assert_eq!(faces[0].surface.fields.len(), 15);
    assert_eq!(
        faces[0].surface.fields[0],
        SurfaceField::Word("[".to_string())
    );
    assert_eq!(faces[0].surface.fields[4], SurfaceField::Number(8.0));

    let standard = &faces[1].surface.fields;
    assert_eq!(standard.len(), 8);
    assert_eq!(standard[6], SurfaceField::Number(128.0));
    assert_eq!(standard[7], SurfaceField::Word("lava".to_string()));
}

#[test]
fn surfaces_compare_numbers_by_value_and_names_exactly() {
    let surface = |line: &str| {
        let text = format!("{{\n\"classname\" \"worldspawn\"\n{{\n{line}\n}}\n}}\n");
        parse(&text).entities[0].brushes[0].faces[0].surface.clone()
    };
    let points = "( 0 0 0 ) ( 0 1 0 ) ( 0 0 1 )";
    let plain = surface(&format!("{points} wall [ 0 -1 0 0 ] [ 0 0 -1 0 ] 0 1 1"));

    assert_eq!(
        plain,
        surface(&format!(
            "{points} \"wall\" [ -0 -1.0 0 0.00 ] [ 0 0 -1 0 ] 0 1 1e0"
        )),
    );
    assert_ne!(
        plain,
        surface(&format!("{points} Wall [ 0 -1 0 0 ] [ 0 0 -1 0 ] 0 1 1"))
    );
    assert_ne!(
        plain,
        surface(&format!("{points} wall [ 0 -1 0 16 ] [ 0 0 -1 0 ] 0 1 1"))
    );
    assert_ne!(
        plain,
        surface(&format!(
            "{points} wall [ 0 -1 0 0 ] [ 0 0 -1 0 ] 0 1 1 0 0 0"
        ))
    );
}

#[test]
fn a_value_may_span_lines() {
    let text = "{\n\"classname\" \"worldspawn\"\n\"message\" \"first\nsecond\"\n\"after\" \"1\"\n{\n}\n}\n";
    let document = parse(text);
    assert_eq!(
        document.entities[0].property("message"),
        Some("first\nsecond")
    );
    assert_eq!(document.entities[0].property("after"), Some("1"));
    assert_eq!(
        document.brush_text(&document.entities[0].brushes[0]),
        "{\n}\n"
    );
    assert_eq!(document.print(), text);
}

#[test]
fn what_the_tool_does_not_understand_is_refused_with_its_line() {
    let (line, message) =
        refusal("{\n\"classname\" \"worldspawn\"\n\"message\" \"say \\\"hi\\\"\"\n}\n");
    assert_eq!(line, 3);
    assert!(message.contains("escaped quotes"), "{message}");

    let (line, message) = refusal("{\n\"classname\" \"worldspawn\"\n{\npatchDef2\n{\n}\n}\n}\n");
    assert_eq!(line, 4);
    assert!(message.contains("Quake 3"), "{message}");

    let (line, message) = refusal("{\n{\n( 0 0 0 ) ( 0 1 0 ) ( 0 0 x ) wall 0 0 0 1 1\n}\n}\n");
    assert_eq!(line, 3);
    assert!(message.contains("`x` is not a number"), "{message}");

    let (line, message) = refusal("{\n{\n( 0 0 0 ) ( 0 1 0 ) ( 0 0 1 ) wall 0 0 0 1\n}\n}\n");
    assert_eq!(line, 3);
    assert!(message.contains("before its scales"), "{message}");

    let (line, _) = refusal("worldspawn\n");
    assert_eq!(line, 1);
    let (line, _) = refusal("{\n}\n}\n");
    assert_eq!(line, 3);
    let (_, message) = refusal("{\n\"classname\" \"worldspawn\"\n");
    assert!(message.contains("ends inside an entity"), "{message}");
}

#[test]
fn a_file_with_no_entity_is_not_a_map() {
    for text in ["", "\n\n", "// Game: Generic\n// Format: Valve\n"] {
        let (line, message) = refusal(text);
        assert_eq!(line, 0, "the fault is the whole file's");
        assert!(message.contains("no entity"), "{message}");
    }
}

#[test]
fn bare_carriage_return_line_endings_are_named() {
    let (line, message) = refusal("// Game: Generic\r{\r\"classname\" \"worldspawn\"\r}\r");
    assert_eq!(line, 0);
    assert!(message.contains("bare carriage returns"), "{message}");
}

#[test]
fn a_byte_order_mark_is_named() {
    let (line, message) = refusal("\u{feff}{\n\"classname\" \"worldspawn\"\n}\n");
    assert_eq!(line, 1);
    assert!(message.contains("byte-order mark"), "{message}");
}

#[test]
fn a_key_repeated_in_one_entity_is_refused_with_its_line() {
    let (line, message) =
        refusal("{\n\"classname\" \"worldspawn\"\n\"wad\" \"a\"\n\"wad\" \"b\"\n}\n");
    assert_eq!(line, 4);
    assert!(message.contains("\"wad\" appears twice"), "{message}");

    // The same key in two entities is ordinary.
    parse("{\n\"classname\" \"worldspawn\"\n}\n{\n\"classname\" \"light\"\n}\n");
}

/// Every `.map` under `root`, recursively, editor autosaves aside.
pub(crate) fn maps_under(root: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut maps = Vec::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(directory) = pending.pop() {
        for entry in std::fs::read_dir(&directory).expect("a fixture folder reads") {
            let path = entry.expect("a directory entry").path();
            if path.is_dir() {
                if path.file_name().is_some_and(|name| name != "autosave") {
                    pending.push(path);
                }
            } else if path.extension().is_some_and(|extension| extension == "map") {
                maps.push(path);
            }
        }
    }
    maps.sort();
    maps
}

#[test]
fn tree_round_trips_every_dev_map_and_fixture_byte_identical() {
    let crate_root = std::path::PathBuf::from(
        std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR"),
    );
    let dev = maps_under(&crate_root.join("../../content/dev/maps"));
    let fixtures = maps_under(&crate_root.join("tests/fixtures"));
    assert!(dev.len() > 50, "found only {} dev maps", dev.len());
    assert!(!fixtures.is_empty(), "found no tool fixture maps");
    for path in dev.iter().chain(&fixtures) {
        let text = std::fs::read_to_string(path).expect("a map reads");
        let document = Document::parse(text.clone())
            .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
        assert!(
            document.print() == text,
            "{} does not print back byte-identical",
            path.display()
        );
    }
}

/// The edit path is the tree: no module splices the file's bytes by range.
#[test]
fn no_byte_range_splice_path_remains_in_the_map_tool() {
    let map = std::path::PathBuf::from(
        std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR"),
    )
    .join("src/map");
    let forbidden = ["edit::apply", "Edit::delete", "Edit::insert", "number_span"];
    let mut pending = vec![map.clone()];
    let mut offenders = Vec::new();
    while let Some(directory) = pending.pop() {
        for entry in std::fs::read_dir(&directory).expect("the source folder reads") {
            let path = entry.expect("a directory entry").path();
            if path.is_dir() {
                pending.push(path);
                continue;
            }
            if path.extension().is_none_or(|extension| extension != "rs")
                || path
                    .file_name()
                    .is_some_and(|name| name == "document_tests.rs")
            {
                continue;
            }
            let text = std::fs::read_to_string(&path).expect("a source file reads");
            for needle in forbidden {
                if text.contains(needle) {
                    let relative: Vec<String> = path
                        .strip_prefix(&map)
                        .expect("under src/map")
                        .components()
                        .map(|part| part.as_os_str().to_string_lossy().into_owned())
                        .collect();
                    offenders.push(format!("{}: {needle}", relative.join("/")));
                }
            }
        }
    }
    offenders.sort();
    assert!(
        offenders.is_empty(),
        "byte-range splicing remains: {offenders:?}"
    );
}
