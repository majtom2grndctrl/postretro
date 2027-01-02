// The launch point of a remote player's projectile and where its seed pass
// runs in the frame.
// See: context/plans/done/coop--remote-presentation-timeline/research.md
// §Emergence offset (O48, O50, O57)

use glam::{Quat, Vec3};
use postretro_entities::components::mesh::MeshComponent;
use postretro_entities::{EntityRegistry, Transform};
use postretro_foundation::PoseInputs;
use postretro_netcode::LaunchShooter;

use super::*;

fn shooter(
    registry: &mut EntityRegistry,
    position: Vec3,
    yaw: f32,
    pose_inputs: Option<PoseInputs>,
) -> postretro_entities::EntityId {
    let id = registry.spawn(Transform {
        position,
        rotation: Quat::from_rotation_y(yaw),
        ..Transform::default()
    });
    let mut mesh = MeshComponent::stateless("models/pawn.glb".into());
    mesh.pose_inputs = pose_inputs;
    registry.set_component(id, mesh).unwrap();
    id
}

/// The launch point composed by hand: eye, then 0.5 m forward, 0.25 m right
/// and 0.3 m down in the aim frame.
fn expected(position: Vec3, eye_height: f32, yaw: f32, pitch: f32) -> Vec3 {
    let forward = Vec3::new(
        -yaw.sin() * pitch.cos(),
        pitch.sin(),
        -yaw.cos() * pitch.cos(),
    );
    let right = forward.cross(Vec3::Y).normalize();
    let up = right.cross(forward);
    position + Vec3::Y * eye_height + forward * 0.5 + right * 0.25 - up * 0.3
}

// AC 17b (O48, O50): the launch point is the drawn eye (presented pose plus the
// drawn eye height) plus the held-gun offset in the drawn aim frame: yaw from
// the presented rotation, pitch from the drawn pose inputs; the travel heading
// and the pose inputs' own yaw never steer it.
#[test]
fn launch_point_is_the_drawn_eye_plus_the_held_gun_offset_in_the_drawn_aim_frame() {
    let mut registry = EntityRegistry::new();
    let position = Vec3::new(3.0, 0.0, -2.0);
    let (yaw, pitch) = (0.7, -0.4);
    let inputs = PoseInputs {
        aim_pitch: pitch,
        aim_yaw: -2.0,
        heading_yaw: 2.5,
        ..PoseInputs::default()
    };
    let id = shooter(&mut registry, position, yaw, Some(inputs));
    let launch = |registry: &EntityRegistry, eye_height| {
        drawn_launch_point(
            registry,
            LaunchShooter {
                entity: id,
                eye_height,
            },
        )
        .unwrap()
    };
    let standing = launch(&registry, 1.6);
    assert!(
        standing.distance(expected(position, 1.6, yaw, pitch)) < 1.0e-5,
        "{standing:?}"
    );
    let crouched = launch(&registry, 1.0);
    assert!(crouched.distance(expected(position, 1.0, yaw, pitch)) < 1.0e-5);

    // Level aim when the avatar carries no pose inputs.
    let level = shooter(&mut registry, position, yaw, None);
    let point = drawn_launch_point(
        &registry,
        LaunchShooter {
            entity: level,
            eye_height: 1.6,
        },
    )
    .unwrap();
    assert!(point.distance(expected(position, 1.6, yaw, 0.0)) < 1.0e-5);

    // The presented pose, not the gameplay one, places it.
    let presented = Transform {
        position: position + Vec3::X * 2.0,
        rotation: Quat::from_rotation_y(yaw),
        ..Transform::default()
    };
    registry.set_presentation_transform(id, presented).unwrap();
    let moved = launch(&registry, 1.6);
    assert!(moved.distance(expected(position + Vec3::X * 2.0, 1.6, yaw, pitch)) < 1.0e-5);

    // An undrawn shooter has no launch point.
    registry.set_drawn(id, false).unwrap();
    assert!(
        drawn_launch_point(
            &registry,
            LaunchShooter {
                entity: id,
                eye_height: 1.6
            }
        )
        .is_none()
    );
}

// Regression: a shooter aiming straight up or down put the held gun's right
// offset on world +X whichever way it faced, since the vertical aim alone
// carries no yaw.
#[test]
fn vertical_aim_keeps_the_held_gun_on_the_shooters_own_right() {
    let mut registry = EntityRegistry::new();
    // (yaw, the shooter's right): facing +X, then facing -Z.
    let facings = [(-std::f32::consts::FRAC_PI_2, Vec3::Z), (0.0, Vec3::X)];
    for pitch in [std::f32::consts::FRAC_PI_2, -std::f32::consts::FRAC_PI_2] {
        for (yaw, right) in facings {
            let inputs = PoseInputs {
                aim_pitch: pitch,
                ..PoseInputs::default()
            };
            let id = shooter(&mut registry, Vec3::ZERO, yaw, Some(inputs));
            let point = drawn_launch_point(
                &registry,
                LaunchShooter {
                    entity: id,
                    eye_height: 1.6,
                },
            )
            .unwrap();
            let from_eye = point - Vec3::Y * 1.6;
            assert!(
                (from_eye.dot(right) - 0.25).abs() < 1.0e-2,
                "yaw {yaw}, pitch {pitch}: {from_eye:?} off the shooter's right {right:?}"
            );
            assert!(
                (from_eye.y - 0.5 * pitch.signum()).abs() < 1.0e-2,
                "forward along the vertical aim"
            );
        }
    }
}

// AC 17e (O57): the seed pass runs once a frame, after the host presents its
// clients' pawns and the client writes its avatars' pose inputs, and before
// ghosts link, so it reads this frame's drawn shooter and ghosts read its
// offset.
#[test]
fn seed_pass_runs_after_avatar_presentation_and_before_ghost_links() {
    let redraw = crate::frame_loop::source::redraw_in_execution_order();
    let position = |call: &str| {
        assert_eq!(redraw.matches(call).count(), 1, "{call} runs once a frame");
        redraw.find(call).unwrap()
    };
    let seed = position("app.seed_emergence_offsets(");
    assert!(position("app.host_present_client_pawns(") < seed);
    assert!(position("app.update_client_presentation_pose_inputs(") < seed);
    let ghosts = position("app.update_ghost_links(");
    assert!(seed < ghosts);
    // Regression: an item hidden from this machine's player this frame kept a
    // ghost for one frame more.
    assert!(position("app.withhold_hidden_items(") < ghosts);
}
