// Weapon descriptor and placement fixtures shared by first-person weapon tests.
// See: context/lib/testing_guide.md

use postretro_foundation::WeaponPlacementDescriptor;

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
            muzzle_offset: None,
            resource: None,
            lower_ms: 0,
            raise_ms: 0,
            block_during_reload: None,
            damage_type: None,
            modes: Vec::new(),
            default_mode: None,
            mode_switch_ms: 0,
        }),
        touchable: None,
        mesh: None,
        health: None,
        behavior: None,
        equipment: None,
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
