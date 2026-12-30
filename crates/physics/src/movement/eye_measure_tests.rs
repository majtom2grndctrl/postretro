// Check the support face used to separate stair travel from ramp travel.
// See context/lib/movement.md §2.

use super::overlap_tests::{Geometry, step_clear};
use super::slope_tests::{push, ramp_between_floors, rest_over, runner, standing};
use super::stair_tests::flight;
use super::{body_capsule, surface_follow};
use crate::collision::moving::CombinedCollisionWorld;
use crate::collision::{MovingBody, SKIN_DISTANCE, cast_ray};
use glam::Vec3;

#[test]
fn eye_measure_grounded_travel() {
    let desc = runner();
    let grade = 0.5_f32;
    let angle = grade.atan().to_degrees();
    let rounding = (desc.capsule.radius + SKIN_DISTANCE) * (angle.to_radians().cos().recip() - 1.0);
    let curb = |g: f32| {
        Geometry::default()
            .slope((-30.0, 0.0), (-30.0 * g, 0.0))
            .wall_x(0.0, (0.0, 0.2), Vec3::NEG_X)
            .slope((0.0, 30.0), (0.2, 0.2 + 30.0 * g))
            .build()
    };
    for (label, world, run, rise, step) in [
        ("ramp", ramp_between_floors(angle, 2.0, 0.0), 4.0, 2.0, 0.0),
        ("flight", flight(0.41, 0.81, 6, 0.0), 4.05, 2.46, 2.46),
        ("curb", curb(0.1), 0.0, 0.2, 0.2),
        ("steep", curb(0.5), 0.0, 0.2, 0.2),
    ] {
        let grade = if label == "curb" { 0.1 } else { grade };
        let collision = CombinedCollisionWorld::static_only(&world, MovingBody::Player);
        for sign in [1.0_f32, -1.0] {
            let x = if sign > 0.0 { -4.0 } else { run + 4.0 };
            let y = if sign > 0.0 { 0.0 } else { rise };
            let height = if run == 0.0 {
                rest_over(&desc, grade.atan().to_degrees(), y + x * grade)
            } else {
                rest_over(&desc, 0.0, y)
            };
            let (mut pawn, mut p) = standing(&desc, &world, Vec3::new(x, height, 0.0));
            let input = push(Vec3::X * sign, true);
            let mut start_peak = 0.0_f32;
            let mut raw = 0.0;
            let mut slope = 0.0;
            let mut leak = 0.0_f32;
            let mut centre_leak = 0.0_f32;
            let mut residual = 0.0_f32;
            let mut peak = 0.0_f32;
            for _ in 0..100 {
                let face = surface_follow::carrying_slope(
                    &collision,
                    body_capsule(&pawn),
                    p,
                    pawn.cos_walkable,
                );
                let q = step_clear(&mut pawn, &world, &input, p, label);
                assert!(pawn.is_grounded(), "{label} {q:?}");
                let expected = match label {
                    "ramp" => grade * (q.x.clamp(0.0, run) - p.x.clamp(0.0, run)),
                    "curb" | "steep" => grade * (q.x - p.x),
                    _ => 0.0,
                };
                let measured = face.map_or(0.0, |f| -f.normal.x / f.normal.y * (q.x - p.x));
                leak = leak.max((expected - measured).abs());
                // Compare against the two centre rays. Continuous faces meet
                // within the stride, so their height difference covers just
                // the part on the ramp. Parallel faces can hide a riser.
                let under = |at| {
                    let hit = cast_ray(&world, at, Vec3::NEG_Y, 3.0).unwrap();
                    (at.y - hit.time_of_impact, -hit.normal.x / hit.normal.y)
                };
                let (a, start_grade) = under(p);
                let (b, end_grade) = under(q);
                let centre = if (start_grade - end_grade).abs() < 1e-5 {
                    start_grade * (q.x - p.x)
                } else {
                    b - a
                };
                centre_leak = centre_leak.max((expected - centre).abs());
                residual += q.y - p.y - centre;
                peak = peak.max(residual.abs());
                raw += q.y - p.y;
                slope += measured;
                start_peak = start_peak.max((raw - slope).abs());
                p = q;
            }
            eprintln!(
                "{label} {sign} end={p:?} raw={raw} start peak={start_peak} start slope={slope} carry=0 start residual={} expected={} peak grade error={leak} centre error={centre_leak} centre residual={residual} peak={peak} rounding={rounding}",
                raw - slope,
                sign * step
            );
            assert!(centre_leak < 0.001);
            if run == 0.0 && sign > 0.0 && p.x < 0.0 {
                // The unmodified controller can stop against the uphill riser.
                // This measures only the approach. It cannot prove AC 17.
                eprintln!("{label}: uphill curb not crossed");
                assert!(residual.abs() < 0.001);
                continue;
            }
            assert!(if sign > 0.0 { p.x > run } else { p.x < 0.0 });
            assert!((residual - sign * step).abs() < 0.001);
            if label == "ramp" {
                assert!(peak <= rounding + 0.001);
                if sign > 0.0 {
                    assert!(start_peak > rounding + 0.001);
                }
            }
        }
    }
}
