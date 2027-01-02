//! The transaction: operations compose, the result is checked before any
//! write, and the save refuses a file that changed or cannot be written.
//!
//! See: context/lib/testing_guide.md

use glam::DVec3;

use super::{Post, Transaction};
use crate::map::document::Document;
use crate::map::fgd::Definitions;
use crate::map::merge_brushes::linked::Motion;
use crate::map::style;
use crate::map::test_maps::{entity, map, parse, plain, worldspawn};

const LIGHTS: &str = "// entity 0\n{\n\"classname\" \"worldspawn\"\n}\n\
                      // entity 1\n{\n\"classname\" \"light\"\n\"origin\" \"0 0 64\"\n\"light\" \"200\"\n}\n";

#[test]
fn transaction_key_set_then_move_writes_both() {
    let before = parse(LIGHTS);
    let light = before.entities[1].id;
    let mut run = Transaction::new(&before);
    run.set_key(light, "light", "300").expect("set");
    let shift = Motion::shift(DVec3::new(0.0, 128.0, 0.0));
    run.carry_origin(light, &shift, &Definitions::of(None))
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
        before: before.into(),
        number,
        after: "\n".into(),
    };
    let mut kept = label("// brush 00", 7);
    super::renumbered(&mut kept, 7);
    assert_eq!(&*kept.before, "// brush 00");
    let mut moved = label("// brush 00", 9);
    super::renumbered(&mut moved, 10);
    assert_eq!((&*moved.before, moved.number), ("// brush ", 10));
}

#[test]
fn a_move_whose_result_overflows_refuses_and_changes_nothing() {
    let text = "// entity 0\n{\n\"classname\" \"worldspawn\"\n}\n\
                // entity 1\n{\n\"classname\" \"light\"\n\"origin\" \"1.7e308 0 0\"\n}\n\
                // entity 2\n{\n\"classname\" \"func_group\"\n\"_tb_type\" \"_tb_group\"\n\
                \"_tb_name\" \"lamps\"\n\"_tb_id\" \"1\"\n}\n";
    let before = parse(text);
    let (light, group) = (before.entities[1].id, before.entities[2].id);
    let far = DVec3::new(1e308, 0.0, 0.0);
    let mut run = Transaction::new(&before);
    let error = run
        .carry_origin(light, &Motion::shift(far), &Definitions::of(None))
        .expect_err("an origin past f64 refuses");
    assert!(error.contains("largest number"), "{error}");
    assert_eq!(
        run.entity(light).unwrap().property("origin"),
        Some("1.7e308 0 0")
    );
    // One far move of a group fits; a second would write `inf`.
    run.transform_group(group, &Motion::shift(far))
        .expect("1e308 is a number");
    let error = run
        .transform_group(group, &Motion::shift(far))
        .expect_err("a transformation past f64 refuses");
    assert!(error.contains("largest number"), "{error}");
    let done = run.finish().expect("the run checks");
    assert!(!done.text.contains("inf"), "{}", done.text);

    // A brush's texture coordinates are `f32`: they overflow first.
    let before = parse(&map(&[worldspawn(&[plain([0.0; 3], [64.0; 3])])]));
    let brush = before.entities[0].brushes[0].id;
    let mut run = Transaction::new(&before);
    let error = run
        .transform_brush(brush, &Motion::shift(DVec3::new(1e39, 0.0, 0.0)), |_| {
            [64, 64]
        })
        .expect_err("an offset past f32 refuses");
    assert!(error.contains("largest number"), "{error}");
    let done = run.finish().expect("the run checks");
    assert_eq!(done.text, before.print());
}

#[test]
fn a_typed_vector_refuses_an_empty_part_and_takes_runs_of_spaces() {
    use super::ops::typed_vector;
    let want = DVec3::new(1.0, 2.0, 3.0);
    for text in ["1,2,3", "1 2 3", "1  2\t3", "1, 2, 3", " 1,2,3 "] {
        assert_eq!(typed_vector(text), Ok(want), "{text:?}");
    }
    for text in ["1,,2,3", "1,2,3,", ",1,2,3", "1, ,2,3"] {
        let error = typed_vector(text).expect_err(text);
        assert!(error.contains("empty part"), "{text:?}: {error}");
    }
    let error = typed_vector("1,2").expect_err("two parts");
    assert!(error.contains("is not a vector"), "{error}");
}

#[test]
fn removing_an_entity_drops_what_the_run_required_of_its_brushes() {
    // A malformed note that owns a brush: `move <note> … --resolve <note>`
    // moves the brush, then removes the note with it.
    let before = parse(&map(&[
        worldspawn(&[]),
        entity(
            1,
            &[("classname", "map_note"), ("label", "fix")],
            &[plain([0.0; 3], [64.0; 3])],
        ),
    ]));
    let note = before.entities[1].id;
    let brush = before.entities[1].brushes[0].id;
    let mut run = Transaction::new(&before);
    run.transform_brush(brush, &Motion::shift(DVec3::new(0.0, 0.0, 8.0)), |_| {
        [64, 64]
    })
    .expect("move");
    run.remove_entity(note).expect("remove");
    let done = run.finish().expect("the run checks");
    assert_eq!(done.doc.entities.len(), 1);
    assert!(!done.text.contains("map_note"), "{}", done.text);
}

/// A reshaped brush whose printed line reads back as the same doubles but
/// another exact plane fails the exact compare; a split whose pieces lose
/// volume fails the volume check. Neither writes.
#[test]
fn transaction_refuses_an_inexact_reshape_and_a_cut_that_loses_volume() {
    use crate::map::exact::{Solid, faces};

    let before = parse(&map(&[worldspawn(&[plain([0.0; 3], [64.0; 3])])]));
    let brush = &before.entities[0].brushes[0];
    let solid = Solid::of_brush(brush).expect("a box");
    let mut run = Transaction::new(&before);
    let mut faces_now = brush.faces.clone();
    for face in &mut faces_now {
        face.source.text = None;
    }
    run.reshape_brush(brush.id, faces_now, solid.clone())
        .expect("reshaped");
    // `64.00000000000000001` reads as the double 64, but not as 64.
    run.corrupt =
        Some(|text| *text = text.replacen("( 64 64 64 )", "( 64 64 64.00000000000000001 )", 1));
    let error = run.finish().err().expect("an inexact line is caught");
    assert!(
        error.contains("internal error") && error.contains("Shape"),
        "{error}"
    );

    let mut run = Transaction::new(&before);
    let half = solid
        .split(&crate::map::exact::Plane::axial(
            0,
            &crate::map::exact::Q::from_integer(32.into()),
        ))
        .0
        .expect("a half");
    let lines = faces(&half, &[], |_, _| brush.faces[0].surface.clone()).expect("lines");
    let ids = run
        .split_brush(brush.id, vec![(lines, half)])
        .expect("split");
    run.require_volume(ids, solid.volume.clone());
    let error = run.finish().err().expect("a lost half is caught");
    assert!(
        error.contains("internal error") && error.contains("Volume"),
        "{error}"
    );
}
