// The eye a capture looks from, down to its bits: the player's own view for
// each state of the pawn, and the override that names the same view.
// See: context/lib/movement.md §1, §6 · context/lib/rendering_pipeline.md §7.8

use glam::Quat;
use postretro_entities::components::health::HealthComponent;
use postretro_entities::data_descriptors::HealthDescriptor;
use postretro_entities::{EntityId, Transform};
use postretro_foundation::{GroundRef, PlayerMovementComponent};
use serde_json::json;

use super::*;
use crate::camera::{PITCH_LIMIT, RenderCamera};
use crate::frame_timing::{EyeBody, EyeMover, InterpolableState, present_eye};
use crate::observability::driver::camera_aim_at;
use crate::observability::{
    CommandEntry, build_player_summary, parse_runspec, to_deterministic_json,
};

const AT: Vec3 = Vec3::new(3.25, -1.5, 7.1);
const RESOLUTION: [u32; 2] = [1280, 720];
/// Off both axes. Its yaw and pitch survive degrees, and its yaw a rotation,
/// bit for bit.
const AIM: [f32; 3] = [-3.0, -1.0, -4.0];

/// The local pawn at [`AT`], turned by `rotation`.
fn pawn_facing(rotation: Quat) -> (EntityRegistry, EntityId) {
    let mut registry = EntityRegistry::new();
    let pawn = registry.spawn(Transform {
        position: AT,
        rotation,
        scale: Vec3::ONE,
    });
    let descriptor = crate::tests::minimal_player_descriptor();
    registry
        .set_component(pawn, PlayerMovementComponent::from_descriptor(&descriptor))
        .unwrap();
    registry.mark_local_player_pawn(pawn).unwrap();
    (registry, pawn)
}

fn edit_movement(
    registry: &mut EntityRegistry,
    pawn: EntityId,
    edit: impl FnOnce(&mut PlayerMovementComponent),
) {
    let mut movement = registry
        .get_component::<PlayerMovementComponent>(pawn)
        .unwrap()
        .clone();
    edit(&mut movement);
    registry.set_component(pawn, movement).unwrap();
}

fn eye_height(registry: &EntityRegistry, pawn: EntityId) -> f32 {
    registry
        .get_component::<PlayerMovementComponent>(pawn)
        .unwrap()
        .capsule
        .eye_height
}

fn frame(pose: CapturePose, resolution: [u32; 2]) -> CaptureFrame {
    CaptureFrame {
        tick: 0,
        output: "a.png".into(),
        resolution,
        pose,
    }
}

fn player_view() -> CaptureFrame {
    frame(CapturePose::PlayerView { viewmodel: false }, RESOLUTION)
}

fn player_camera(registry: &EntityRegistry, aim_pitch: f32) -> RenderCamera {
    capture_eye(&player_view(), registry, aim_pitch)
        .expect("a local pawn")
        .camera
}

fn bits(camera: &RenderCamera) -> Vec<u32> {
    let RenderCamera {
        eye_position,
        forward,
        view_matrix,
        view_projection,
    } = camera;
    eye_position
        .to_array()
        .into_iter()
        .chain(forward.to_array())
        .chain(view_matrix.to_cols_array())
        .chain(view_projection.to_cols_array())
        .map(f32::to_bits)
        .collect()
}

fn commands(aims: &[(u32, [f32; 3])]) -> Vec<CommandEntry> {
    let entries: Vec<_> = aims
        .iter()
        .map(|(tick, direction)| {
            json!({ "tick": tick, "aim": { "origin": [0.0, 0.0, 0.0], "direction": direction } })
        })
        .collect();
    let runspec = json!({ "map": "level.prl", "ticks": 9, "commands": entries });
    parse_runspec(&runspec.to_string())
        .expect("the runspec parses")
        .commands
}

// Row 26: a reader who adds the eye height to the dump, and turns the angles to
// degrees, names the player's own view exactly.
#[test]
fn player_view_equals_the_override_a_dump_describes() {
    let commands = commands(&[(2, AIM)]);
    let (pitch, yaw) = camera_aim_at(&commands, 8);
    assert!(yaw != 0.0 && pitch != 0.0, "off both axes");
    let (registry, pawn) = pawn_facing(Quat::from_rotation_y(yaw));
    let summary = build_player_summary(&registry, yaw).expect("a local pawn");
    let dump: serde_json::Value =
        serde_json::from_str(&to_deterministic_json(&summary).unwrap()).unwrap();
    let number = |value: &serde_json::Value| value.as_f64().expect("a number") as f32;
    let [x, y, z] = [0_usize, 1, 2].map(|axis| number(&dump["position"][axis]));
    // Through JSON text, with no `fov_deg`.
    let camera = json!({
        "position": [x, y + eye_height(&registry, pawn), z],
        "yaw_deg": number(&dump["facing_yaw"]).to_degrees(),
        "pitch_deg": pitch.to_degrees(),
    });
    let pose = serde_json::from_str(&camera.to_string()).expect("the camera parses");
    let pose = CapturePose::Override(pose);

    for resolution in [RESOLUTION, [64, 64], [16, 1024]] {
        let own = frame(CapturePose::PlayerView { viewmodel: false }, resolution);
        let own = capture_eye(&own, &registry, pitch).expect("a local pawn");
        let named = capture_eye(&frame(pose.clone(), resolution), &registry, 0.0)
            .expect("an override needs no pawn");
        assert_eq!(bits(&own.camera), bits(&named.camera), "{resolution:?}");
        assert_eq!(own.camera_right, named.camera_right);
    }
}

