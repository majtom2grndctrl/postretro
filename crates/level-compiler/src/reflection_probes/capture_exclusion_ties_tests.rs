// Capture exclusion at a tied first hit: the R6 platform with N split along the ray, whose
// first piece's front is coplanar with the block's, read the same whichever front the
// tracer's tie names.
// See: context/lib/resource_management.md §5.2 (Exclusion)

use super::super::RayOutcome;
use crate::reflection_probes::capture_bounds::HeldDepth;
use crate::reflection_probes::capture_exclusion_held_tests::{N_TOP_M, R6_RAY};
use crate::reflection_probes::capture_exclusion_test_fixtures::{ROOM_MAX, ROOM_MIN, exclusion};
use crate::reflection_probes::capture_exclusion_tests::{
    CONTACT_GAP, PLATFORM_HEIGHT, UNITS_PER_METER, boxed, over_the_platform,
    platform_under_a_block_with,
};
use crate::reflection_probes::hit::RAY_EPSILON;

// The block's front and N1's are coplanar, N1's top within contact of the
// block's bottom, and R6's ray meets their shared edge within τ: the
// tracer's first skipped hit names either hull, by triangle order. Crossed
// alone, the block carries K's depth (it holds the block's exit beside N1)
// and N1 does not (it leaves into the gap before N2), so trusting the
// tie's winner reads the wall behind through K when N1 wins. Crossing every
// tied hull carries K's depth whichever wins, and the ray takes the leak
// guard.
#[test]
fn a_tie_between_coplanar_excluded_fronts_carries_the_kept_depth_from_either() {
    let h = PLATFORM_HEIGHT;
    let room = platform_under_a_block_with(
        None,
        &[
            ([100.0, 102.0], h + 0.0007 * UNITS_PER_METER),
            ([102.5, 104.0], h + N_TOP_M * UNITS_PER_METER),
            ([104.0, 116.0], h),
        ],
        h + CONTACT_GAP,
    );
    let block = room.brush_at([108.0, 0.0, 24.0]);
    let first = room.brush_at([101.0, 0.0, h / 2.0]);
    let second = room.brush_at([103.0, 0.0, h / 2.0]);
    let (origin, direction) = over_the_platform(R6_RAY.0, R6_RAY.1);
    room.with_scene(|scene, probes| {
        let probe = boxed(&probes[0], ROOM_MIN, ROOM_MAX);
        let filter = exclusion(scene, &probe, &[block, first, second]);
        let hit = scene.tracer.closest_hit_masked(
            origin,
            direction,
            RAY_EPSILON,
            scene.max_distance,
            &filter.mask,
            &filter.transparent,
        );
        let skipped = hit.skipped.expect("the ray skips an excluded front first");
        let slot = filter.slot_of_face(skipped.face).expect("an excluded face");
        let tied = filter.tied_slots(
            &scene.tracer,
            (origin, direction),
            (RAY_EPSILON, scene.max_distance),
            &filter.transparent,
            (slot, skipped),
        );
        let slot_of = |brush: u32| filter.excluded.binary_search(&brush).unwrap();
        let tied_slots: Vec<usize> = tied.iter().map(|&(slot, _)| slot).collect();
        assert!(
            tied_slots.contains(&slot_of(block)) && tied_slots.contains(&slot_of(first)),
            "the block's front and N1's tie: {tied:?}"
        );

        // The old rule crossed only the named hull: which depth it carried
        // followed the tie's winner.
        let carries = |brush: u32| {
            let entry = tied[tied_slots
                .iter()
                .position(|&s| s == slot_of(brush))
                .unwrap()]
            .1;
            let mut held = HeldDepth::NONE;
            filter.cross(
                &scene.tracer,
                slot_of(brush),
                origin.as_dvec3(),
                direction.as_dvec3(),
                f64::from(entry),
                &mut held,
            );
            held != HeldDepth::NONE
        };
        assert!(carries(block), "from the block, K's depth is carried");
        assert!(!carries(first), "from N1 alone, no depth is carried");

        let outcome = filter.trace(&scene.tracer, origin, direction, scene.max_distance);
        assert!(
            matches!(outcome, RayOutcome::LeakGuard(_)),
            "either tied front carries K's depth: {outcome:?}"
        );
    });
}
