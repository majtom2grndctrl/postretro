// Co-op parity on ramps through the loopback harness: a predicted pawn crossing feet, crests and changes of face, replayed from every acked baseline.
// See: context/lib/networking.md · context/lib/movement.md §2

#![cfg(test)]

use glam::Vec3;
use postretro_foundation::{MovementStateKind, PlayerMovementComponent, SlopeParams};
use postretro_scripting_core::refresh_plan::{
    apply_descriptor_refresh_plan, plan_descriptor_refresh,
};

use super::predict_reconcile_harness_test_fixtures::{
    LoopbackHarness, NO_CORRECTION_M, forward_command, idle_command, light_link, player_descriptor,
};
use crate::collision::CollisionWorld;
use crate::sim::SimCommand;

/// Ground along -Z, the way `forward_command` runs.
struct Course {
    /// Heights by distance.
    points: &'static [(f32, f32)],
    /// Where it changes face, by distance.
    creases: &'static [f32],
    slopes: SlopeParams,
}

impl Course {
    /// A foot, a change of face, a crest, a foot met downhill, then flat ground.
    fn climbed_at_full_speed() -> Self {
        Self {
            points: &[
                (-40.0, 0.0),
                (4.0, 0.0),
                (12.0, 3.0),
                (18.0, 7.5),
                (24.0, 7.5),
                (34.0, 2.0),
                (500.0, 2.0),
            ],
            creases: &[4.0, 12.0, 18.0, 24.0],
            slopes: SlopeParams::footing_only(45.0),
        }
    }

    /// A foot, 50 degrees turning to 60, then a flat top.
    fn past_the_climb_angle() -> Self {
        Self {
            points: &[
                (-40.0, 0.0),
                (4.0, 0.0),
                (8.0, 4.767),
                (11.0, 9.963),
                (500.0, 9.963),
            ],
            creases: &[4.0, 8.0, 11.0],
            slopes: SlopeParams::default(),
        }
    }

    /// Flat ground, then a face of 69.5 degrees that slips.
    fn that_slips() -> Self {
        Self {
            points: &[(-40.0, 0.0), (4.0, 0.0), (44.0, 106.99)],
            creases: &[4.0],
            slopes: SlopeParams::default(),
        }
    }

    fn world(&self) -> CollisionWorld {
        let mut points = Vec::new();
        let mut triangles = Vec::new();
        for pair in self.points.windows(2) {
            let [(d0, y0), (d1, y1)] = [pair[0], pair[1]];
            let base = points.len() as u32;
            points.extend([
                Vec3::new(-100.0, y0, -d0),
                Vec3::new(100.0, y0, -d0),
                Vec3::new(100.0, y1, -d1),
                Vec3::new(-100.0, y1, -d1),
            ]);
            triangles.push([base, base + 1, base + 2]);
            triangles.push([base, base + 2, base + 3]);
        }
        CollisionWorld::from_triangles_for_test(points, triangles)
    }
}

/// Client and host over one course, and all their reconciles so far.
struct Run {
    name: &'static str,
    course: Course,
    h: LoopbackHarness,
    worst: f32,
    corrections: usize,
    /// Where the client stood after each tick it sent, to place replay windows.
    track: Vec<(u32, f32)>,
    spanned: Vec<bool>,
    states: Vec<MovementStateKind>,
}

impl Run {
    fn new(name: &'static str, course: Course) -> Self {
        let mut h = LoopbackHarness::new(light_link());
        h.world = course.world();
        let mut desc = player_descriptor();
        desc.shared.slopes = course.slopes.clone();
        h.host_registry
            .set_component(h.host_pawn, PlayerMovementComponent::from_descriptor(&desc))
            .unwrap();
        h.descriptors[0].movement = Some(desc);
        h.step_until_predicting(&idle_command());
        Self {
            name,
            spanned: vec![false; course.creases.len()],
            course,
            h,
            worst: 0.0,
            corrections: 0,
            track: Vec::new(),
            states: Vec::new(),
        }
    }

    fn client(&self) -> &PlayerMovementComponent {
        self.h
            .client_registry
            .get_component(self.h.client_pawn.expect("armed"))
            .expect("client pawn movement")
    }

    /// Step once and return where the client stands along the course.
    fn step(&mut self, command: &SimCommand) -> f32 {
        self.h.step(command);
        for correction in self.h.latest_local_corrections.iter().copied() {
            self.worst = self.worst.max(correction);
            self.corrections += 1;
        }
        let sent = self.h.last_sent_client_tick.expect("sent this step");
        let along = -self.h.client_position().expect("the client is armed").z;
        self.track.push((sent, along));
        for (acked, last) in &self.h.latest_reconcile_windows {
            let at = |tick: Option<u32>| {
                self.track
                    .iter()
                    .find(|(sent, _)| Some(*sent) == tick)
                    .map(|(_, along)| *along)
            };
            if let (Some(from), Some(to)) = (at(*acked), at(*last)) {
                for (seen, crease) in self.spanned.iter_mut().zip(self.course.creases) {
                    *seen |= from.min(to) < *crease && *crease < from.max(to);
                }
            }
        }
        let state = self.client().movement_state.kind();
        if self.states.last() != Some(&state) {
            self.states.push(state);
        }
        along
    }

