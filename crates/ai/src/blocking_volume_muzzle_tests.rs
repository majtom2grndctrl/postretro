// A posed gunner's muzzle shot passes a blocking volume close to its gun, end to end.
// See: context/lib/entity_model.md §7 (Blocking Volumes) · §7c

use super::*;
use crate::collision::test_drawn::{BoxSpan, drawn_boxes};
use crate::collision::test_volumes::volume_worlds;

// The box crosses the gun's line and stays under the eye's, so a drawn one
// leaves the target in sight and still holds the shot.
#[test]
fn a_gunner_fires_its_muzzle_shot_through_every_kind_of_volume_and_holds_it_at_a_drawn_box() {
    let low: BoxSpan = (
        Vec3::new(COVER_X - 0.05, -1.0, -2.0),
        Vec3::new(COVER_X + 0.05, LOW_LIP, 2.0),
    );
    for (blocks, world) in volume_worlds(low, &[]) {
        let label = format!("{blocks:?}");
        let run = cover_run(&world, false);
        let [shot] = run.shots.as_slice() else {
            panic!("{label}: one shot: {run:?}");
        };
        assert_from_muzzle(shot, &label);
        assert_toward(shot, AIM, &label);
        assert_eq!((run.fired, run.held), (1, 0), "{label}: {run:?}");
    }
    let run = cover_run(&drawn_boxes(&[low]), false);
    assert!(run.shots.is_empty(), "{run:?}");
    assert_eq!((run.fired, run.held), (0, 1), "{run:?}");
}
