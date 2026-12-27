// What a peer throws for a burst, by a small mod's content, and the wall and body
// the thrown-effect tests shoot at.
// See: context/lib/entity_model.md §8

use postretro_entities::DataRegistry;
use postretro_foundation::{
    DrawRange, HealthDescriptor, ImpactBlock, ImpactParticleRequest, ImpactResponse, ParticleBlend,
    ParticleDirection, ParticleEffect, ParticleEffectRegistry, ParticleLayer, SurfaceDescriptor,
    SurfaceRegistry, WeaponImpactBlock, WeaponImpactThrow,
};
use postretro_sim::particle_pool::ParticlePool;

use super::struck_body_tests::{BODY, facing_a_body};
use super::*;
use crate::collision::CollisionWorld;
use crate::weapon::{ImpactEffects, LevelSurfaces, drain_impact_effects};

/// The level's textures. No surface claims the first.
const TEXTURES: [&str; 2] = ["tile_01", "walls/moss_01"];
pub(super) const TILE: u16 = 0;
pub(super) const MOSS: u16 = 1;
/// Each throws one particle along the shot, of a sprite with its name.
const EFFECTS: [&str; 6] = ["grit", "spores", "scorch", "gore", "arc", "ash"];
/// Throws one particle of each of [`WAYS`].
pub(super) const THREE_WAYS: &str = "three ways";
/// Sprites, each named after the way its layer leaves.
pub(super) const WAYS: [(&str, ParticleDirection); 3] = [
    ("shot", ParticleDirection::Shot),
    ("reflect", ParticleDirection::Reflect),
    ("normal", ParticleDirection::Normal),
];

/// One particle a burst threw.
pub(super) struct Throw {
    /// Its sprite, which names its effect, or its layer of [`THREE_WAYS`].
    pub(super) sprite: String,
    /// The unit way it left.
    pub(super) way: Vec3,
    /// The throwing peer's own tick.
    pub(super) tick: u64,
}

/// A block throwing `any`, and `shock` for that damage type.
pub(super) fn block(any: Option<&str>, shock: Option<&str>) -> ImpactBlock {
    ImpactBlock {
        any: ImpactResponse {
            particles: any.map(str::to_owned),
        },
        by_damage_type: shock
            .map(|effect| ("shock".to_owned(), ImpactBlock::throwing(effect).any))
            .into_iter()
            .collect(),
    }
}

/// `watched`'s mod where moss answers a hit with `moss`, the target with `body`
/// and every weapon brings `weapons`. An unclaimed texture throws grit.
pub(super) fn content(
    watched: &Watched,
    moss: ImpactBlock,
    body: ImpactBlock,
    weapons: Option<WeaponImpactThrow>,
) -> DataRegistry {
    let mut data = DataRegistry::new();
    let mut effects: Vec<_> = EFFECTS
        .into_iter()
        .map(|name| effect(name, &[(name, ParticleDirection::Shot)]))
        .collect();
    effects.push(effect(THREE_WAYS, &WAYS));
    data.replace_particles(ParticleEffectRegistry::new(effects));
    data.replace_surfaces(SurfaceRegistry::new(vec![SurfaceDescriptor {
        name: "moss".to_owned(),
        textures: vec!["moss".to_owned()],
        impact: moss,
    }]));
    data.impact_defaults.surface = Some(block(Some("grit"), None));
    for mut entity in watched.fixture.client_descriptors().to_vec() {
        if entity.canonical_name.as_deref() == Some(BODY) {
            entity.health = Some(HealthDescriptor {
                impact: Some(body.clone()),
                ..HealthDescriptor::default()
            });
        }
        if let Some(weapon) = &mut entity.weapon {
            weapon.impact = weapons
                .clone()
                .map(|particles| WeaponImpactBlock { particles });
        }
        data.upsert_entity_type(entity);
    }
    data
}

