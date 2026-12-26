// Overhead sheets: where they and their order maps lie, how they drift, tilt and stop.
// See: context/plans/in-progress/living-sky/index.md (Acceptance, Texels)

use serde_json::{Value, json};

use super::super::super::place::Sheet;
use super::fixtures::{control, driven};
use super::*;

/// Metres up, and metres a texel. The images are 32 texels a side, so the point
/// overhead is where four cells meet.
const HEIGHT: f32 = 100.0;
const TEXEL: f32 = 10.0;
const SIDE: u32 = 32;

/// One white sheet over a black world, with `more` in its script.
pub(super) fn sheet(more: Value) -> Authored {
    let mut sky = fixtures::skyline();
    for colour in ["zenith", "horizon"] {
        sky.sky[colour] = json!([0, 0, 0]);
    }
    sky.sky["cityGlow"]["color"] = json!([0, 0, 0]);
    let layer = sky.layer(0);
    *layer = json!({ "kind": "overhead", "image": "sheet", "height": HEIGHT, "texel": TEXEL });
    let Value::Object(more) = more else {
        panic!("a sheet's fields");
    };
    for (field, value) in more {
        layer[field] = value;
    }
    sky.paint("sheet", [SIDE; 2], |_, _| [255; 4]);
    sky
}

/// The middles of a sheet's cells near its pivot, in metres right and down it.
pub(super) fn cells() -> impl Iterator<Item = Vec2> {
    let steps = || (-20..20).map(|step| (step as f32 + 0.5) * TEXEL);
    steps().flat_map(move |x| steps().map(move |y| Vec2::new(x, y)))
}

/// The way from the anchor to a place on the sheet, if it is up in the sky and
/// too square-on to fade.
pub(super) fn onto(tilt: f32, facing: f32, at: Vec2) -> Option<Vec3> {
    let sheet = Sheet::new(HEIGHT, tilt, facing);
    let way = (sheet.pivot + sheet.right * at.x + sheet.down * at.y).normalize();
    (way.y > 0.01 && way.dot(sheet.normal) > 0.31).then_some(way)
}

fn shows(looker: &Looker, way: Vec3) -> bool {
    looker.sees(way) != Vec3::ZERO
}

/// Texels painted first on `map`, hidden half way through a control's travel.
fn hidden_by(map: &str, more: Value) -> Value {
    let mut helper = driven(control("clouds", 0.5), "cut", Some(map));
    if let (Value::Object(helper), Value::Object(more)) = (&mut helper, more) {
        helper.extend(more);
    }
    helper
}

#[test]
fn a_map_lies_centred_overhead_turned_by_its_facing_and_texels_beyond_it_go_last() {
    // Four texels of 40 m: the top row goes first, the rest last.
    for (tilt, leans) in [(0.0, 0.0), (35.0, 160.0)] {
        for facing in [0.0, 90.0, 180.0, 270.0, 30.0, 211.0] {
            let place = json!({ "span": 160, "facing": facing });
            let mut sky = sheet(json!({
                "tilt": tilt, "facing": leans, "visible": hidden_by("first", place),
            }));
            sky.paint("first", [4, 4], |_, y| {
                painted(if y == 0 { 0 } else { 254 })
            });
            let mut looker = Looker::new(&sky);
            // On the sheet, a bearing's plan: right is +X and down is +Z.
            let plan = |way: Vec3| Vec2::new(way.x, way.z);
            let (top, right) = (plan(bearing(facing)), plan(right_of(facing)));
            let mut hidden = 0;
            for at in cells() {
                let Some(way) = onto(tilt, leans, at) else {
                    continue;
                };
                let (along, aside) = (at.dot(top), at.dot(right).abs());
                // A cell's middle on a map texel's own edge may fall either way.
                if (along - 40.0).abs().min((along - 80.0).abs()) < 0.01
                    || (aside - 80.0).abs() < 0.01
                {
                    continue;
                }
                let first = (40.0..80.0).contains(&along) && aside < 80.0;
                assert_eq!(shows(&looker, way), !first, "{at}, turned {facing}");
                hidden += u32::from(first);
            }
            assert!(hidden > 20, "{hidden} texels go first");
            looker.controls[0] = 0.0;
            for way in cells().filter_map(|at| onto(tilt, leans, at)) {
                assert!(!shows(&looker, way), "beyond the map they go, last");
            }
        }
    }
}

#[test]
fn an_overhead_map_stays_in_the_sky_while_its_clouds_drift() {
    let mut sky = sheet(json!({ "speed": 7, "visible": hidden_by("patch", json!({})) }));
    sky.paint("patch", [8, 8], |x, y| {
        if x < 3 && y > 4 {
            painted(0)
        } else {
            painted(254)
        }
    });
    sky.paint("sheet", [SIDE; 2], |x, _| {
        [255, 255, if x < 16 { 255 } else { 90 }, 255]
    });
    let mut looker = Looker::new(&sky);
    let ways: Vec<Vec3> = cells().filter_map(|at| onto(0.0, 0.0, at)).collect();
    let look =
        |looker: &Looker| -> Vec<Vec3> { ways.iter().map(|&way| looker.sees(way)).collect() };
    let hidden = |seen: &[Vec3]| -> Vec<bool> { seen.iter().map(|c| *c == Vec3::ZERO).collect() };
    let before = look(&looker);
    assert!(hidden(&before).contains(&true) && hidden(&before).contains(&false));
    for seconds in [3.0, 11.0, 19.5] {
        let after = look(looker.at(seconds));
        assert_ne!(after, before, "the clouds moved");
        assert_eq!(hidden(&after), hidden(&before), "and the hole did not");
    }
}

