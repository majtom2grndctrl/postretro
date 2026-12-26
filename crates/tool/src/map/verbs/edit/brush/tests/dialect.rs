//! The format the first brush in a map takes.
//!
//! See: context/lib/testing_guide.md

use super::{brush, ok, standard};
use crate::map::dialect::Dialect;
use crate::map::test_maps::{entity, parse, plain, worldspawn};
use crate::map::verbs::edit::tests::Bench;

/// The dialect of the one brush `brush box` makes in a map of `header` and
/// a worldspawn holding `keys`, or the refusal.
fn first_brush(header: &str, keys: &[(&str, &str)]) -> Result<Dialect, String> {
    let mut held = vec![("classname", "worldspawn")];
    held.extend_from_slice(keys);
    let text = format!("{header}{}", entity(0, &held, &[]));
    let bench = Bench::new(&text);
    let output = brush(&bench, "box", &["0,0,0..64,64,64", "--texture", "rock"]);
    if output.code != 0 {
        assert_eq!((output.code, bench.text()), (1, text), "{output:?}");
        return Err(output.stderr);
    }
    let document = parse(&bench.text());
    let axes: Vec<bool> = document.entities[0].brushes[0]
        .faces
        .iter()
        .map(|face| face.surface.states_axes())
        .collect();
    assert_eq!(axes.len(), 6);
    match axes.iter().filter(|&&states| states).count() {
        6 => Ok(Dialect::Valve),
        0 => Ok(Dialect::Standard),
        _ => panic!("one brush of two formats: {}", bench.text()),
    }
}

#[test]
fn first_brush_takes_the_header_then_mapversion_then_valve() {
    const V220: (&str, &str) = ("mapversion", "220");
    for (header, keys, expected) in [
        (
            "// Game: Postretro\n// Format: Valve\n",
            vec![],
            Dialect::Valve,
        ),
        (
            "// Game: Postretro\n// Format: Standard\n",
            vec![],
            Dialect::Standard,
        ),
        // The header wins over the key, wherever the comment lines hold it.
        ("// Format: Standard\n", vec![V220], Dialect::Standard),
        (
            "// by hand\r\n\r\n// Game: Postretro\r\n// Format: Standard\r\n// more\r\n",
            vec![V220],
            Dialect::Standard,
        ),
        ("", vec![V220], Dialect::Valve),
        ("// Game: Postretro\n", vec![], Dialect::Valve),
        ("", vec![], Dialect::Valve),
    ] {
        assert_eq!(first_brush(header, &keys), Ok(expected), "{header:?}");
    }

    // Faces outvote the header.
    let mixed = format!(
        "// Game: Postretro\n// Format: Valve\n{}",
        worldspawn(&[
            standard([512.0; 3], [576.0; 3]),
            standard([640.0; 3], [704.0; 3]),
            plain([768.0; 3], [832.0; 3]),
        ])
    );
    let bench = Bench::new(&mixed);
    ok(&brush(
        &bench,
        "box",
        &["0,0,0..64,64,64", "--texture", "rock"],
    ));
    let document = parse(&bench.text());
    assert!(
        document.entities[0].brushes[3]
            .faces
            .iter()
            .all(|face| !face.surface.states_axes())
    );
}

#[test]
fn first_brush_refuses_a_stated_format_it_does_not_write() {
    for name in ["Quake3 (Valve)", "valve"] {
        let refused = first_brush(&format!("// Format: {name}\n"), &[]).expect_err(name);
        for says in [format!("format `{name}`"), "`// Format: Valve`".to_string()] {
            assert!(refused.contains(&says), "{refused}");
        }
    }

    // The way out the refusal names leaves a map that takes the brush.
    let refused = first_brush("", &[("mapversion", "100")]).expect_err("version 100");
    assert!(
        refused.contains("mapversion is `100`")
            && refused.contains("postretro map unset <map> worldspawn mapversion"),
        "{refused}"
    );
    let bench = Bench::new(&entity(
        0,
        &[("classname", "worldspawn"), ("mapversion", "100")],
        &[],
    ));
    ok(&bench.run("unset", &["worldspawn", "mapversion"]));
    ok(&brush(
        &bench,
        "box",
        &["0,0,0..64,64,64", "--texture", "rock"],
    ));
}