/// Have the weapon `name` alone add `effect` to what it strikes.
pub(super) fn adds(data: &mut DataRegistry, name: Option<&str>, effect: &str) {
    let mut entities = data.entities.iter_mut();
    let entity = entities.find(|entity| entity.canonical_name.as_deref() == name);
    entity.unwrap().weapon.as_mut().unwrap().impact = Some(WeaponImpactBlock {
        particles: WeaponImpactThrow::Add(effect.to_owned()),
    });
}

/// `name`, throwing one particle for each of `layers`, a sprite and its way.
fn effect(name: &str, layers: &[(&str, ParticleDirection)]) -> ParticleEffect {
    let layers = layers.iter().map(|&(sprite, direction)| ParticleLayer {
        burst: [1, 1],
        direction,
        speed: DrawRange::fixed(1.0),
        ..ParticleLayer::new(ParticleBlend::Additive, sprite, DrawRange::fixed(4000.0))
    });
    ParticleEffect {
        name: name.to_owned(),
        layers: layers.collect(),
    }
}

/// What `burst` throws on a peer with `data` and `doors`, in order.
pub(super) fn throws(
    level: &CollisionWorld,
    doors: &[MoverCollider],
    data: &DataRegistry,
    burst: &ImpactParticleRequest,
) -> Vec<Throw> {
    let mut registry = EntityRegistry::new();
    registry.push_impact_particle_request(burst.clone());
    let mut pool = ParticlePool::new();
    let mut sprites: Vec<String> = Vec::new();
    drain_impact_effects(
        &mut registry,
        &mut pool,
        &mut Vec::new(),
        ImpactEffects {
            data,
            surfaces: &LevelSurfaces::resolve(TEXTURES, &data.surfaces),
            level,
            movers: doors,
            poses: &crate::collision::moving::EMPTY_MOVER_POSES,
        },
        |sprite| {
            sprites.push(sprite.to_owned());
            Some(sprites.len() - 1)
        },
    );
    pool.iter()
        .map(|particle| Throw {
            sprite: sprites[particle.collection].clone(),
            way: particle.velocity,
            tick: burst.tick,
        })
        .collect()
}

/// The effects `burst` throws, by [`throws`].
pub(super) fn thrown(
    level: &CollisionWorld,
    doors: &[MoverCollider],
    data: &DataRegistry,
    burst: &ImpactParticleRequest,
) -> String {
    let throws = throws(level, doors, data, burst);
    let names: Vec<_> = throws.into_iter().map(|throw| throw.sprite).collect();
    names.join("+")
}

/// `cast`'s shooter before a wall wearing `wall`, or before the target alone.
pub(super) fn facing(cast: Cast, wall: Option<u16>) -> Watched {
    let mut watched = facing_a_body(cast, false, LinkConfig::perfect());
    if let Some(texture) = wall {
        let level = &mut watched.fixture.world;
        *level = walled(level, texture, 0.0);
    }
    watched
}

/// `level`'s floor, with a wall across the shot in front of the target, `slant`
/// metres nearer the shooter for each metre to the right.
pub(super) fn walled(level: &CollisionWorld, texture: u16, slant: f32) -> CollisionWorld {
    let eye = Vec3::new(0.0, 0.5, 0.0);
    let below = crate::collision::cast_ray(level, eye, Vec3::NEG_Y, 10.0).expect("a floor");
    let floor = eye.y - below.time_of_impact;
    let (left, right) = (-3.0 - 10.0 * slant, -3.0 + 10.0 * slant);
    CollisionWorld::from_textured_triangles_for_test(
        vec![
            Vec3::new(-100.0, floor, -100.0),
            Vec3::new(100.0, floor, -100.0),
            Vec3::new(100.0, floor, 100.0),
            Vec3::new(-100.0, floor, 100.0),
            Vec3::new(-10.0, floor, left),
            Vec3::new(10.0, floor, right),
            Vec3::new(10.0, 10.0, right),
            Vec3::new(-10.0, 10.0, left),
        ],
        vec![[0, 1, 2], [0, 2, 3], [4, 5, 6], [4, 6, 7]],
        vec![TILE, TILE, texture, texture],
        TEXTURES.map(str::to_owned).to_vec(),
    )
}
