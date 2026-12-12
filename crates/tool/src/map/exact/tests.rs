use num_bigint::BigInt;

use super::{Q, Solid, Unsound, decimal, printed};
use crate::map::document::Document;
use crate::map::test_maps::{HEADER, cuboid};

fn q(numerator: i64, denominator: i64) -> Q {
    Q::new(BigInt::from(numerator), BigInt::from(denominator))
}

/// The first brush of a map holding `faces` as worldspawn's only brush.
fn brush(faces: &str) -> crate::map::document::Brush {
    let text = format!("{HEADER}{{\n\"classname\" \"worldspawn\"\n{{\n{faces}}}\n}}\n");
    let document = Document::parse(text).expect("the map parses");
    document.entities[0].brushes[0].clone()
}

#[test]
fn decimal_reads_the_digits_written_and_refuses_exponents_where_typed() {
    assert_eq!(decimal("37.9995", false), Some(q(379_995, 10_000)));
    assert_eq!(decimal("-.5", false), Some(q(-1, 2)));
    assert_eq!(decimal("1e-05", true), Some(q(1, 100_000)));
    assert_eq!(decimal("1e-05", false), None);
    // A double would read this as 100; the decimal does not.
    assert_ne!(decimal("100.00000000000000001", false), Some(q(100, 1)));
    for bad in ["", "-", ".", "inf", "nan", "1.2.3", "0x10"] {
        assert_eq!(decimal(bad, true), None, "{bad}");
    }
}

#[test]
fn printed_states_a_value_only_when_the_written_number_reads_back_as_it() {
    assert_eq!(printed(&q(75, 2)).as_deref(), Some("37.5"));
    assert_eq!(printed(&q(-1, 1)).as_deref(), Some("-1"));
    assert_eq!(printed(&q(1, 100_000)).as_deref(), Some("1e-05"));
    // 33.33…: no terminating decimal.
    assert_eq!(printed(&q(100, 3)), None);
    // A decimal with more digits than a double keeps.
    let long = decimal("100.00000000000000001", false).expect("a decimal");
    assert_eq!(printed(&long), None);
}

#[test]
fn exact_reading_finds_a_boxs_volume_and_every_face() {
    let solid = Solid::of_brush(&brush(&cuboid(
        [0.0, 0.0, 0.0],
        [512.0, 16.0, 192.0],
        ["wall"; 6],
    )))
    .expect("a box is sound");
    assert_eq!(solid.volume, q(512 * 16 * 192, 1));
    assert_eq!(solid.vertices().len(), 8);
    assert!(solid.faces.iter().all(|face| face.len() == 4));
}

#[test]
fn exact_reading_keeps_decimal_coordinates_exact() {
    // A wedge whose sloped face rises 48 over 128, at a decimal offset.
    let faces = "\
( 0.1 0 16 ) ( 1.1 0 16 ) ( 0.1 1 16 ) floor 0 0 0 1 1
( 128.1 0 16 ) ( 128.1 0 17 ) ( 128.1 1 16 ) wall 0 0 0 1 1
( 0.1 0 16 ) ( 0.1 0 17 ) ( 1.1 0 16 ) wall 0 0 0 1 1
( 0.1 64 16 ) ( 1.1 64 16 ) ( 0.1 64 17 ) wall 0 0 0 1 1
( 0.1 0 16 ) ( 0.1 64 16 ) ( 128.1 0 64 ) slope 0 0 0 1 1
";
    let solid = Solid::of_brush(&brush(faces)).expect("a wedge is sound");
    // Half of 128 × 64 × 48.
    assert_eq!(solid.volume, q(128 * 64 * 48 / 2, 1));
    assert!(solid.vertices().iter().any(|vertex| vertex.0[0] == q(1281, 10)));
}

#[test]
fn exact_reading_names_why_a_brush_is_not_a_closed_solid() {
    let box_faces = cuboid([0.0; 3], [64.0; 3], ["wall"; 6]);
    let mut lines: Vec<&str> = box_faces.lines().collect();

    // Without its top the box is open.
    let open: String = lines
        .iter()
        .enumerate()
        .filter(|&(index, _)| index != 3)
        .map(|(_, line)| format!("{line}\n"))
        .collect();
    assert_eq!(Solid::of_brush(&brush(&open)).err(), Some(Unsound::Open));

    // A second line on the top's plane.
    let top = lines[3];
    lines.push(top);
    let repeated: String = lines.iter().map(|line| format!("{line}\n")).collect();
    assert_eq!(
        Solid::of_brush(&brush(&repeated)).err(),
        Some(Unsound::Repeated { face: 6, first: 3 })
    );

    // A plane above the top touches nothing.
    lines.pop();
    let above = "( 0 0 80 ) ( 0 1 80 ) ( 1 0 80 ) wall 0 0 0 1 1";
    lines.push(above);
    let redundant: String = lines.iter().map(|line| format!("{line}\n")).collect();
    assert_eq!(
        Solid::of_brush(&brush(&redundant)).err(),
        Some(Unsound::NoFace { face: 6 })
    );
}