#[test]
fn a_horizon_map_moves_with_its_image() {
    let mut sky = fixtures::skyline();
    sky.sky["wind"] = json!(-90);
    let fall = sky.layer(0)["visible"].clone();
    // One texel of 32 over half a turn, each second.
    let speed = 100.0 * std::f32::consts::PI / 32.0;
    *sky.layer(0) = json!({
        "kind": "horizon", "image": "bank", "distance": 100, "arc": 180, "speed": speed,
        "visible": fall,
    });
    sky.paint("bank", [32, 16], |_, _| [255; 4]);
    let mut looker = Looker::new(&sky);
    looker.controls[0] = 0.0;
    for (seconds, first) in [(0.0, 8), (3.5, 11), (9.5, 17)] {
        looker.at(seconds);
        for column in 0..32 {
            let way = look((15.5 - column as f32) * 180.0 / 32.0, 0.5);
            let gone = same(looker.sees(way), looker.backdrop(way));
            assert_eq!(
                gone,
                (first..first + 8).contains(&column),
                "{column} at {seconds}"
            );
        }
    }
}

#[test]
fn cells_stand_still_and_the_pattern_steps_beneath_them_a_whole_cell_at_a_time() {
    let mut sky = sheet(json!({ "speed": 5 }));
    // Straight down the image.
    sky.sky["wind"] = json!(180);
    sky.paint("sheet", [SIDE; 2], |x, y| {
        [
            255,
            (x * 7) as u8,
            (y * 7) as u8,
            if (x + y) % 5 == 0 { 0 } else { 255 },
        ]
    });
    let mut looker = Looker::new(&sky);
    let still = looker.sees_all();
    assert!(looker.at(1.0).sees_all() == still, "half a cell on");
    assert!(looker.at(1.9).sees_all() == still);
    assert!(looker.at(2.1).sees_all() != still, "a whole one");
    let before = Looker::new(&sky);
    for at in cells() {
        let [Some(from), Some(to)] = [at, at + Vec2::Y * TEXEL].map(|at| onto(0.0, 0.0, at)) else {
            continue;
        };
        assert_eq!(before.sees(from), looker.sees(to), "{at}");
    }
}

#[test]
fn a_tilt_of_zero_draws_as_none_whatever_its_facing() {
    let seen = |facing: f32, tilted: bool| {
        let mut sky = fixtures::every_rule(facing);
        let deck = sky.layer(1).as_object_mut().expect("a layer");
        if tilted {
            deck.insert("tilt".to_owned(), json!(0));
        } else {
            deck.remove("tilt");
            deck.remove("facing");
        }
        Looker::new(&sky).sees_all()
    };
    let none = seen(0.0, false);
    for facing in [0.0, 77.0, 230.0] {
        assert!(seen(facing, true) == none, "facing {facing}");
    }
}

#[test]
fn a_tilted_sheet_meets_the_horizon_it_faces_and_leaves_the_other_side_clear() {
    for facing in (0..360).step_by(30).map(|facing| facing as f32) {
        let looker = Looker::new(&sheet(json!({ "tilt": 30, "facing": facing })));
        let shows = |turned: f32, up: f32| shows(&looker, look(facing + turned, up));
        for turned in [-60.0, 0.0, 60.0] {
            assert!(shows(turned, 0.01), "down to the horizon at {facing}");
        }
        for turned in (0..360).step_by(20).map(|turned| turned as f32) {
            assert!(
                !shows(turned, -0.01),
                "nothing below the horizon at {facing}"
            );
        }
        // The high side is clear under 30 degrees: a rise of 0.577.
        assert!(!shows(180.0, 0.55), "clear below the sheet at {facing}");
        assert!(shows(180.0, 0.9), "and there above it at {facing}");
    }
}

#[test]
fn an_overhead_sheet_comes_no_nearer_than_half_its_distance() {
    for tilt in [0.0, 30.0] {
        let mut sky = fixtures::every_rule(0.0);
        sky.keep_only(1);
        sky.layer(0)["tilt"] = json!(tilt);
        let mut looker = Looker::new(&sky);
        let sheet = Sheet::new(400.0, tilt, 0.0);
        let anchor = looker.eye;
        let mut from = |share: f32| {
            looker.eye = anchor + sheet.normal * (sheet.distance * share);
            looker.sees_all()
        };
        let halfway = from(0.5);
        assert!(from(0.3) != halfway, "it still comes nearer");
        for (seen, halfway) in from(3.0).into_iter().zip(halfway) {
            assert!((seen - halfway).length() < 1.0e-3);
        }
    }
}
