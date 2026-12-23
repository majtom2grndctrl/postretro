// The seam between body spacing and the near-camera dissolve: a camera pressed into
// a body stays outside the band where that body's mesh would dissolve. This crate
// is the first to see both.
// See: context/lib/movement.md §6 (Body spacing) · context/lib/rendering_pipeline.md §9

use glam::Vec3;
use postretro_foundation::PlayerMovementComponent;
use postretro_physics::collision::{CollisionWorld, SKIN_DISTANCE};
use postretro_physics::movement::body_spacing::{BodyKind, NearBodies, SpacedBody};
use postretro_physics::movement::{MovementInput, tick_with_immersion_and_armed};
use postretro_render_cpu::near_dissolve::NEAR_DISSOLVE_WHOLE;

pub(crate) const PLAYER_RADIUS: f32 = 0.2;
const NPC_RADIUS: f32 = 0.35;
/// How far a mesh reaches ahead of its capsule centre at rest, metres, measured
/// upright: the player rigs, and an NPC as deep as its capsule. Enemies that
/// lean are measured in their own clips (`enemy_spacing_surface_tests`).
const PLAYER_TORSO_DEPTH: f32 = 0.19;
const NPC_TORSO_DEPTH: f32 = 0.36;

/// The nearest a player gets to `other` by walking into it while it holds, as with
/// its back to a wall: ground distance from the camera to its centre.
pub(crate) fn nearest_press(other: SpacedBody) -> f32 {
    let world = CollisionWorld::from_triangles_for_test(
        vec![
            Vec3::new(-50.0, 0.0, -50.0),
            Vec3::new(50.0, 0.0, -50.0),
            Vec3::new(50.0, 0.0, 50.0),
            Vec3::new(-50.0, 0.0, 50.0),
        ],
        vec![[0, 2, 1], [0, 3, 2]],
    );
    let mut descriptor = crate::mod_digest::tests::movement_descriptor();
    descriptor.capsule.radius = PLAYER_RADIUS;
    let mut component = PlayerMovementComponent::from_descriptor(&descriptor);
    let half_extent = descriptor.capsule.half_height + PLAYER_RADIUS;
    let mut position = Vec3::new(0.0, half_extent + SKIN_DISTANCE, 0.0);
    // Yaw 0 has +X on the right.
    let input = MovementInput {
        wish_dir: glam::Vec2::X,
        jump_pressed: false,
        dash_pressed: false,
        running: true,
        crouch_intent: false,
        facing_yaw: 0.0,
        facing_pitch: 0.0,
        use_pressed: false,
        drop_pressed: false,
    };
    let mut nearest = f32::INFINITY;
    for _ in 0..120 {
        let reader = SpacedBody {
            centre: position,
            radius: PLAYER_RADIUS,
            half_extent,
            kind: BodyKind::Player,
        };
        let bodies = NearBodies::nearest(0, &reader, [(1, other)]);
        (position, _, _) = tick_with_immersion_and_armed(
            &mut component,
            &input,
            &world,
            postretro_collision::EnvironmentView::level_only(-20.0),
            1.0 / 60.0,
            position,
            bodies.as_slice(),
            |_| false,
        );
        nearest = nearest.min(other.centre.x - position.x);
    }
    nearest
}

#[test]
fn a_camera_pressed_into_a_body_stays_outside_its_dissolve_band() {
    for (kind, radius, torso) in [
        (BodyKind::Npc, NPC_RADIUS, NPC_TORSO_DEPTH),
        (BodyKind::Player, PLAYER_RADIUS, PLAYER_TORSO_DEPTH),
    ] {
        let nearest = nearest_press(SpacedBody {
            centre: Vec3::new(2.0, 1.0, 0.0),
            radius,
            half_extent: 0.9,
            kind,
        });
        assert!(nearest < 1.0, "{kind:?}: never reached, at {nearest} m");
        let depth = nearest - torso;
        assert!(
            depth >= NEAR_DISSOLVE_WHOLE,
            "{kind:?}: a torso {depth} m from the camera dissolves"
        );
    }
}
