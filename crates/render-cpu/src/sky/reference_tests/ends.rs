// How a drifting horizon layer thins out toward its ends, and which layers never do.
// See: context/lib/resource_management.md §4.9

use serde_json::{Value, json};

use super::*;

const WIDTH: u32 = 64;
/// The columns the thinning reaches at each end: a tenth of the width.
const THINNED: usize = 7;

/// Half a ring of solid black under a wind straight across it.
fn bank(more: Value) -> Authored {
    let mut sky = fixtures::skyline();
    sky.sky["wind"] = json!(-90);
    let mut layer = json!({
        "kind": "horizon", "image": "bank", "distance": 100, "arc": 180, "speed": 5,
    });
    let extra = more.as_object().expect("fields").clone();
    layer.as_object_mut().expect("a layer").extend(extra);
    *sky.layer(0) = layer;
    sky.paint("bank", [WIDTH, 16], |_, _| [0, 0, 0, 255]);
    sky
}

fn way(column: usize) -> Vec3 {
    let turn = 180.0 / WIDTH as f32;
    look((WIDTH as f32 * 0.5 - column as f32 - 0.5) * turn, 0.3)
}

/// How much each column hides of the backdrop.
fn hidden(looker: &Looker) -> Vec<f32> {
    (0..WIDTH as usize)
        .map(|column| 1.0 - looker.sees(way(column)).x / looker.backdrop(way(column)).x)
        .collect()
}

#[test]
fn a_drifting_bank_thins_to_nothing_at_both_ends() {
    let hides = hidden(&Looker::new(&bank(json!({}))));
    let last = WIDTH as usize - 1;
    assert!(hides[0] < 0.05, "no edge is left: {}", hides[0]);
    for column in 0..THINNED {
        assert!(hides[column] < hides[column + 1] + 1.0e-6, "{column}");
        assert!((hides[column] - hides[last - column]).abs() < 1.0e-5);
    }
    assert!(hides[THINNED - 2] < 1.0);
    for (column, hides) in hides
        .iter()
        .enumerate()
        .skip(THINNED)
        .take(last - 2 * THINNED)
    {
        assert!((hides - 1.0).abs() < 1.0e-6, "{column}: {hides}");
    }
}

#[test]
fn the_thinning_stays_put_while_the_bank_drifts_through_it() {
    let mut looker = Looker::new(&bank(json!({})));
    let before = hidden(&looker);
    for seconds in [0.7, 13.0, 41.3] {
        for (now, before) in hidden(looker.at(seconds)).iter().zip(&before) {
            assert!((now - before).abs() < 1.0e-5, "after {seconds} s");
        }
    }
}

// Art that stands still is drawn to its own ends, and a ring has none.
#[test]
fn a_layer_that_never_drifts_keeps_its_ends() {
    for still in [
        json!({ "speed": 0 }),
        // The wind blows straight along this facing.
        json!({ "facing": 90 }),
        json!({ "speed": 0, "arc": 360 }),
    ] {
        let mut sky = bank(still.clone());
        let facing = still["facing"].as_f64().unwrap_or(0.0) as f32;
        let turn = still["arc"].as_f64().unwrap_or(180.0) as f32 / WIDTH as f32;
        sky.sky["zenith"] = json!([1, 1, 1]);
        let looker = Looker::new(&sky);
        for column in [0, 1, 30, 62, 63] {
            let way = look(
                facing + (WIDTH as f32 * 0.5 - column as f32 - 0.5) * turn,
                0.1,
            );
            assert!(same(looker.sees(way), Vec3::ZERO), "{still}: {column}");
        }
    }
}

// Else a bank would change shape as its wind picks up.
#[test]
fn a_bank_a_control_can_move_is_thinned_while_it_stands() {
    let moving = hidden(&Looker::new(&bank(json!({}))));
    for (from, to) in [(0, 5), (5, 0)] {
        let power = fixtures::control("power", 1.0);
        let speed = json!({ "bind": "drivenNumber", "control": power, "from": from, "to": to });
        let mut looker = Looker::new(&bank(json!({ "speed": speed })));
        for value in [0.0, 1.0] {
            looker.controls[0] = value;
            assert_eq!(hidden(&looker), moving, "{from} to {to}, at {value}");
        }
    }
}

#[test]
fn a_banks_glow_thins_with_it() {
    let mut sky = bank(json!({}));
    sky.paint("bank_e", [WIDTH, 16], |_, _| [255; 4]);
    let looker = Looker::new(&sky);
    let glow = |column: usize| {
        let hides = hidden(&Looker::new(&bank(json!({}))))[column];
        (looker.sees(way(column)) - looker.backdrop(way(column)) * (1.0 - hides)).x
    };
    assert!((glow(30) - 1.0).abs() < 1.0e-4, "{}", glow(30));
    assert!(glow(0) < 0.05, "{}", glow(0));
    assert!(glow(2) > glow(0) && glow(2) < glow(4));
}

// The skip map calls every tile of this bank solid, its thinned ends too.
#[test]
fn skipping_leaves_what_shows_through_the_ends() {
    let mut looker = Looker::new(&fixtures::drifting_ends());
    for seconds in [0.0, 3.3] {
        looker.at(seconds).skipping = true;
        let skipped = looker.sees_all();
        looker.skipping = false;
        assert!(skipped == looker.sees_all(), "after {seconds} s");
    }
}

#[test]
fn a_dither_frays_the_ends_of_solid_paint() {
    let mut sky = bank(json!({ "dither": "rows" }));
    sky.paint("rows", [1, 2], |_, y| painted(if y == 0 { 0 } else { 254 }));
    let looker = Looker::new(&sky);
    // Two rows of cells, one that goes first and one that goes last.
    let texel = 180.0_f32.to_radians() / WIDTH as f32;
    let hides = |column: usize, row: f32| {
        let level = way(column) * Vec3::new(1.0, 0.0, 1.0);
        let way = (level.normalize() + Vec3::Y * (row * texel)).normalize();
        1.0 - looker.sees(way).x / looker.backdrop(way).x
    };
    assert!((hides(3, 4.5) - hides(3, 5.5)).abs() > 0.3);
    assert!((hides(30, 4.5) - 1.0).abs() < 1.0e-6 && (hides(30, 5.5) - 1.0).abs() < 1.0e-6);
}
