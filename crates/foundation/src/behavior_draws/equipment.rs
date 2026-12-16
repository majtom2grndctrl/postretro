// Spawn-only weighted equipment selection from the instance's behavior seed.
// See: context/lib/entity_model.md §4 (Equipment selection).

use super::{BehaviorDrawStream, behavior_draw_unit};

/// Select an authored entry by finite, nonnegative weight. Zero weights never
/// draw. Normalize before summing so large finite weights cannot overflow.
/// Invalid lists return none; descriptor validation supplies the load error.
pub fn equipment_draw_index(seed: u64, weights: &[f64]) -> Option<usize> {
    if weights
        .iter()
        .any(|weight| !weight.is_finite() || *weight < 0.0)
    {
        return None;
    }
    let scale = weights.iter().copied().fold(0.0, f64::max);
    if scale == 0.0 {
        return None;
    }
    let total: f64 = weights.iter().map(|weight| weight / scale).sum();
    let ticket = f64::from(behavior_draw_unit(seed, BehaviorDrawStream::Equipment, 0)) * total;
    let mut cumulative = 0.0;
    let mut last = None;
    for (index, &weight) in weights.iter().enumerate() {
        if weight == 0.0 {
            continue;
        }
        last = Some(index);
        cumulative += weight / scale;
        if ticket < cumulative {
            return Some(index);
        }
    }
    last
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::behavior_draws::{BehaviorDrawSalt, BehaviorDraws, behavior_draw_seed};
    use std::collections::BTreeMap;

    #[test]
    fn equipment_draw_never_selects_zero_weight_entries() {
        for seed in 0..1_000 {
            assert_eq!(equipment_draw_index(seed, &[0.0, 1.0, 0.0]), Some(1));
        }
        for weights in [
            vec![],
            vec![0.0, 0.0],
            vec![1.0, -1.0],
            vec![f64::INFINITY],
            vec![f64::NAN],
        ] {
            assert_eq!(equipment_draw_index(1, &weights), None);
        }
    }
    #[test]
    fn equipment_draw_is_weighted_and_independent_of_spawn_order() {
        let choose = |ordinal| {
            equipment_draw_index(
                behavior_draw_seed("grunt", BehaviorDrawSalt::Placement(ordinal)),
                &[3.0, 1.0],
            )
            .unwrap()
        };
        let forward: BTreeMap<_, _> = (0..1_000).map(|id| (id, choose(id))).collect();
        let reverse: BTreeMap<_, _> = (0..1_000).rev().map(|id| (id, choose(id))).collect();
        assert_eq!(forward, reverse);
        let first = forward.values().filter(|&&index| index == 0).count();
        assert!((700..=800).contains(&first), "3:1 draw count: {first}");
    }
    #[test]
    fn equipment_draw_handles_large_and_tiny_finite_weights_without_overflow() {
        for weight in [f64::MAX, f64::MIN_POSITIVE, f64::from_bits(1)] {
            let mut counts = [0; 2];
            for seed in 0..1_000 {
                let index = equipment_draw_index(seed, &[weight, weight, 0.0]).unwrap();
                counts[index] += 1;
            }
            assert!(counts.iter().all(|&count| count > 400), "{counts:?}");
        }
    }
    #[test]
    fn equipment_draw_stream_is_separate_and_legacy_counters_load_with_zero_new_stream() {
        let mut draws: BehaviorDraws =
            serde_json::from_value(serde_json::json!({"seed": 42, "counters": [7, 9]})).unwrap();
        assert_eq!(draws.counters, [7, 9, 0]);
        let saved = draws;
        equipment_draw_index(draws.seed, &[1.0, 1.0]).unwrap();
        assert_eq!(draws, saved);
        assert_eq!(
            draws.next_unit(BehaviorDrawStream::ActivityRoll),
            behavior_draw_unit(42, BehaviorDrawStream::ActivityRoll, 7)
        );
        assert_eq!(draws.counters, [8, 9, 0]);
        assert!((0..64).any(
            |seed| behavior_draw_unit(seed, BehaviorDrawStream::Equipment, 0)
                != behavior_draw_unit(seed, BehaviorDrawStream::ActivityRoll, 0)
        ));
        let roundtrip: BehaviorDraws =
            serde_json::from_value(serde_json::to_value(&draws).unwrap()).unwrap();
        assert_eq!(roundtrip, draws);
        assert!(
            serde_json::from_value::<BehaviorDraws>(serde_json::json!({"counters": [0, 0, 0, 0]}))
                .is_err()
        );
    }
}
