// The billboard `SpriteInstance` a live particle or projectile body draws as,
// and a body's flipbook age.
// See: context/lib/entity_model.md §8 · context/lib/rendering_pipeline.md §7.4

use glam::Vec3;
use postretro_entities::components::projectile::ProjectileComponent;
use postretro_entities::components::sprite_visual::SpriteVisual;
use postretro_entities::provenance::{DescriptorProvenance, DescriptorSpawnPath};
use postretro_entities::registry::{EntityId, EntityRegistry};
use postretro_render_cpu::smoke::SpriteInstance;
use postretro_sim::particle_pool::ParticleView;

use super::sheet::SpriteArt;

/// A gameplay projectile's flipbook age: its flight age while an authored
/// cadence advances it, else 0 (a static body).
pub(super) fn gameplay_sprite_age(projectile: &ProjectileComponent) -> f32 {
    if projectile.flipbook_active {
        projectile.elapsed_flight_age
    } else {
        0.0
    }
}

/// A projectile display copy's flipbook age at `presentation_tick`, the host
/// simulation epoch its fixed spawn tick counts from.
pub(super) fn presentation_sprite_age(
    registry: &EntityRegistry,
    id: EntityId,
    presentation_tick: f64,
) -> f32 {
    registry
        .projectile_presentation_age(id)
        .ok()
        .filter(|timing| timing.flipbook_active)
        .map(|timing| {
            ((presentation_tick - f64::from(timing.spawn_tick)).max(0.0) as f32)
                * crate::frame_timing::TICK_DURATION.as_secs_f32()
        })
        .unwrap_or(0.0)
}

/// A projectile body's billboard and flipbook age, exactly as the billboard
/// pass draws it: a gameplay projectile's, or a projectile display copy's
/// (presentation provenance, no gameplay state). `None` for every other
/// entity, so a bare `SpriteVisual` is never a billboard body.
pub(crate) fn projectile_sprite_body(
    registry: &EntityRegistry,
    id: EntityId,
    presentation_tick: f64,
) -> Option<(&SpriteVisual, f32)> {
    let visual = registry.get_component::<SpriteVisual>(id).ok()?;
    if let Ok(projectile) = registry.get_component::<ProjectileComponent>(id) {
        return Some((visual, gameplay_sprite_age(projectile)));
    }
    let provenance = registry.get_component::<DescriptorProvenance>(id).ok()?;
    (provenance.spawn_path == DescriptorSpawnPath::ProjectilePresentation).then(|| {
        (
            visual,
            presentation_sprite_age(registry, id, presentation_tick),
        )
    })
}

/// A particle's own place in the order its pixels leave in. Mixed from its frame
/// draw, which also picks a random frame: taken as it is, particles showing one
/// frame would all fade alike.
fn noise_seed(particle: &ParticleView) -> f32 {
    let mixed = particle.frame_draw.to_bits().wrapping_mul(0x9E37_79B9);
    (mixed >> 16) as f32 / 65536.0
}

/// `particle` as it draws now, `size` metres across, showing `art`. One drawn as
/// a streak has no turn of its own, moving or not.
pub(super) fn particle_sprite(
    particle: &ParticleView,
    size: f32,
    art: &SpriteArt,
) -> SpriteInstance {
    SpriteInstance {
        position: particle.position,
        size,
        rotation: if particle.stretch > 0.0 {
            0.0
        } else {
            particle.rotation
        },
        opacity: particle.opacity,
        color: particle.color,
        emissive: particle.emissive,
        frame: art.particle_frame(particle),
        stretch: particle.velocity * particle.stretch,
        scatter_bias: particle.scatter_bias,
        pixel_look: particle.pixel_look,
        noise_seed: noise_seed(particle),
    }
}

/// A projectile body at `position` and flipbook age `age`, showing `art` in its
/// own colours: the body's tint is not drawn.
pub(super) fn body_sprite(
    position: Vec3,
    visual: &SpriteVisual,
    age: f32,
    art: &SpriteArt,
) -> SpriteInstance {
    SpriteInstance {
        rotation: visual.rotation,
        opacity: visual.opacity,
        emissive: art.body_emissive,
        frame: art.body_frame(age),
        ..SpriteInstance::plain(position, visual.size)
    }
}
