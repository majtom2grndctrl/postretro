// The six-lobe direction weights: partition of unity, axis peaks,
// continuity across lobe edges, and agreement with the five-lobe split on
// the horizon and the axes.
// See: context/lib/rendering_pipeline.md §7.3a (Live lighting)

use super::*;
use proptest::prelude::*;

fn unit(v: [f32; 3]) -> [f32; 3] {
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    v.map(|c| c / len)
}

#[test]
fn lobe_weights_sum_to_one_and_peak_on_their_axes() {
    let axes = [
        [0.0, 1.0, 0.0],
        [1.0, 0.0, 0.0],
        [-1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0],
        [0.0, 0.0, -1.0],
        [0.0, -1.0, 0.0],
    ];
    for (lobe, axis) in axes.iter().enumerate() {
        let weights = reflection_probe_lobe_weights(*axis);
        for (other, w) in weights.iter().enumerate() {
            let expected = if other == lobe { 1.0 } else { 0.0 };
            assert!((w - expected).abs() < 1e-6, "lobe {lobe}: {weights:?}");
        }
    }
    for step in 0..2000 {
        let t = step as f32 * 0.0137;
        let d = unit([t.sin() * 1.3, (t * 0.7).cos(), (t * 1.9).sin() - 0.2]);
        let weights = reflection_probe_lobe_weights(d);
        let sum: f32 = weights.iter().sum();
        assert!((sum - 1.0).abs() < 1e-6, "{d:?}: {weights:?}");
        assert!(
            weights.iter().all(|w| (0.0..=1.0).contains(w)),
            "{weights:?}"
        );
    }
}

/// Half weight 45° off an axis: the pinned exponent is 2.
#[test]
fn lobe_weights_split_evenly_between_neighbouring_axes() {
    let w = reflection_probe_lobe_weights(unit([1.0, 1.0, 0.0]));
    assert!(
        (w[0] - 0.5).abs() < 1e-6 && (w[1] - 0.5).abs() < 1e-6,
        "{w:?}"
    );
}

#[test]
fn straight_down_is_the_down_lobe_alone_and_its_neighbours_agree() {
    let down = reflection_probe_lobe_weights([0.0, -1.0, 0.0]);
    assert_eq!(down, [0.0, 0.0, 0.0, 0.0, 0.0, 1.0]);
    // Continuity at the pole: a direction a hair off straight down reads
    // almost the same weights, whichever way it leans.
    for lean in [[1e-3, 0.0], [-1e-3, 0.0], [0.0, 1e-3], [7e-4, -7e-4]] {
        let near = reflection_probe_lobe_weights(unit([lean[0], -1.0, lean[1]]));
        for (a, b) in near.iter().zip(&down) {
            assert!((a - b).abs() < 1e-5, "{near:?}");
        }
    }
}

/// P7's premise: adjacent directions read adjacent weights everywhere,
/// across every lobe edge and the horizon.
#[test]
fn lobe_weights_are_continuous_across_lobe_edges() {
    let step = 1e-3f32;
    for i in 0..4000 {
        let theta = i as f32 * std::f32::consts::TAU / 4000.0;
        for elevation in [-0.9f32, -0.3, 0.0, 0.2, 0.7, 1.4] {
            let at = |t: f32, e: f32| [e.cos() * t.cos(), e.sin(), e.cos() * t.sin()];
            let a = reflection_probe_lobe_weights(at(theta, elevation));
            let b = reflection_probe_lobe_weights(at(theta + step, elevation));
            let c = reflection_probe_lobe_weights(at(theta, elevation + step));
            for lobe in 0..REFLECTION_PROBE_LOBE_COUNT {
                assert!(
                    (a[lobe] - b[lobe]).abs() < 4.0 * step,
                    "{theta} {elevation}"
                );
                assert!(
                    (a[lobe] - c[lobe]).abs() < 4.0 * step,
                    "{theta} {elevation}"
                );
            }
        }
    }
}

#[test]
fn lobe_weights_never_return_nan() {
    for d in [[0.0; 3], [f32::NAN; 3], [f32::INFINITY, 0.0, 0.0]] {
        let w = reflection_probe_lobe_weights(d);
        assert!(w.iter().all(|v| v.is_finite()), "{d:?}: {w:?}");
        assert!((w.iter().sum::<f32>() - 1.0).abs() < 1e-6, "{d:?}: {w:?}");
    }
}

/// The five-lobe weights version 2 compiled water against, kept only as the
/// oracle the six-lobe form must equal above the horizon.
fn five_lobe_weights(direction: [f32; 3]) -> [f32; 5] {
    let [x, y, z] = direction;
    let pos = |v: f32| {
        let c = v.max(0.0);
        c * c
    };
    let down = pos(-y) * 0.25;
    let weights = [
        pos(y),
        pos(x) + down,
        pos(-x) + down,
        pos(z) + down,
        pos(-z) + down,
    ];
    let sum: f32 = weights.iter().sum();
    if !(sum.is_finite() && sum > 0.0) {
        return [1.0, 0.0, 0.0, 0.0, 0.0];
    }
    weights.map(|w| w / sum)
}

fn unit_direction() -> impl Strategy<Value = [f32; 3]> {
    (-1.0f32..1.0, -1.0f32..1.0, -1.0f32..1.0)
        .prop_filter("away from the origin", |(x, y, z)| {
            x * x + y * y + z * z > 1.0e-4
        })
        .prop_map(|(x, y, z)| unit([x, y, z]))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(4096))]

    // The six clamped squares of a unit direction sum to 1.
    #[test]
    fn six_lobe_weights_sum_to_one_for_any_unit_direction(d in unit_direction()) {
        let weights = reflection_probe_lobe_weights(d);
        let sum: f32 = weights.iter().sum();
        prop_assert!((sum - 1.0).abs() < 1e-6, "{d:?}: {weights:?}");
        prop_assert!(weights.iter().all(|w| (0.0..=1.0).contains(w)), "{weights:?}");
    }

    // Water parity: above the horizon (y ≥ 0, ±0 included) the first
    // five weights are the five-lobe function's bit for bit and −Y is 0.
    #[test]
    fn six_lobe_weights_equal_the_five_lobe_weights_above_the_horizon(
        d in unit_direction(),
        negative_zero in any::<bool>(),
    ) {
        let mut d = [d[0], d[1].abs(), d[2]];
        if d[1] == 0.0 && negative_zero {
            d[1] = -0.0;
        }
        let six = reflection_probe_lobe_weights(d);
        let five = five_lobe_weights(d);
        for lobe in 0..5 {
            prop_assert_eq!(six[lobe].to_bits(), five[lobe].to_bits(), "{:?}", d);
        }
        prop_assert_eq!(six[5].to_bits(), 0.0f32.to_bits(), "{:?}", d);
    }
}

#[test]
fn six_lobe_weights_equal_the_five_lobe_weights_on_the_horizon_and_axes() {
    for d in [
        [1.0, 0.0, 0.0],
        [0.0, 0.0, -1.0],
        [0.0, 1.0, 0.0],
        [1.0, -0.0, 0.0],
        unit([1.0, 0.0, 1.0]),
        [0.0, 0.0, 0.0],
    ] {
        let six = reflection_probe_lobe_weights(d);
        assert_eq!(&six[..5], &five_lobe_weights(d)[..], "{d:?}");
        assert_eq!(six[5], 0.0, "{d:?}");
    }
}
