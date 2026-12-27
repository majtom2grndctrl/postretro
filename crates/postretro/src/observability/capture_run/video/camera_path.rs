// The camera of a video that does not look through the player's eye: one pose,
// or a straight path between poses keyed by tick.
// See: context/lib/rendering_pipeline.md §7.8

use crate::capture::CameraPose;

/// Where the camera is at `tick`.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct CameraKey {
    pub(crate) tick: u32,
    pub(crate) pose: CameraPose,
}

/// Holds still before its first key and after its last. Between two keys the
/// position, both angles and the field of view change evenly.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct CameraPath {
    /// Never empty, in strictly rising tick order.
    keys: Vec<CameraKey>,
}

impl CameraPath {
    /// A camera that stands at `pose`.
    pub(super) fn standing(pose: CameraPose) -> Self {
        Self {
            keys: vec![CameraKey { tick: 0, pose }],
        }
    }

    /// Through `keys`, of which there is one or more, in rising tick order.
    pub(super) fn through(keys: Vec<CameraKey>) -> Self {
        debug_assert!(!keys.is_empty());
        debug_assert!(keys.windows(2).all(|pair| pair[0].tick < pair[1].tick));
        Self { keys }
    }

    pub(super) fn keys(&self) -> &[CameraKey] {
        &self.keys
    }

    /// The pose at `tick`, which may lie between two ticks. At a key it is the
    /// key's own, to the bit.
    pub(super) fn pose_at(&self, tick: f64) -> CameraPose {
        let passed = self.keys.partition_point(|key| f64::from(key.tick) <= tick);
        let Some(from) = passed.checked_sub(1).map(|last| &self.keys[last]) else {
            return self.keys[0].pose.clone();
        };
        let Some(to) = self.keys.get(passed) else {
            return from.pose.clone();
        };
        let start = f64::from(from.tick);
        let share = (tick - start) / (f64::from(to.tick) - start);
        between(&from.pose, &to.pose, share)
    }
}

/// The pose `share` of the way from `from` to `to`.
fn between(from: &CameraPose, to: &CameraPose, share: f64) -> CameraPose {
    let step = |from: f32, change: f64| (f64::from(from) + change * share) as f32;
    let even = |from: f32, to: f32| step(from, f64::from(to) - f64::from(from));
    CameraPose {
        position: std::array::from_fn(|axis| even(from.position[axis], to.position[axis])),
        yaw_deg: step(from.yaw_deg, short_turn(from.yaw_deg, to.yaw_deg)),
        pitch_deg: even(from.pitch_deg, to.pitch_deg),
        fov_deg: even(from.fov_deg, to.fov_deg),
    }
}

/// The turn from one yaw to another, at most half a circle either way.
fn short_turn(from_deg: f32, to_deg: f32) -> f64 {
    (f64::from(to_deg) - f64::from(from_deg) + 180.0).rem_euclid(360.0) - 180.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pose(position: [f32; 3], yaw_deg: f32, pitch_deg: f32, fov_deg: f32) -> CameraPose {
        CameraPose {
            position,
            yaw_deg,
            pitch_deg,
            fov_deg,
        }
    }

    fn path(keys: &[(u32, &CameraPose)]) -> CameraPath {
        CameraPath::through(
            keys.iter()
                .map(|&(tick, pose)| CameraKey {
                    tick,
                    pose: pose.clone(),
                })
                .collect(),
        )
    }

    #[track_caller]
    fn assert_near(shown: &CameraPose, due: &CameraPose) {
        let values = |pose: &CameraPose| {
            let [x, y, z] = pose.position;
            [x, y, z, pose.yaw_deg, pose.pitch_deg, pose.fov_deg]
        };
        for (shown_value, due_value) in values(shown).into_iter().zip(values(due)) {
            assert!(
                (shown_value - due_value).abs() < 1e-4,
                "{shown:?}, due {due:?}"
            );
        }
    }

    #[test]
    fn camera_path_changes_every_value_evenly_between_keys() {
        let first = pose([4.0, 9.0, 2.0], 170.0, -35.0, 100.0);
        let last = pose([-6.0, 3.0, -10.0], -160.0, -5.0, 60.0);
        let path = path(&[(60, &first), (120, &last)]);
        assert_near(
            &path.pose_at(90.0),
            &pose([-1.0, 6.0, -4.0], 185.0, -20.0, 80.0),
        );
        // A quarter of a tick on, for a frame between two ticks.
        assert_near(
            &path.pose_at(75.25),
            &pose([1.458_333_3, 7.475, -1.05], 177.625, -27.375, 89.833_336),
        );
    }

    #[test]
    fn camera_path_holds_its_ends_and_meets_its_keys_exactly() {
        let poses = [
            pose([0.1, 0.2, 0.3], 10.1, 3.3, 77.7),
            pose([1.7, -2.9, 0.7], 33.3, -8.9, 100.0),
            pose([1e6, 5.0, 0.0], -720.5, 1.1, 90.0),
        ];
        let path = path(&[(6, &poses[0]), (7, &poses[1]), (30, &poses[2])]);
        for (tick, due) in [
            (0.0, 0),
            (5.75, 0),
            (6.0, 0),
            (7.0, 1),
            (30.0, 2),
            (30.25, 2),
            (400.0, 2),
        ] {
            assert_eq!(path.pose_at(tick), poses[due], "at tick {tick}");
        }
        let standing = CameraPath::standing(poses[1].clone());
        for tick in [0.0, 12.5, 400.0] {
            assert_eq!(standing.pose_at(tick), poses[1], "at tick {tick}");
        }
    }

    #[test]
    fn camera_path_turns_the_short_way() {
        for (from, to, half_way) in [
            (170.0, -170.0, 180.0),
            (-170.0, 170.0, -180.0),
            (350.0, 10.0, 360.0),
            (10.0, 730.0, 10.0),
            (0.0, 90.0, 45.0),
            (90.0, 0.0, 45.0),
        ] {
            let at = |yaw_deg| pose([0.0; 3], yaw_deg, 0.0, 100.0);
            let shown = path(&[(0, &at(from)), (2, &at(to))]).pose_at(1.0);
            assert_near(&shown, &at(half_way));
        }
    }
}
