// Per-frame collection of pool particles and projectile bodies into the main
// view's and the planar mirror's instance bytes.
// See: context/lib/rendering_pipeline.md §7.3a, §7.4

use postretro_entities::components::sprite_visual::SpriteVisual;
use postretro_entities::provenance::DescriptorSpawnPath;
use postretro_entities::registry::{ComponentKind, ComponentValue, EntityRegistry, Transform};
use postretro_foundation::ParticleBlend;
use postretro_level_loader::LevelWorld;
use postretro_render_cpu::planar_reflection::MirrorCamera;
use postretro_sim::particle_pool::ParticlePool;
use postretro_visibility::{Frustum, VisibleCells};

use super::ParticleRenderCollector;
use super::culling::{MirrorParticleCull, quad_outside_frustum};
use super::pack::{gameplay_sprite_age, pack_sprite_instance, presentation_sprite_age};

/// Metres across for a layer that keeps its art's own size, until the pixel
/// grid says what that is.
const ART_SIZE: f32 = 0.125;

impl ParticleRenderCollector {
    #[cfg(test)]
    pub(crate) fn collect(
        &mut self,
        registry: &EntityRegistry,
        particles: &ParticlePool,
        world: Option<&LevelWorld>,
        visible: &VisibleCells,
    ) {
        self.collect_at_tick(registry, particles, world, visible, 0.0, None);
    }

    /// The main view alone, as a frame with no mirror view collects.
    #[cfg(test)]
    pub(crate) fn collect_at_tick(
        &mut self,
        registry: &EntityRegistry,
        particles: &ParticlePool,
        world: Option<&LevelWorld>,
        visible: &VisibleCells,
        presentation_tick: f64,
        frustum: Option<&Frustum>,
    ) {
        self.collect_views_at_tick(
            registry,
            particles,
            world,
            visible,
            presentation_tick,
            frustum,
            None,
        );
    }

    /// This frame's billboards for the main view and, given `mirror`'s cells
    /// and camera, the planar mirror's, in one pass: each pool particle and
    /// projectile body is tested against both views, and its cell located at
    /// most once.
    ///
    /// The main view culls pool particles by `frustum`, the full camera
    /// frustum and never a narrowed portal frustum, before the exact
    /// own-position cell test against `visible`. The mirror culls them by its
    /// cropped cull frustum and water clip plane instead, then by its own
    /// cells. Projectile bodies take the cell test alone, in each view. The
    /// mirror packs into its own bytes, so the main view's match a frame with
    /// no mirror; with none, the mirror's are empty. Ghost billboards never
    /// enter the mirror (`rendering_pipeline.md` §7.3a Content).
    /// `presentation_tick` is the host simulation epoch, fractional on
    /// clients. Reuses retained buffers, so a warm frame allocates nothing.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn collect_views_at_tick(
        &mut self,
        registry: &EntityRegistry,
        particles: &ParticlePool,
        world: Option<&LevelWorld>,
        visible: &VisibleCells,
        presentation_tick: f64,
        frustum: Option<&Frustum>,
        mirror: Option<(&VisibleCells, &MirrorCamera)>,
    ) {
        for buffer in &mut self.buffers {
            buffer.clear();
        }
        self.cells.main.fill(visible, world);
        let mirror_cull = mirror.map(|(mirror_visible, camera)| {
            self.cells.mirror.fill(mirror_visible, world);
            MirrorParticleCull::new(camera)
        });

        for particle in particles.iter() {
            let (position, size) = (particle.position, particle.across(ART_SIZE));
            let main =
                !frustum.is_some_and(|frustum| quad_outside_frustum(position, size, frustum));
            let reflected = mirror_cull
                .as_ref()
                .is_some_and(|cull| !cull.rejects(position, size));
            if !main && !reflected {
                continue;
            }
            let Some(buffer) = self
                .buffers
                .get_mut(particle.collection)
                .filter(|buffer| buffer.registered)
            else {
                continue;
            };
            let (main, reflected) = self.cells.hold(world, position, main, reflected);
            let (own, mirrored) = match particle.blend {
                ParticleBlend::Additive => (&mut buffer.bytes, Some(&mut buffer.mirror_bytes)),
                // The mirror draws no cutout sprite yet.
                ParticleBlend::Cutout => (&mut buffer.cutout_bytes, None),
            };
            for bytes in [(main, Some(own)), (reflected, mirrored)]
                .into_iter()
                .filter_map(|(keep, bytes)| bytes.filter(|_| keep))
            {
                pack_sprite_instance(
                    position,
                    particle.age,
                    size,
                    particle.rotation,
                    particle.opacity,
                    bytes,
                );
            }
        }

        let reflect = mirror_cull.is_some();
        // Bodies read through the presentation surface, so an undrawn entity
        // packs no billboard. Billboards draw at `surface.transform`, the
        // unblended pose plus the emergence offset, on purpose.
        let surface = registry.presentation();
        // Gameplay projectiles remain individually addressed registry entities.
        for (id, value) in surface.iter_with_kind(ComponentKind::Projectile) {
            let ComponentValue::Projectile(projectile) = value else {
                continue;
            };
            let Ok(transform) = surface.transform(id) else {
                continue;
            };
            let Ok(visual) = registry.get_component::<SpriteVisual>(id) else {
                continue;
            };
            self.collect_sprite(
                &transform,
                visual,
                gameplay_sprite_age(projectile),
                world,
                reflect,
            );
        }

        // Provenance restricts this to replicated projectile display copies.
        for (id, value) in surface.iter_with_kind(ComponentKind::DescriptorProvenance) {
            let ComponentValue::DescriptorProvenance(provenance) = value else {
                continue;
            };
            if provenance.spawn_path != DescriptorSpawnPath::ProjectilePresentation
                || registry
                    .has_component_kind(id, ComponentKind::Projectile)
                    .unwrap_or(false)
            {
                continue;
            }
            let Ok(transform) = surface.transform(id) else {
                continue;
            };
            let Ok(visual) = registry.get_component::<SpriteVisual>(id) else {
                continue;
            };
            let age = presentation_sprite_age(registry, id, presentation_tick);
            self.collect_sprite(&transform, visual, age, world, reflect);
        }
    }

    /// Pack one projectile body into each view whose cells hold it; `reflect`
    /// says the mirror draws this frame.
    fn collect_sprite(
        &mut self,
        transform: &Transform,
        visual: &SpriteVisual,
        age: f32,
        world: Option<&LevelWorld>,
        reflect: bool,
    ) {
        let (main, reflected) = self.cells.hold(world, transform.position, true, reflect);
        if !main && !reflected {
            return;
        }
        let Some(index) = self.resolve_collection(&visual.collection) else {
            return;
        };
        let buffer = &mut self.buffers[index];
        for bytes in [
            (main, &mut buffer.bytes),
            (reflected, &mut buffer.mirror_bytes),
        ]
        .into_iter()
        .filter_map(|(keep, bytes)| keep.then_some(bytes))
        {
            pack_sprite_instance(
                transform.position,
                age,
                visual.size,
                visual.rotation,
                visual.opacity,
                bytes,
            );
        }
    }
}
