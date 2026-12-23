// Every dev enemy, in its own looping clips, against a player pressed into it:
// its head and torso must draw whole. An enemy that leans past its navigation
// capsule needs a `spacingRadius`, and this is what says so.
// See: context/lib/movement.md §6 (Body spacing)

use glam::{Mat4, Vec3};
use postretro_model::anim::{Loop, sample_clip_looped};
use postretro_model::gltf_loader::{LoadedModel, SocketBinding, load_model};
use postretro_physics::movement::body_spacing::{BodyKind, SpacedBody, min_body_distance};
use postretro_render_cpu::near_dissolve::NEAR_DISSOLVE_WHOLE;

use super::fluids_swim_surface_tests::{dev_content, dev_manifest};
use crate::press_camera_tests::{PLAYER_RADIUS, nearest_press};

/// The agent radius `prl-build` bakes for a map that sets none.
const NAV_AGENT_RADIUS: f32 = 0.4;
/// The dev player's eye above its feet, metres: the capsule's 1.0 m and 0.5 m.
const EYE_HEIGHT: f32 = 1.5;
const ASPECT: f32 = 16.0 / 9.0;
/// Clip time between sampled poses, seconds.
const POSE_STEP: f32 = 0.1;

/// Which joints belong to an arm: everything under the upper arm, two joints
/// above each hand socket. A swinging arm may reach the camera; that is what
/// the dissolve is for.
fn arm_joints(model: &LoadedModel) -> Vec<bool> {
    let joints = &model.skeleton.joints;
    let mut arm = vec![false; joints.len()];
    for socket in ["hand_l", "hand_r"] {
        let Some(&SocketBinding::SkinnedJoint(hand)) = model.sockets.get(socket) else {
            panic!("`{socket}` binds to no joint");
        };
        let upper = joints[hand]
            .parent
            .and_then(|forearm| joints[forearm].parent)
            .expect("an upper arm above the hand");
        arm[upper] = true;
    }
    // Joints are stored parent first.
    for index in 0..joints.len() {
        arm[index] |= joints[index].parent.is_some_and(|parent| arm[parent]);
    }
    arm
}

/// The view depth of the nearest head or torso vertex on screen for a camera
/// `distance` from the model's centre, facing it from any side, level or 30° up
/// or down. A camera turned aside brings it nearer the view plane. `None` when no such vertex is on screen.
fn nearest_drawn_depth(body: &[Vec3], distance: f32) -> Option<f32> {
    let half_width = (crate::camera::HFOV / 2.0).tan();
    let half_height = half_width / ASPECT;
    let mut nearest: Option<f32> = None;
    for side in 0..24 {
        let (sin, cos) = (side as f32 * std::f32::consts::TAU / 24.0).sin_cos();
        let outward = Vec3::new(sin, 0.0, cos);
        let eye = outward * distance + Vec3::Y * EYE_HEIGHT;
        for pitch in [-30.0_f32, 0.0, 30.0] {
            let (rise, level) = pitch.to_radians().sin_cos();
            let forward = Vec3::Y * rise - outward * level;
            let right = forward.cross(Vec3::Y).normalize();
            let up = right.cross(forward);
            for vertex in body {
                let offset = *vertex - eye;
                let depth = offset.dot(forward);
                if depth > 0.0
                    && offset.dot(right).abs() < depth * half_width
                    && offset.dot(up).abs() < depth * half_height
                    && nearest.is_none_or(|nearest| depth < nearest)
                {
                    nearest = Some(depth);
                }
            }
        }
    }
    nearest
}

#[test]
fn a_player_pressed_into_any_dev_enemy_sees_its_head_and_torso_whole() {
    let manifest = dev_manifest();
    let mut measured = Vec::new();
    let mut failures = Vec::new();
    for entity in &manifest.entities {
        let (Some(behavior), Some(mesh)) = (&entity.behavior, &entity.mesh) else {
            continue;
        };
        let name = entity.canonical_name.as_deref().unwrap_or("<unnamed>");
        let model = load_model(&dev_content().join(&mesh.model)).expect("the dev model loads");
        // Only a humanoid has a face to press into.
        if !model.sockets.contains_key("hand_l") || !model.sockets.contains_key("hand_r") {
            continue;
        }
        let spacing = behavior.ai.spacing_radius.unwrap_or(0.0);
        let radius = spacing.max(NAV_AGENT_RADIUS);
        let distance = nearest_press(SpacedBody {
            centre: Vec3::new(3.0, 1.0, 0.0),
            radius,
            half_extent: 0.9,
            kind: BodyKind::Npc,
        });
        assert!(
            distance <= min_body_distance(PLAYER_RADIUS, radius),
            "{name}: the player never pressed in, {distance} m"
        );

        let arm = arm_joints(&model);
        let mut clips: Vec<&str> = mesh
            .animations
            .values()
            .filter(|state| state.looping)
            .map(|state| state.clip.as_str())
            .collect();
        clips.sort_unstable();
        clips.dedup();
        let mut palette = Vec::new();
        for clip_name in clips {
            let clip = model
                .clips
                .iter()
                .find(|clip| clip.name == clip_name)
                .unwrap_or_else(|| panic!("{name}: no clip `{clip_name}`"));
            let mut nearest = f32::INFINITY;
            for step in 0..=(clip.duration / POSE_STEP) as usize {
                let time = step as f32 * POSE_STEP;
                sample_clip_looped(clip, &model.skeleton, time, Loop::Wrap, &mut palette);
                let bones: Vec<Mat4> = palette
                    .iter()
                    .map(|bone| Mat4::from_cols_array_2d(&bone.matrix))
                    .collect();
                let body: Vec<Vec3> = model
                    .mesh
                    .vertices
                    .iter()
                    .filter(|vertex| {
                        let heaviest = (0..4).max_by_key(|&slot| vertex.weights[slot]).unwrap();
                        !arm[usize::from(vertex.joints[heaviest])]
                    })
                    .map(|vertex| {
                        let rest = Vec3::from(vertex.position);
                        (0..4)
                            .map(|slot| {
                                let bone = bones[usize::from(vertex.joints[slot])];
                                bone.transform_point3(rest) * f32::from(vertex.weights[slot])
                            })
                            .sum::<Vec3>()
                            / vertex.weights.iter().map(|&w| f32::from(w)).sum::<f32>()
                    })
                    .collect();
                nearest =
                    nearest.min(nearest_drawn_depth(&body, distance).unwrap_or(f32::INFINITY));
            }
            assert!(nearest.is_finite(), "{name} `{clip_name}`: never on screen");
            println!("[EnemySpacing] {name} `{clip_name}`: {nearest:.3} m at {distance:.3} m");
            if nearest < NEAR_DISSOLVE_WHOLE {
                failures.push(format!(
                    "`{name}` in `{clip_name}`: head or torso {nearest:.3} m from a camera \
                     {distance:.3} m from its centre; give it a larger `spacingRadius`"
                ));
            }
        }
        measured.push(name.to_string());
    }
    for name in [
        "reference_enemy",
        "cannon_brute",
        "shadow_hunter",
        "limitator",
    ] {
        assert!(
            measured.iter().any(|seen| seen == name),
            "{name} was not measured: {measured:?}"
        );
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
