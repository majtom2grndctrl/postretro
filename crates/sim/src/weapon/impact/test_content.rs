// Mod content for the impact tests: bodies, weapons, surfaces and effects.
// See: context/lib/testing_guide.md §4 (Test fixtures)

use postretro_entities::{DataRegistry, EntityTypeDescriptor};
use postretro_foundation::{
    DrawRange, HealthDescriptor, ImpactBlock, ImpactResponse, ParticleBlend, ParticleEffect,
    ParticleEffectRegistry, ParticleLayer, SurfaceDescriptor, SurfaceRegistry, WeaponDescriptor,
    WeaponImpactBlock, WeaponImpactThrow,
};
use serde_json::json;

/// A block throwing `any`, and each damage type's own; `None` throws nothing.
pub(super) fn block(any: Option<&str>, by_type: &[(&str, Option<&str>)]) -> ImpactBlock {
    let response = |effect: Option<&str>| ImpactResponse {
        particles: effect.map(str::to_owned),
    };
    ImpactBlock {
        any: response(any),
        by_damage_type: by_type
            .iter()
            .map(|&(name, effect)| (name.to_owned(), response(effect)))
            .collect(),
    }
}

/// `name` covers every texture that starts with it.
pub(super) fn surface(name: &str, impact: ImpactBlock) -> SurfaceDescriptor {
    SurfaceDescriptor {
        name: name.to_owned(),
        textures: vec![name.to_owned()],
        impact,
    }
}

fn entity(name: &str) -> EntityTypeDescriptor {
    EntityTypeDescriptor {
        canonical_name: Some(name.to_owned()),
        ghost: false,
        faction: None,
        tolerance: None,
        inventory: None,
        light: None,
        emitter: None,
        npc_movement: None,
        movement: None,
        weapon: None,
        weapon_speed: None,
        touchable: None,
        mesh: None,
        health: None,
        behavior: None,
        life_states: None,
        equipment: None,
        arms: None,
    }
}

pub(super) fn body(name: &str, impact: Option<ImpactBlock>) -> EntityTypeDescriptor {
    EntityTypeDescriptor {
        health: Some(HealthDescriptor {
            max: 10.0,
            impact,
            ..HealthDescriptor::default()
        }),
        ..entity(name)
    }
}

pub(super) fn weapon(name: &str, particles: Option<WeaponImpactThrow>) -> EntityTypeDescriptor {
    let mut weapon: WeaponDescriptor = serde_json::from_value(json!({
        "damage": 10.0,
        "range": 20.0,
        "resolution": "hitscan",
        "primary": { "trigger": "press", "recoveryMs": 100.0, "steps": [{ "kind": "shot" }] },
    }))
    .unwrap();
    weapon.impact = particles.map(|particles| WeaponImpactBlock { particles });
    EntityTypeDescriptor {
        weapon: Some(weapon),
        ..entity(name)
    }
}

/// Four pieces to a throw, whose sprite is the effect's own name.
pub(super) fn effect(name: &str) -> ParticleEffect {
    ParticleEffect {
        name: name.to_owned(),
        layers: [ParticleLayer {
            burst: [4, 4],
            speed: DrawRange::new(1.0, 3.0),
            spread_degrees: 60.0,
            ..ParticleLayer::new(ParticleBlend::Additive, name, DrawRange::fixed(1000.0))
        }]
        .into(),
    }
}

pub(super) fn content(
    surfaces: Vec<SurfaceDescriptor>,
    entities: Vec<EntityTypeDescriptor>,
    effects: &[&str],
) -> DataRegistry {
    let mut data = DataRegistry::new();
    data.replace_surfaces(SurfaceRegistry::new(surfaces));
    data.replace_particles(ParticleEffectRegistry::new(
        effects.iter().map(|name| effect(name)).collect(),
    ));
    for entity in entities {
        data.upsert_entity_type(entity);
    }
    data
}
