// Composed action durations: a weapon's authored baseline divided by the speed
// of the entity wielding it, as whole milliseconds. Pure and total.
// See: context/lib/entity_model.md §Components (Weapon speed)

use postretro_foundation::MAX_EQUIP_MS;

use super::EquipDurations;

/// The lower of `lower_ms` and the raise of `raise_ms` at `switch_speed`. The
/// two baselines may belong to different weapons; one switch has one speed. An
/// authored 0 stays instant.
#[must_use]
pub fn composed_equip(lower_ms: u32, raise_ms: u32, switch_speed: f32) -> EquipDurations {
    EquipDurations {
        lower_ms: composed_ms(lower_ms, switch_speed, MAX_EQUIP_MS),
        raise_ms: composed_ms(raise_ms, switch_speed, MAX_EQUIP_MS),
    }
}

/// A reload of `reload_ms` at `reload_speed`. Never below 1 ms: a reload is
/// never instant.
#[must_use]
pub fn composed_reload_ms(reload_ms: u32, reload_speed: f32) -> u32 {
    composed_ms(reload_ms, reload_speed, u32::MAX).max(1)
}

/// `baseline / speed` to the nearest millisecond. Speed 1 is the baseline
/// exactly, and so is a speed no evaluation can produce. A non-zero baseline
/// never rounds away to an instant action.
fn composed_ms(baseline: u32, speed: f32, max_ms: u32) -> u32 {
    if baseline == 0 || speed == 1.0 || !speed.is_finite() || speed <= 0.0 {
        return baseline;
    }
    let composed = (f64::from(baseline) / f64::from(speed)).round();
    composed.clamp(1.0, f64::from(max_ms)) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    const SPEEDS: [f32; 7] = [0.1, 0.5, 0.8, 1.0, 1.25, 2.0, 10.0];

    #[test]
    fn composition_table() {
        // One row per baseline, one column per speed.
        let equip: [(u32, [u32; 7]); 5] = [
            (0, [0, 0, 0, 0, 0, 0, 0]),
            // The floor: a non-zero baseline never becomes instant.
            (1, [10, 2, 1, 1, 1, 1, 1]),
            (250, [2_500, 500, 312, 250, 200, 125, 25]),
            // 416.25 and 266.4 round down; 166.5 rounds up.
            (333, [3_330, 666, 416, 333, 266, 167, 33]),
            // The equip ceiling.
            (
                60_000,
                [60_000, 60_000, 60_000, 60_000, 48_000, 30_000, 6_000],
            ),
        ];
        for (baseline, row) in equip {
            for (speed, expected) in SPEEDS.into_iter().zip(row) {
                let pair = composed_equip(baseline, baseline, speed);
                assert_eq!(pair.lower_ms, expected, "lower {baseline} at {speed}");
                assert_eq!(pair.raise_ms, expected, "raise {baseline} at {speed}");
            }
        }

        let reload: [(u32, [u32; 7]); 6] = [
            // A reload is never instant.
            (0, [1, 1, 1, 1, 1, 1, 1]),
            (1, [10, 2, 1, 1, 1, 1, 1]),
            (250, [2_500, 500, 312, 250, 200, 125, 25]),
            (333, [3_330, 666, 416, 333, 266, 167, 33]),
            // No equip ceiling here.
            (
                60_000,
                [600_000, 120_000, 75_000, 60_000, 48_000, 30_000, 6_000],
            ),
            (
                u32::MAX,
                [
                    u32::MAX,
                    u32::MAX,
                    u32::MAX,
                    u32::MAX,
                    3_435_973_836,
                    2_147_483_648,
                    429_496_730,
                ],
            ),
        ];
        for (baseline, row) in reload {
            for (speed, expected) in SPEEDS.into_iter().zip(row) {
                assert_eq!(
                    composed_reload_ms(baseline, speed),
                    expected,
                    "reload {baseline} at {speed}"
                );
            }
        }
    }

    #[test]
    fn one_switch_speed_divides_two_weapons_baselines() {
        let pair = composed_equip(400, 150, 2.0);
        assert_eq!((pair.lower_ms, pair.raise_ms), (200, 75));
        let instant_lower = composed_equip(0, 150, 0.5);
        assert_eq!((instant_lower.lower_ms, instant_lower.raise_ms), (0, 300));
    }

    #[test]
    fn a_speed_no_evaluation_produces_leaves_the_baseline() {
        for speed in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 0.0, -2.0] {
            let pair = composed_equip(250, 333, speed);
            assert_eq!((pair.lower_ms, pair.raise_ms), (250, 333), "{speed}");
            assert_eq!(composed_reload_ms(900, speed), 900, "{speed}");
        }
    }
}
