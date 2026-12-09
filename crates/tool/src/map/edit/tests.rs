//! The transaction: operations compose, the result is checked before any
//! write, and the save refuses a file that changed or cannot be written.
//!
//! See: context/lib/testing_guide.md

use glam::DVec3;

use super::{Post, Transaction};
use crate::map::document::Document;
use crate::map::style;
use crate::map::test_maps::parse;

const LIGHTS: &str = "// entity 0\n{\n\"classname\" \"worldspawn\"\n}\n\
                      // entity 1\n{\n\"classname\" \"light\"\n\"origin\" \"0 0 64\"\n\"light\" \"200\"\n}\n";

#[test]
fn transaction_key_set_then_move_writes_both() {
    let before = parse(LIGHTS);
    let light = before.entities[1].id;
    let mut run = Transaction::new(&before);
    run.set_key(light, "light", "300").expect("set");
    run.translate_origin(light, DVec3::new(0.0, 128.0, 0.0))
        .expect("move");
    // The second operation sees the first's result.
    assert_eq!(run.entity(light).unwrap().property("light"), Some("300"));
    let done = run.finish().expect("the run checks");
    assert_eq!(
        done.text,
        "// entity 0\n{\n\"classname\" \"worldspawn\"\n}\n\
         // entity 1\n{\n\"classname\" \"light\"\n\"origin\" \"0 128 64\"\n\"light\" \"300\"\n}\n"
    );
}

#[test]
fn transaction_refuses_when_reparse_differs() {
    let before = parse(LIGHTS);
    let light = before.entities[1].id;
    let mut run = Transaction::new(&before);
    run.set_key(light, "light", "300").expect("set");
    run.corrupt = Some(|text| *text = text.replace("\"300\"", "\"301\""));
    let error = run.finish().err().expect("a wrong print is caught");
    assert!(error.contains("unplanned keys"), "{error}");
    assert!(error.contains("nothing written"), "{error}");
}

#[test]
fn transaction_refuses_when_postcondition_breaks() {
    let before = parse(LIGHTS);
    let light = before.entities[1].id;
    let mut run = Transaction::new(&before);
    run.set_key(light, "light", "300").expect("set");
    run.require(Post::Key {
        entity: light,
        key: "light".to_string(),
        value: Some("200".to_string()),
    });
    let error = run
        .finish()
        .err()
        .expect("a broken postcondition is caught");
    assert!(error.contains("postcondition"), "{error}");
}

#[test]
fn transaction_removal_replaces_earlier_requirements_on_the_node() {
    let before = parse(LIGHTS);
    let light = before.entities[1].id;
    let mut run = Transaction::new(&before);
    run.set_key(light, "light", "300").expect("set");
    run.remove_entity(light).expect("remove");
    // The key's requirement went with the light; it is no contradiction.
    let done = run.finish().expect("the run checks");
    assert!(!done.text.contains("\"light\""), "{}", done.text);
    assert_eq!(done.doc.entities.len(), 1);
}

#[test]
fn removing_and_adding_entities_renumber_an_exact_entity_sequence_only() {
    let before = parse(LIGHTS);
    let mut run = Transaction::new(&before);
    run.doc.remove_entity(0);
    let done = run.finish().expect("the run checks");
    assert!(
        done.text
            .starts_with("// entity 0\n{\n\"classname\" \"light\""),
        "{}",
        done.text
    );

    let hand = LIGHTS.replace("// entity 1", "// entity 7");
    let before = Document::parse(hand.clone()).expect("parses");
    let mut run = Transaction::new(&before);
    run.doc.remove_entity(0);
    let done = run.finish().expect("the run checks");
    assert!(done.text.starts_with("// entity 7\n"), "{}", done.text);
}

#[test]
fn a_new_key_goes_before_the_keys_trenchbroom_writes_from_its_tree() {
    let text = "{\n\"classname\" \"worldspawn\"\n}\n{\n\"classname\" \"light\"\n\
                \"origin\" \"0 0 0\"\n\"_tb_group\" \"4\"\n}\n";
    let before = parse(text);
    let light = before.entities[1].id;
    let mut run = Transaction::new(&before);
    run.set_key(light, "light", "300").expect("set");
    let done = run.finish().expect("the run checks");
    assert!(
        done.text
            .ends_with("\"origin\" \"0 0 0\"\n\"light\" \"300\"\n\"_tb_group\" \"4\"\n}\n"),
        "{}",
        done.text
    );
}

#[test]
fn key_values_stream_as_trenchbroom_writes_them() {
    for (value, text) in [
        (0.0, "0"),
        (-0.0, "-0"),
        (128.0, "128"),
        (1234.5678, "1234.57"),
        (0.5, "0.5"),
        (1e6, "1e+06"),
        (0.00001, "1e-05"),
        (-37.25, "-37.25"),
    ] {
        assert_eq!(style::stream_number(value), text, "{value}");
    }
    assert_eq!(
        style::origin_value(DVec3::new(0.0004, 63.9995, -8.0)),
        "0 64 -8"
    );
}

#[test]
fn a_renumbered_label_drops_its_leading_zeros_and_a_kept_one_keeps_them() {
    use crate::map::document::Label;
    let label = |before: &str, number| Label {
        before: before.to_string(),
        number,
        after: "\n".to_string(),
    };
    let mut kept = label("// brush 00", 7);
    super::renumbered(&mut kept, 7);
    assert_eq!(kept.before, "// brush 00");
    let mut moved = label("// brush 00", 9);
    super::renumbered(&mut moved, 10);
    assert_eq!((moved.before.as_str(), moved.number), ("// brush ", 10));
}
