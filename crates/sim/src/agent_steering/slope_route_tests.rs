// Enemies that plan by their own slopes: off ground they cannot climb, round by
// ground they can, and never along a route that has become too steep for them.
// See: context/lib/entity_model.md §7c (Routes and slopes)

use std::sync::Arc;

use glam::Vec3;
use postretro_foundation::{GroundRef, KnockbackResponse, SharedMovementParams, SlopeParams};

use super::mover_contact_tests::{agent, position, spawn};
use super::slope_tests::{STRIDES, drive_on, horizontal};
use super::*;
use crate::collision::CollisionWorld;
use crate::nav::slope_course::{HEIGHT, LEDGE, SlopeCourse, lame, slopes};

struct Scene {
    course: SlopeCourse,
    world: CollisionWorld,
    graph: NavGraph,
    registry: EntityRegistry,
    id: EntityId,
}

impl Scene {
    fn new(course: SlopeCourse, slopes: &SlopeParams, start: Vec3, goal: Vec3) -> Self {
        let mut registry = EntityRegistry::new();
        let id = spawn(&mut registry, start, None);
        let mut climber = agent(&registry, id).clone();
        climber.slopes = Arc::new(slopes.clone());
        registry.set_component(id, climber).unwrap();
        set_destination(&mut registry, id, goal);
        Self {
            world: course.world(),
            graph: course.graph(),
            course,
            registry,
            id,
        }
    }

    fn run(&mut self, stride: u32, ticks: u32, mut each: impl FnMut(u32, Vec3, &AgentComponent)) {
        drive_on(
            &mut self.registry,
            &self.world,
            Some(&self.graph),
            self.id,
            stride,
            ticks,
            |tick, _, to, agent| each(tick, self.course.local(to), agent),
        );
    }

    fn feet(&self) -> Vec3 {
        self.course.local(position(&self.registry, self.id)) - Vec3::Y * HEIGHT / 2.0
    }

    fn agent(&self) -> &AgentComponent {
        agent(&self.registry, self.id)
    }

    fn update(&mut self, change: impl FnOnce(&mut AgentComponent)) {
        let mut agent = self.agent().clone();
        change(&mut agent);
        self.registry.set_component(self.id, agent).unwrap();
    }

    fn shove(&mut self, velocity: Vec3) {
        self.update(|agent| {
            agent.knockback = KnockbackResponse::default();
            assert!(agent.add_knockback(velocity));
        });
    }

    fn assert_stands_without_a_route(&self, label: &str) {
        let agent = self.agent();
        assert!(agent.path.is_empty(), "{label}: holds {:?}", agent.path);
        assert!(agent.blocked, "{label}: reads as blocked");
        assert_eq!(horizontal(agent.steer_velocity), Vec3::ZERO, "{label}");
    }
}

/// A sheer face of `deg` to a ledge, and where a body stands on the ledge.
fn on_ledge(course: &SlopeCourse, x: f32) -> Vec3 {
    course.rest([x, LEDGE, 0.0], 0.0)
}

#[test]
fn an_enemy_on_ground_it_cannot_climb_walks_down_off_it_and_goes_round() {
    let flat_zero = slopes(50.0, &[(0.0, 1.0), (2.0, 0.0), (18.0, 0.0), (20.0, -0.1)]);
    for (deg, slopes) in [(69.0_f32, SlopeParams::default()), (60.0, flat_zero)] {
        let top = LEDGE / deg.to_radians().tan();
        for stride in STRIDES {
            let label = format!("{deg} degrees, every {stride} ticks");
            let course = SlopeCourse::to_ledge(deg, 0.0).with_detour(deg);
            let start = course.on_ramp(0.6 * top, 0.0, deg);
            let goal = on_ledge(&course, 7.0);
            let mut scene = Scene::new(course, &slopes, start, goal);
            let (mut highest, mut off_face) = (scene.feet().y, false);
            scene.run(stride, 900, |tick, at, _| {
                let on_face = at.z < 2.5 && (0.4..top).contains(&at.x) && at.y < LEDGE;
                if !off_face {
                    let feet = at.y - HEIGHT / 2.0;
                    assert!(feet < highest + 0.05, "{label}: climbs at {tick}, {at}");
                    highest = highest.min(feet);
                    off_face = at.x < 0.0;
                } else {
                    assert!(!on_face, "{label}: back on the face at {tick}, {at}");
                }
            });
            assert!(
                off_face,
                "{label}: never left the face, at {}",
                scene.feet()
            );
            assert!(
                horizontal(position(&scene.registry, scene.id) - goal).length() < 0.6,
                "{label}: ends at {}",
                scene.feet()
            );
        }
    }
}

