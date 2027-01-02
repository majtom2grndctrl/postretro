// Enemies climbing a step from a slope, and the steps they still refuse there.
// See: context/lib/movement.md §1, §2

use glam::Vec3;

use super::slope_edge_tests::{Enemy, SPEED, STRIDES, rest_over};
use crate::collision::CollisionWorld;
use crate::movement::slope_tests::uphill;
use crate::movement::step_from_slope_tests::{CURBS, GRADES, SLANTS_DEG, degrees, step_between};

const DT: f32 = 1.0 / 60.0;

/// Steer an enemy along `dir` from `back` metres short of the origin, over
/// ground of grade `before`, for two and a half seconds. The step itself
/// asserts that it ends clear. Also returns the steps that left the ground.
fn cross(
    world: &CollisionWorld,
    before: f32,
    (dir, back): (Vec3, f32),
    step_height: f32,
    stride: u32,
) -> (Enemy, Vec<u32>) {
    let from = dir * (-back / dir.x);
    let start = from + Vec3::Y * rest_over(degrees(before), from.x * before);
    // As steering splits a stride: no part longer than the radius.
    let travel = SPEED * DT * stride as f32;
    let parts = ((travel / 0.35).ceil() as u32).clamp(1, stride);
    let mut enemy = Enemy::standing(start);
    enemy.step_height = step_height;
    let mut airborne = Vec::new();
    for step in 0..(150 / stride) {
        enemy.step_in_parts(world, dir * SPEED, stride, parts);
        if !enemy.at.ground.is_grounded() {
            airborne.push(step);
        }
    }
    (enemy, airborne)
}

// Regression: the riser probe swept level, so from any uphill slope it met the
// slope itself and an enemy stopped at the lowest curb.
#[test]
fn an_enemy_climbs_a_curb_on_a_ramp_up_to_its_own_step_height() {
    let joins = [(0.0, 0.5), (0.1, 0.5), (0.5, 0.0), (0.3, -0.3)];
    let mut faults = Vec::new();
    let mut cases = 0;
    for (before, after) in GRADES.map(|grade| (grade, grade)).into_iter().chain(joins) {
        for height in CURBS {
            let world = step_between(before, after, height).build();
            for slant in SLANTS_DEG {
                for stride in STRIDES {
                    for back in [2.0, 2.02, 2.05] {
                        cases += 1;
                        let heading = (uphill(slant), back);
                        let (enemy, airborne) = cross(&world, before, heading, 0.4, stride);
                        let end = enemy.at.position;
                        let rests_at = rest_over(degrees(after), height + end.x * after);
                        // What two and a half seconds of walking cover.
                        let walked = SPEED * DT * 150.0 * uphill(slant).x - back;
                        if end.x < walked * 0.9
                            || (end.y - rests_at).abs() > 0.01
                            || !airborne.is_empty()
                        {
                            faults.push(format!(
                                "{height} m from grade {before} to {after}, {slant} degrees off, \
                                 every {stride} ticks, from {back} m: {end}, not {walked} m on, \
                                 airborne on {airborne:?}"
                            ));
                        }
                    }
                }
            }
        }
    }
    assert!(
        faults.is_empty(),
        "{} of {cases} fail\n{}",
        faults.len(),
        faults.join("\n")
    );
}

#[test]
fn an_enemy_refuses_a_riser_past_its_step_height_from_any_slope() {
    for grade in GRADES {
        for (height, step_height) in [(0.46, 0.4), (4.0, 0.4), (0.4, 0.0)] {
            let world = step_between(grade, grade, height).build();
            for slant in SLANTS_DEG {
                for stride in STRIDES {
                    let heading = (uphill(slant), 1.0);
                    let (end, _) = cross(&world, grade, heading, step_height, stride);
                    assert!(
                        end.at.position.x < 0.0,
                        "{height} m on grade {grade} with a step height of {step_height}, \
                         {slant} degrees off, every {stride} ticks: at {}",
                        end.at.position
                    );
                }
            }
        }
    }
}