    fn assert_never_corrected(&self) {
        let (name, worst) = (self.name, self.worst);
        assert!(
            self.spanned.iter().all(|seen| *seen),
            "{name}: a replay spans every change of face, {:?}",
            self.spanned
        );
        assert!(
            self.corrections >= 20,
            "{name}: {} reconciles ran",
            self.corrections
        );
        assert!(
            worst <= NO_CORRECTION_M,
            "{name}: every correction must be at most {NO_CORRECTION_M} m; worst {worst}"
        );
    }
}

/// Run `course` until past its last crease under `command_at`, given the tick,
/// and assert client and host never disagree. Returns the states predicted.
fn cross(
    name: &'static str,
    course: Course,
    command_at: impl Fn(u32) -> SimCommand,
) -> Vec<MovementStateKind> {
    let end = course.creases.last().expect("a crease") + 4.0;
    let mut run = Run::new(name, course);
    let crossed = (0..900).any(|tick| run.step(&command_at(tick)) > end);
    assert!(
        crossed,
        "{name}: the client crossed the course, at {:?}",
        run.track.last()
    );
    run.assert_never_corrected();
    run.states
}

fn command(edit: impl FnOnce(&mut crate::movement::MovementInput)) -> SimCommand {
    let mut command = forward_command(false);
    edit(&mut command.movement);
    command
}

const COURSES: [fn() -> Course; 2] = [Course::climbed_at_full_speed, Course::past_the_climb_angle];

#[test]
fn a_client_walking_running_or_crouching_over_ramps_is_never_corrected() {
    for course in COURSES {
        cross("walk", course(), |_| command(|_| {}));
        cross("run", course(), |_| command(|input| input.running = true));
        let states = cross("crouch", course(), |_| {
            command(|input| input.crouch_intent = true)
        });
        assert!(states.contains(&MovementStateKind::Crouch), "{states:?}");
    }
}

#[test]
fn a_client_jumping_dashing_or_sliding_over_ramps_is_never_corrected() {
    for course in COURSES {
        cross("jump", course(), |tick| {
            command(|input| {
                input.running = true;
                input.jump_pressed = tick % 25 == 0;
            })
        });
        let states = cross("dash", course(), |tick| {
            command(|input| input.dash_pressed = tick % 20 == 0)
        });
        assert!(states.contains(&MovementStateKind::Dash), "{states:?}");
        let states = cross("slide", course(), |tick| {
            command(|input| {
                input.running = true;
                input.crouch_intent = tick % 60 > 30;
            })
        });
        assert!(states.contains(&MovementStateKind::Slide), "{states:?}");
    }
}

#[test]
fn a_client_slipping_down_a_face_is_never_corrected() {
    let mut run = Run::new("slip", Course::that_slips());
    let running = command(|input| input.running = true);
    let highest = (0..180).map(|_| run.step(&running)).fold(0.0, f32::max);
    assert!(highest > 4.5, "the run-up carries onto the face: {highest}");
    let from = run.track.last().expect("stepped").1;
    for tick in 0..240 {
        // Held uphill, then idle, then hopping and dashing at the face.
        let to = run.step(&match tick {
            0..60 => running.clone(),
            60..120 => idle_command(),
            _ => command(|input| {
                input.jump_pressed = tick % 60 == 0;
                input.dash_pressed = tick % 60 == 45;
            }),
        });
        if tick == 119 {
            assert!(to < from - 0.2, "it slips from {from} to {to}");
        }
    }
    assert!(run.states.contains(&MovementStateKind::Dash));
    run.assert_never_corrected();
}

// The host keeps a resized pawn's feet in place. The client learns the new size
// from the tuning and the new height from the next record.
#[test]
fn a_reload_that_resizes_the_capsule_leaves_client_and_host_agreeing() {
    for (what, radius, half_height) in [
        ("taller", 0.4, 1.1),
        ("shorter", 0.4, 0.6),
        ("wider", 0.6, 0.8),
    ] {
        for crouched in [false, true] {
            let label = format!("{what}, crouched {crouched}");
            let mut run = Run::new("reload", Course::climbed_at_full_speed());
            let mut held = idle_command();
            held.movement.crouch_intent = crouched;
            for _ in 0..40 {
                run.step(&held);
            }
            let old = run.h.descriptors.clone();
            let capsule = &mut run.h.descriptors[0].movement.as_mut().unwrap().capsule;
            capsule.radius = radius;
            capsule.half_height = half_height;
            let plan = plan_descriptor_refresh(&old, &run.h.descriptors, &run.h.host_registry);
            let applied = apply_descriptor_refresh_plan(&plan, &mut run.h.host_registry).unwrap();
            assert_eq!(applied.changed_movement_entities, [run.h.host_pawn]);
            run.h.host_send_tuning_if_changed();
            let mut installs = run.h.client_tuning_installs;
            for _ in 0..40 {
                run.step(&held);
                if run.h.client_tuning_installs != installs {
                    installs = run.h.client_tuning_installs;
                    run.h.client_rebuild_movement_from_installed_tuning();
                }
            }
            assert_eq!(run.client().capsule.radius, radius, "{label}");
            let feet = run.h.host_position().y
                - run.client().capsule.half_height
                - run.client().capsule.radius;
            assert!(feet.abs() < 0.03, "{label}: feet at {feet}");
            let apart = run.h.position_error();
            assert!(apart <= NO_CORRECTION_M, "{label}: {apart} m apart");
            run.worst = 0.0;
            for _ in 0..30 {
                run.step(&forward_command(false));
            }
            assert!(
                run.worst <= NO_CORRECTION_M,
                "{label}: corrected by {} m after it settled",
                run.worst
            );
        }
    }
}
