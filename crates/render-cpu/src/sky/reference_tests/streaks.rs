// Streaks: what they light, in what colour, on which layer, and which map a play shows.
// See: context/plans/in-progress/living-sky/index.md (Acceptance, Texels)

use serde_json::{Value, json};

use super::fixtures::{CLEAR, control};
use super::sheets::{cells, onto, sheet};
use super::*;

/// A sheet no moon and no city lights, struck along `maps`: whatever shows is
/// the streak's.
fn struck(maps: Value, more: Value) -> Authored {
    let mut streak = json!({
        "bind": "streak", "control": control("strike", 0.0), "width": 0.2, "order": maps,
    });
    if let (Value::Object(streak), Value::Object(more)) = (&mut streak, more) {
        streak.extend(more);
    }
    let mut sky = sheet(json!({ "glow": streak }));
    sky.sky["moon"]["color"] = json!([0, 0, 0]);
    sky.paint("sheet_n", [32, 32], |_, _| [128, 128, 255, 255]);
    // From left to right along one row, and down one column.
    sky.paint("bolt", [32, 32], |x, y| {
        if y == 16 { painted(x * 8) } else { CLEAR }
    });
    sky.paint("other", [32, 32], |x, y| {
        if x == 20 { painted(y * 8) } else { CLEAR }
    });
    sky
}

/// The cells beside the streak's row, with how far each is from its start.
fn beside_the_bolt() -> impl Iterator<Item = (f32, Vec3)> {
    let start = Vec2::new(-155.0, 5.0);
    cells()
        .filter(|at| (at.y - 5.0).abs() > 1.0)
        .filter_map(move |at| Some((at.distance(start), onto(0.0, 0.0, at)?)))
}

#[test]
fn a_streak_lights_the_clouds_beside_it_in_its_colour_and_less_with_distance() {
    let mut looker = Looker::new(&struck(json!("bolt"), json!({ "color": [0.2, 0.4, 1] })));
    looker.controls[0] = 0.25;
    let mut lit: Vec<(f32, Vec3)> = beside_the_bolt()
        .map(|(away, way)| (away, looker.sees(way)))
        .collect();
    lit.sort_by(|a, b| a.0.total_cmp(&b.0));
    for pair in lit.windows(2) {
        let [near, far] = [pair[0].1, pair[1].1];
        assert!(far.z <= near.z + 1.0e-6, "{far} is brighter than {near}");
    }
    let [near, far] = [lit[0].1, lit[lit.len() - 1].1];
    assert!(near.z > far.z * 4.0 && far.z > 0.0, "{near} {far}");
    let hue = near / near.z;
    assert!((hue - Vec3::new(0.2, 0.4, 1.0)).length() < 1.0e-4, "{hue}");
}

#[test]
fn a_streak_with_no_colour_is_white() {
    let mut looker = Looker::new(&struck(json!("bolt"), json!({})));
    looker.controls[0] = 0.25;
    let mut whitest: f32 = 0.0;
    for way in cells().filter_map(|at| onto(0.0, 0.0, at)) {
        let seen = looker.sees(way);
        assert!((seen - Vec3::splat(seen.x)).length() < 1.0e-6, "{seen}");
        whitest = whitest.max(seen.x);
    }
    assert!(whitest > 0.9, "its own texels are whole white");
}

#[test]
fn a_streak_at_0_or_1_shows_nothing_and_lights_nothing() {
    let mut looker = Looker::new(&struck(json!("bolt"), json!({})));
    let mut dark = |control: f32| {
        looker.controls[0] = control;
        looker.sees_all().iter().all(|&seen| seen == Vec3::ZERO)
    };
    assert!(dark(0.0) && dark(1.0));
    assert!(!dark(0.001) && !dark(0.5));
}