#[test]
fn player_view_equals_the_windowed_camera_without_view_feel() {
    let (registry, pawn) = pawn_facing(Quat::from_rotation_y(0.5));
    let eye = AT + Vec3::Y * eye_height(&registry, pawn);
    let (yaw, _, _) = Quat::from_rotation_y(0.5).to_euler(glam::EulerRot::YXZ);
    let windowed = RenderCamera::new(eye, 1280.0 / 720.0, yaw, 0.3, 0.0, Vec3::ZERO, 0.0);
    assert_eq!(bits(&player_camera(&registry, 0.3)), bits(&windowed));
}

// P13: a capture at tick N reads the aim tick N - 1 applied.
#[test]
fn player_view_ignores_an_aim_its_own_tick_carries() {
    const N: u32 = 5;
    let camera_at_n = |second: u32| {
        let commands = commands(&[(1, AIM), (second, [1.0, 2.0, 0.5])]);
        let (pitch, yaw) = camera_aim_at(&commands, N - 1);
        let (registry, _) = pawn_facing(Quat::from_rotation_y(yaw));
        bits(&player_camera(&registry, pitch))
    };
    assert_eq!(camera_at_n(N), camera_at_n(N + 1));
    assert_ne!(camera_at_n(N), camera_at_n(N - 1), "an applied aim shows");
}

#[test]
fn player_view_before_any_tick_faces_the_spawn_and_looks_level() {
    // A spawn point may pitch the pawn it places; the view starts level.
    let spawn = Quat::from_euler(glam::EulerRot::YXZ, 1.2, 0.4, 0.0);
    let forward = player_camera(&pawn_facing(spawn).0, 0.0).forward;
    let level = Vec3::new(-1.2_f32.sin(), 0.0, -1.2_f32.cos());
    assert!((forward - level).length() < 1.0e-5, "{forward}");
}

#[test]
fn player_view_faces_where_a_teleporter_turned_the_pawn() {
    let (pitch, aimed) = camera_aim_at(&commands(&[(0, AIM)]), 0);
    let turned = aimed + 1.5;
    let forward = player_camera(&pawn_facing(Quat::from_rotation_y(turned)).0, pitch).forward;
    let expected = Vec3::new(
        -turned.sin() * pitch.cos(),
        pitch.sin(),
        -turned.cos() * pitch.cos(),
    );
    assert!((forward - expected).length() < 1.0e-5, "{forward}");
}

#[test]
fn player_view_stops_short_of_vertical_as_the_look_does() {
    let (registry, _) = pawn_facing(Quat::IDENTITY);
    let straight_up = player_camera(&registry, std::f32::consts::FRAC_PI_2);
    assert_eq!(
        bits(&straight_up),
        bits(&player_camera(&registry, PITCH_LIMIT))
    );
    assert!(straight_up.view_matrix.is_finite());
}

#[test]
fn player_view_follows_the_live_eye_height() {
    let (mut registry, pawn) = pawn_facing(Quat::IDENTITY);
    let standing = player_camera(&registry, 0.0).eye_position;
    assert_eq!(standing, AT + Vec3::Y * eye_height(&registry, pawn));
    // Part-way down, as a crouch or a downed body eases it.
    edit_movement(&mut registry, pawn, |movement| {
        movement.capsule.eye_height = 0.3;
    });
    let lowered = player_camera(&registry, 0.0).eye_position;
    assert_eq!(lowered, AT + Vec3::Y * 0.3);
}

#[test]
fn player_view_on_a_mover_is_where_play_ends_the_tick() {
    const MOVER: u32 = 4;
    let (mut registry, pawn) = pawn_facing(Quat::from_rotation_y(0.7));
    edit_movement(&mut registry, pawn, |movement| {
        movement.ground = GroundRef::Mover(MOVER);
    });
    let deck = |position, yaw| Transform {
        position,
        rotation: Quat::from_rotation_y(yaw),
        scale: Vec3::ONE,
    };
    let (before, after) = (
        deck(AT - Vec3::Y, 0.1),
        deck(AT - Vec3::Y + Vec3::X * 0.2, 0.2),
    );
    let entity = registry.spawn(before);
    let height = Vec3::Y * eye_height(&registry, pawn);
    let endpoint = |centre: Vec3, pose| {
        InterpolableState::following(
            centre + height,
            EyeBody {
                centre,
                offset: Vec3::ZERO,
                mover: Some(EyeMover {
                    mover_id: MOVER,
                    entity,
                    pose,
                }),
            },
        )
    };
    let played = present_eye(
        &endpoint(AT - Vec3::X * 0.2, before),
        &endpoint(AT, after),
        1.0,
        |_| Some(after),
    );
    assert!(played.riding.is_some());
    let held = player_camera(&registry, 0.0).eye_position;
    assert!(
        (played.eye - held).length() < 1.0e-4,
        "{} {held}",
        played.eye
    );
}

#[test]
fn player_view_outlives_its_pawns_health_but_not_the_pawn() {
    let (mut registry, pawn) = pawn_facing(Quat::from_rotation_y(0.7));
    let alive = bits(&player_camera(&registry, 0.2));
    let mut health = HealthComponent::from_descriptor(&HealthDescriptor {
        max: 10.0,
        ..Default::default()
    });
    health.current = 0.0;
    registry.set_component(pawn, health).unwrap();
    assert_eq!(bits(&player_camera(&registry, 0.2)), alive);

    registry.despawn(pawn).unwrap();
    let refused = capture_eye(&player_view(), &registry, 0.2).err();
    assert_eq!(refused, Some(NoLocalPawn));
    let pose = serde_json::from_value(json!({
        "position": [0.0, 0.0, 0.0], "yaw_deg": 0.0, "pitch_deg": 0.0
    }))
    .expect("the camera parses");
    let posed = frame(CapturePose::Override(pose), RESOLUTION);
    assert!(capture_eye(&posed, &registry, 0.2).is_ok());
}
