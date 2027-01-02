//! `face set` by a multiple of 90: axes that hold no float noise, so a face
//! so turned is equal to its like and merges with it.
//!
//! See: context/lib/testing_guide.md

use glam::DVec3;

use super::super::tests::Bench;
use crate::map::document::Brush;
use crate::map::edit::uv::{Alignment, parallel::set_rotation};
use crate::map::merge_brushes::merge;
use crate::map::test_maps::{cuboid, map, parse, worldspawn};

const BOX: &str = "brush[0,0,0..64,64,64]";

fn one_box() -> String {
    map(&[worldspawn(&[cuboid([0.0; 3], [64.0; 3], ["wall"; 6])])])
}

fn face_set(bench: &Bench, words: &[&str]) {
    let output = bench.run_face("set", words);
    assert_eq!(output.code, 0, "{words:?}: {output:?}");
}

fn axes(brush: &Brush) -> Vec<[DVec3; 2]> {
    let faces = brush.faces.iter();
    faces
        .map(|face| Alignment::read(&face.surface).expect("an alignment"))
        .map(|alignment| alignment.axes.expect("Valve axes"))
        .collect()
}

fn first_axes(text: &str) -> Vec<[DVec3; 2]> {
    axes(&parse(text).entities[0].brushes[0])
}

// Regression: the turn left axes such as 4.371139006309477e-08, and
// `merge-brushes` took a surface so turned for another.
#[test]
fn a_rotation_by_quarters_writes_whole_axes() {
    for typed in [
        "rotation=90",
        "rotation=180",
        "rotation=270",
        "rotation+=90",
        "rotation+=-90",
        "rotation+=180",
    ] {
        let bench = Bench::new(&one_box());
        face_set(&bench, &[BOX, typed]);
        let text = bench.text();
        for axis in first_axes(&text)
            .iter()
            .flatten()
            .flat_map(|a| a.to_array())
        {
            assert!([0.0, 1.0, -1.0].contains(&axis), "{typed}: {text}");
        }
        let lines = text.lines().filter(|line| line.starts_with("( "));
        for line in lines {
            let words: Vec<&str> = line.split('[').skip(1).collect();
            assert!(!words.join(" ").contains("-0 "), "{typed}: {line}");
        }
    }
    let bench = Bench::new(&one_box());
    (0..4).for_each(|_| face_set(&bench, &[BOX, "rotation+=90"]));
    assert_eq!(first_axes(&bench.text()), first_axes(&one_box()));
}

/// The same turn as TrenchBroom's, less its noise: on slopes, and on axes
/// that are not square to each other.
#[test]
fn an_exact_quarter_lies_where_trenchbrooms_does() {
    let slope = DVec3::new(0.6, 0.0, 0.8);
    for pair in [
        [DVec3::X, DVec3::NEG_Y],
        [slope, DVec3::NEG_Y],
        [DVec3::Y, DVec3::new(0.0, 0.5, -1.0)],
        [DVec3::new(2.0, 0.0, 0.0), DVec3::new(0.5, 1.0, 0.0)],
    ] {
        for (old, new) in [
            (0.0, 90.0),
            (0.0, 180.0),
            (30.5, 120.5),
            (270.0, 0.0),
            (90.0, 0.0),
        ] {
            let exact = set_rotation(pair, old, new);
            // Off a multiple of 90 by more than noise, so by its arithmetic.
            let near = set_rotation(pair, old, new + 0.001);
            for (exact, near) in exact.iter().zip(near) {
                assert!(
                    exact.abs_diff_eq(near, 1e-4),
                    "{pair:?} {old} {new}: {exact} {near}"
                );
            }
        }
    }
}

#[test]
fn a_face_turned_by_quarters_merges_with_its_like() {
    let two = map(&[worldspawn(&[
        cuboid([0.0; 3], [64.0; 3], ["wall"; 6]),
        cuboid([64.0, 0.0, 0.0], [128.0, 64.0, 64.0], ["wall"; 6]),
    ])]);
    let bench = Bench::new(&two);
    (0..4).for_each(|_| face_set(&bench, &[BOX, "rotation+=90"]));
    let merged = merge(&parse(&bench.text()), false).expect("merges");
    assert_eq!(merged.report.brushes_after, 1, "{}", merged.text);
}