// Its route ran along the ledge. From the floor below, the only way back to it is
// a face the enemy cannot climb, so the route is gone.
#[test]
fn an_enemy_knocked_off_a_ledge_it_cannot_climb_back_to_drops_its_route() {
    for stride in STRIDES {
        let label = format!("every {stride} ticks");
        let course = SlopeCourse::to_ledge(60.0, 0.0);
        let (start, goal) = (on_ledge(&course, 2.6), on_ledge(&course, 8.5));
        let mut scene = Scene::new(course, &lame(), start, goal);
        scene.run(stride, stride, |_, _, _| {});
        assert!(
            !scene.agent().path.is_empty(),
            "{label}: plans on the ledge"
        );
        scene.shove(Vec3::new(-14.0, 3.0, 0.0));
        let mut lowest = f32::MAX;
        scene.run(stride, 600, |_, at, _| {
            lowest = lowest.min(at.y);
            assert!(
                at.y < LEDGE + HEIGHT || lowest > LEDGE,
                "{label}: climbs back, {at}"
            );
        });
        assert!(scene.feet().y < 0.1, "{label}: ends at {}", scene.feet());
        scene.assert_stands_without_a_route(&label);
    }
}

#[test]
fn a_reload_that_lowers_the_climb_angle_drops_a_route_up_the_ramp() {
    for stride in STRIDES {
        let label = format!("every {stride} ticks");
        let course = SlopeCourse::to_ledge(60.0, 0.0);
        let start = course.rest([-6.0, 0.0, 0.0], 0.0);
        let goal = on_ledge(&course, 7.0);
        let mut scene = Scene::new(course, &SlopeParams::default(), start, goal);
        scene.run(stride, 30, |_, _, _| {});
        assert!(!scene.agent().path.is_empty(), "{label}: plans up the ramp");
        assert!(scene.agent().path_steepest_deg > 59.0, "{label}");
        scene.update(|agent| agent.set_movement(&moving_by(lame(), agent)));
        let held = scene.feet();
        scene.run(stride, 120, |_, _, _| {});
        assert!(scene.feet().y < 0.1, "{label}: ends at {}", scene.feet());
        assert!(scene.feet().x < held.x + 1.5, "{label}: ran on to the ramp");
        scene.assert_stands_without_a_route(&label);
    }
}

fn moving_by(slopes: SlopeParams, agent: &AgentComponent) -> SharedMovementParams {
    SharedMovementParams {
        slopes,
        knockback: agent.knockback,
        spacing_radius: agent.authored_spacing_radius,
    }
}

// Regression: the plan a reload owes ran before the body read the face under it
// by the new slopes, so it started from the ledge above and was held for as long
// as a plan lasts.
#[test]
fn a_reload_on_the_ramp_soon_drops_a_route_onto_the_ledge_above() {
    let flat_zero = slopes(50.0, &[(0.0, 1.0), (2.0, 0.0), (18.0, 0.0), (20.0, -0.1)]);
    let course = SlopeCourse::to_ledge(60.0, 0.0);
    let top = LEDGE / 60.0_f32.to_radians().tan();
    let start = course.on_ramp(top - 0.55, 0.0, 60.0);
    let goal = on_ledge(&course, 7.0);
    let mut scene = Scene::new(course, &SlopeParams::default(), start, goal);
    scene.run(1, 3, |_, _, _| {});
    assert!(!scene.agent().path.is_empty(), "plans onto the ledge");
    assert!(scene.feet().y < LEDGE - 0.2, "still on the ramp");
    scene.update(|agent| agent.set_movement(&moving_by(flat_zero, agent)));
    scene.run(1, 4, |_, _, _| {});
    scene.assert_stands_without_a_route("reloaded on the ramp");
}

