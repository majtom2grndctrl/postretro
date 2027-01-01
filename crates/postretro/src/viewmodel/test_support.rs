// Weapon descriptor, placement, clip and eye fixtures shared by first-person weapon
// tests.
// See: context/lib/testing_guide.md

use glam::Vec3;
use postretro_entities::components::mesh::ActionClip;
use postretro_foundation::WeaponPlacementDescriptor;
use postretro_model::skeleton::AnimationClip;

use crate::frame_eye::FrameEye;

pub(crate) fn weapon_viewmodel_descriptor(
    canonical_name: &str,
    viewmodel: Option<&str>,
    placement: Option<WeaponPlacementDescriptor>,
) -> postretro_entities::EntityTypeDescriptor {
    postretro_entities::EntityTypeDescriptor {
        life_states: None,
        ghost: false,
        faction: None,
        tolerance: None,
        canonical_name: Some(canonical_name.to_owned()),
        inventory: None,
        light: None,
        emitter: None,
        npc_movement: None,
        movement: None,
        weapon: Some(postretro_foundation::WeaponDescriptor {
            secondary_route: None,
            sounds: None,
            knockback: None,
            damage: 1.0,
            pellet_count: 1,
            spread_degrees: 0.0,
            bloom_per_shot_degrees: 0.0,
            bloom_max_degrees: 0.0,
            bloom_decay_degrees_per_second: 0.0,
            bloom_decay_delay_ms: 0.0,
            movement_spread_degrees: 0.0,
            spread_vertical_bias: 0.0,
            range: 1.0,
            primary: postretro_foundation::WeaponActivationDescriptor::single(
                postretro_foundation::ActivationTrigger::Press,
                1.0,
            ),
            secondary: None,
            resolution: postretro_foundation::ResolutionMode::Hitscan,
            projectile: None,
            splash: None,
            credit_source: None,
            viewmodel: viewmodel.map(str::to_owned),
            placement,
            viewmodel_motion: None,
            quick_melee: Default::default(),
            clips: None,
            glow: None,
            impact: None,
            muzzle_offset: None,
            ammo: None,
            heat: None,
            lower_ms: 0,
            raise_ms: 0,
            block_during_reload: None,
            damage_type: None,
            modes: Vec::new(),
            default_mode: None,
            mode_switch_ms: 0,
        }),
        weapon_speed: None,
        touchable: None,
        mesh: None,
        health: None,
        behavior: None,
        equipment: None,
        arms: None,
    }
}

pub(crate) fn placement(right: f32, up: f32, forward: f32, yaw: f32) -> WeaponPlacementDescriptor {
    WeaponPlacementDescriptor {
        offset: postretro_foundation::PlacementOffset { right, up, forward },
        rotation: postretro_foundation::PlacementRotation {
            yaw,
            ..Default::default()
        },
    }
}

pub(crate) fn frame_eye(
    eye_offset: Vec3,
    roll: f32,
    yaw_offset: f32,
    pitch_offset: f32,
) -> FrameEye {
    FrameEye {
        camera: crate::camera::RenderCamera::new(
            Vec3::new(6.0, 2.0, 4.0),
            16.0 / 9.0,
            0.4,
            -0.2,
            roll,
            eye_offset,
            0.0,
        ),
        camera_right: crate::camera_right_for_yaw(0.4),
        eye_offset,
        roll,
        yaw_offset,
        pitch_offset,
    }
}

/// An eye that bobs, sways and rolls, and a weapon held askew.
pub(crate) fn swaying_eye() -> (FrameEye, WeaponPlacementDescriptor) {
    let eye = frame_eye(Vec3::new(0.03, -0.05, 0.02), 0.1, 0.2, -0.3);
    let mut placement = placement(0.3, -0.2, 0.6, 40.0);
    placement.rotation.pitch = -25.0;
    placement.rotation.roll = 30.0;
    (eye, placement)
}

/// The one of `clips` named `name`, `time` seconds in.
pub(crate) fn clip_at(clips: &[AnimationClip], name: &str, time: f32) -> ActionClip {
    ActionClip {
        clip_index: clips.iter().position(|clip| clip.name == name).unwrap(),
        time,
        looping: false,
    }
}