#[test]
fn a_streak_lights_no_layer_but_its_own() {
    let mut sky = struck(json!("bolt"), json!({}));
    sky.paint("clear", [32, 32], |_, _| CLEAR);
    // The same clouds behind and before a streak whose own sheet is clear.
    let bolt = {
        let mut layer = sky.layer(0).clone();
        layer["image"] = json!("clear");
        layer
    };
    let clouds = {
        let mut layer = sky.layer(0).clone();
        layer.as_object_mut().expect("a layer").remove("glow");
        layer
    };
    let bank = json!({ "kind": "horizon", "image": "sheet" });
    let on_the_bolt = onto(0.0, 0.0, Vec2::new(-95.0, 5.0)).expect("a cell in the sky");
    for (layers, bolt) in [
        (json!([bank, clouds, bolt]), Vec3::ONE),
        (json!([bolt, clouds, bank]), Vec3::ZERO),
    ] {
        sky.sky["layers"] = layers;
        let mut looker = Looker::new(&sky);
        looker.controls[0] = 0.25;
        for (_, way) in beside_the_bolt() {
            assert_eq!(looker.sees(way), Vec3::ZERO, "along {way}");
        }
        assert!(same(looker.sees(on_the_bolt), bolt), "the streak itself");
    }
}

#[test]
fn every_pixel_of_one_cloud_texel_takes_one_light() {
    let mut sky = struck(json!("bolt"), json!({ "color": [0.7, 0.9, 1] }));
    sky.sky["moon"]["color"] = json!([0.1, 0.16, 0.17]);
    sky.sky["cityGlow"]["color"] = json!([0.62, 0.2, 0.075]);
    sky.paint("sheet_n", [32, 32], |x, y| {
        [(60 + x * 4) as u8, (190 - y * 4) as u8, 200, 255]
    });
    let mut looker = Looker::new(&sky);
    looker.controls[0] = 0.25;
    let mut tones = Vec::new();
    for middle in cells() {
        let within = [-4.9, -1.0, 2.0, 4.9];
        let seen: Vec<Vec3> = within
            .iter()
            .flat_map(|&x| within.map(|y| middle + Vec2::new(x, y)))
            .filter_map(|at| onto(0.0, 0.0, at))
            .map(|way| looker.sees(way))
            .collect();
        assert!(seen.iter().all(|&one| same(one, seen[0])), "{middle}");
        tones.extend(seen.first().map(|tone| tone.x.to_bits()));
    }
    tones.sort_unstable();
    tones.dedup();
    assert!(tones.len() > 4, "the light differs from texel to texel");
}

// Its cells, its maps and its streak's light are the sheet's own, however it
// leans: from cell to cell it looks as it does lying level.
#[test]
fn a_tilted_sheet_keeps_its_cells_its_maps_and_its_streaks_light() {
    let mut sky = struck(json!("bolt"), json!({ "color": [0.7, 0.9, 1] }));
    let hole = json!({
        "bind": "drivenBy", "control": control("clouds", 0.5), "order": "hole", "span": 200,
        "facing": 20,
    });
    sky.layer(0)["visible"] = hole;
    sky.paint("hole", [10, 10], |x, y| {
        painted(if (3..7).contains(&x) && y < 4 { 0 } else { 254 })
    });
    let mut level = Looker::new(&sky);
    level.controls[0] = 0.25;
    for (tilt, leans) in [(25.0, 0.0), (40.0, 110.0), (40.0, 290.0)] {
        sky.layer(0)["tilt"] = json!(tilt);
        sky.layer(0)["facing"] = json!(leans);
        let mut leaning = Looker::new(&sky);
        leaning.controls[0] = 0.25;
        let mut compared = 0;
        for at in cells() {
            let (Some(flat), Some(tilted)) = (onto(0.0, 0.0, at), onto(tilt, leans, at)) else {
                continue;
            };
            let [flat, tilted] = [level.sees(flat), leaning.sees(tilted)];
            assert!((flat - tilted).length() < 1.0e-5, "{at}: {flat} {tilted}");
            compared += 1;
        }
        assert!(compared > 400, "{compared} cells");
    }
}

#[test]
fn a_streak_shows_and_is_lit_from_the_map_of_the_play_it_is_on() {
    let maps = |maps: Value, plays: u32| {
        let mut looker = Looker::new(&struck(maps, json!({})));
        looker.controls[0] = 0.25;
        looker.plays = vec![plays];
        looker.sees_all()
    };
    let (one, other) = (maps(json!("bolt"), 0), maps(json!("other"), 0));
    assert!(one != other);
    for (plays, shown) in [(0, &one), (1, &other), (2, &one)] {
        let both = maps(json!(["bolt", "other"]), plays);
        assert!(both == *shown, "play {plays}");
    }
}