// Regression: a route was kept by its steepest ground alone, and a falloff that
// dips can climb that and refuse a gentler face further on.
#[test]
fn a_reload_to_a_dipping_falloff_drops_a_route_over_a_gentler_refused_face() {
    // Climbs 65 degrees, and not 60.
    let dipping = slopes(50.0, &[(0.0, 1.0), (8.0, -0.2), (18.0, 0.5)]);
    let [near, far] = [65.0_f32, 60.0].map(|deg| LEDGE / deg.to_radians().tan());
    let turn = near + 6.0;
    for stride in STRIDES {
        let label = format!("every {stride} ticks");
        // The second ramp is round a corner, so the next waypoint is short of it.
        let course = SlopeCourse::turned(0.0)
            .floor([-8.0, 0.0], [-2.0, 2.0], 0.0)
            .ramp([0.0, near], [-2.0, 2.0], [0.0, LEDGE])
            .floor([near, turn], [-2.0, 10.0], LEDGE)
            .ramp([turn, turn + far], [6.0, 10.0], [LEDGE, 2.0 * LEDGE])
            .floor([turn + far, turn + far + 6.0], [6.0, 10.0], 2.0 * LEDGE);
        let start = course.rest([-6.0, 0.0, 0.0], 0.0);
        let goal = course.rest([turn + far + 3.0, 2.0 * LEDGE, 8.0], 0.0);
        let mut scene = Scene::new(course, &slopes(70.0, &[(0.0, 1.0)]), start, goal);
        scene.run(stride, 30, |_, _, _| {});
        assert!(
            scene.agent().path.len() > 2,
            "{label}: plans round a corner"
        );
        assert!(scene.agent().path_steepest_deg > 64.0, "{label}");
        scene.update(|agent| agent.set_movement(&moving_by(dipping.clone(), agent)));
        scene.run(stride, 120, |_, _, _| {});
        assert!(scene.feet().y < 0.1, "{label}: ends at {}", scene.feet());
        scene.assert_stands_without_a_route(&label);
    }
}

// Its next waypoint is up the face, or beyond it: from there the way on is down
// and round.
#[test]
fn an_enemy_dropped_onto_a_face_mid_route_comes_off_it_and_routes_on() {
    for (deg, slopes) in [(60.0_f32, lame()), (72.0, SlopeParams::default())] {
        let top = LEDGE / deg.to_radians().tan();
        for stride in STRIDES {
            let label = format!("{deg} degrees, every {stride} ticks");
            let course = SlopeCourse::to_ledge(deg, 0.0).with_detour(deg);
            let on_face = course.on_ramp(0.5 * top, 0.0, deg) + Vec3::Y * 0.1;
            let start = on_ledge(&course, top + 0.6);
            let goal = on_ledge(&course, top + 7.0);
            let mut scene = Scene::new(course, &slopes, start, goal);
            scene.run(stride, stride, |_, _, _| {});
            assert!(!scene.agent().path.is_empty(), "{label}: plans");
            let mut transform = *scene.registry.get_component::<Transform>(scene.id).unwrap();
            transform.position = on_face;
            scene.registry.set_component(scene.id, transform).unwrap();
            scene.update(|agent| agent.ground = GroundRef::Airborne);
            let mut lowest = scene.feet().y;
            let mut reached_floor = false;
            scene.run(stride, 1500, |tick, at, _| {
                let feet = at.y - HEIGHT / 2.0;
                reached_floor |= feet < 0.1;
                if at.z < 2.5 && (0.4..top).contains(&at.x) {
                    assert!(feet < lowest + 0.05, "{label}: climbs at {tick}, {at}");
                    lowest = lowest.min(feet);
                }
            });
            assert!(reached_floor, "{label}: came down the face");
            assert!(
                horizontal(position(&scene.registry, scene.id) - goal).length() < 0.6,
                "{label}: ends at {}",
                scene.feet()
            );
        }
    }
}

// A leap flies to its own spot or not at all: with no route there it stands, and
// does not run on along the chase it leapt out of.
#[test]
fn a_leap_with_no_route_to_its_spot_stands_and_drops_the_chase() {
    let course = SlopeCourse::to_ledge(60.0, 0.0);
    let start = course.rest([-6.0, 0.0, 0.0], 0.0);
    let along = course.rest([-1.0, 0.0, 0.0], 0.0);
    let spot = on_ledge(&course, 4.0);
    let mut scene = Scene::new(course, &lame(), start, along);
    scene.run(1, 10, |_, _, _| {});
    assert!(!scene.agent().path.is_empty(), "chases along the floor");
    set_destination_paced(&mut scene.registry, scene.id, spot, Some(0.5));
    scene.run(1, 1, |_, _, _| {});
    scene.assert_stands_without_a_route("a leap up a ramp it cannot climb");
    let stood = scene.feet();
    scene.run(1, 40, |_, _, _| {});
    assert!((scene.feet() - stood).length() < 0.05, "{}", scene.feet());
}
