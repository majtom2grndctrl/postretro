use super::*;
use postretro_level_format::sky::{DrivenNumber, SkyLayer};

#[test]
fn bearings_turn_counter_clockwise_from_minus_z() {
    for (degrees, [x, z]) in [(0.0, [0.0, -1.0]), (90.0, [-1.0, 0.0]), (180.0, [0.0, 1.0])] {
        let [bx, by, bz] = bearing(degrees);
        assert!((bx - x).abs() < 1e-6 && by == 0.0 && (bz - z).abs() < 1e-6);
    }
}

/// The wind's own direction along the viewer's right hand, all round.
#[test]
fn a_horizon_layer_scrolls_with_the_wind_across_its_centre() {
    for facing in (0..360).step_by(15).map(|degrees| degrees as f32) {
        for wind in [0.0, 37.0, 90.0, 343.0] {
            let toward = bearing(wind);
            let right = {
                let [x, _, z] = bearing(facing);
                [-z, x]
            };
            let expected = toward[0] * right[0] + toward[2] * right[1];
            assert!(
                (across(wind, facing) - expected).abs() < 1e-6,
                "{wind} {facing}"
            );
        }
        assert_eq!(horizon_scroll(5.0, facing, facing, 90.0), 0.0);
        assert_eq!(horizon_scroll(5.0, facing + 180.0, facing, 90.0), 0.0);
        assert!((horizon_scroll(5.0, facing - 90.0, facing, 180.0) - 5.0).abs() < 1e-5);
        assert!((horizon_scroll(5.0, facing + 90.0, facing, 180.0) + 5.0).abs() < 1e-5);
        assert_eq!(horizon_scroll(5.0, facing - 90.0, facing, 180.5), 0.0);
    }
}

fn sky_of(kinds: &[SkyLayerKind]) -> SkyRecord {
    let layer = |&kind: &SkyLayerKind| SkyLayer {
        kind,
        speed: DrivenNumber::fixed(0.0),
        emissive: 0.0,
        colour: 0,
        normal: None,
        glow_image: None,
        dither: None,
        glow: Vec::new(),
        visible: Vec::new(),
        skip: Vec::new(),
    };
    SkyRecord {
        name: "s".to_owned(),
        anchor: [1000.0, 0.0, 0.0],
        zenith: [0.0; 3],
        horizon: [0.0; 3],
        wind: 0.0,
        moon_angles: [0.0; 3],
        moon_colour: [0.0; 3],
        city_glow: [0.0; 3],
        city_glow_strength: DrivenNumber::fixed(1.0),
        layers: kinds.iter().map(layer).collect(),
    }
}

#[test]
fn faces_past_half_a_layers_distance_from_the_anchor_warn_for_that_layer_alone() {
    let city = |distance| SkyLayerKind::Horizon {
        distance,
        arc: 360.0,
        facing: 0.0,
    };
    let deck = |tilt| SkyLayerKind::Overhead {
        height: 100.0,
        texel: 1.0,
        tilt,
        facing: 0.0,
    };
    let sky = sky_of(&[
        city(Some(100.0)),
        city(Some(104.0)),
        city(None),
        deck(0.0),
        deck(60.0),
    ]);
    let labels = ["near", "far", "painted", "deck", "front"].map(str::to_owned);
    let warned = |corner: [f32; 3]| {
        let corners = [
            [1000.0, 1.0, 1.0],
            [1000.0 + corner[0], corner[1], corner[2]],
        ];
        reach_warnings(&sky, &labels, &corners)
            .into_iter()
            .map(|warning| warning.layer.unwrap())
            .collect::<Vec<_>>()
    };
    assert_eq!(warned([49.0, 0.0, 0.0]), [""; 0]);
    assert_eq!(warned([51.0, 0.0, 0.0]), ["near"]);
    assert_eq!(warned([0.0, 51.0, 0.0]), ["near", "deck", "front"]);
    // The leaning sheet comes down toward -Z, 50 m off and stopping at 25.
    assert_eq!(warned([0.0, 0.0, -30.0]), ["front"]);
    assert_eq!(warned([0.0, 0.0, 30.0]), [""; 0]);
}

// Decimal bearings half a turn apart are not so exactly, once stored.
#[test]
fn a_wind_straight_along_a_decimal_facing_still_crosses_nothing() {
    for (wind, facing) in [(180.1, 0.1), (22.6, 202.6), (227.3, 47.3), (359.9, 179.9)] {
        assert_eq!(across(wind, facing), 0.0, "{wind} along {facing}");
        assert!(across(wind + 0.01, facing) != 0.0, "{wind} beside {facing}");
    }
}
