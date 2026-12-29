// What a manifest declares about how hits look, drained together because the
// damage types judge all of it.
// See: context/lib/scripting.md §2

use super::*;
use postretro_foundation::defense::DefenseVocabulary;

/// A manifest's `particles`, `surfaces` and `impact`.
pub(crate) struct HitDeclarations {
    pub particles: ParticleEffectRegistry,
    pub surfaces: SurfaceRegistry,
    pub impact_defaults: ImpactDefaults,
}

impl HitDeclarations {
    /// Drain them from a QuickJS manifest, once `vocabulary` is known. A
    /// `byDamageType` row that names a type it lacks drops with a warning, here
    /// and in the `health.impact` of `entities`. Errors only on a VM failure.
    pub(crate) fn drain_js<'js>(
        ctx: &Ctx<'js>,
        obj: &Object<'js>,
        scope: &str,
        vocabulary: &DefenseVocabulary,
        entities: &mut [EntityTypeDescriptor],
    ) -> Result<Self, DescriptorError> {
        let mut drained = Self {
            particles: drain_particles_js(ctx, obj, scope)?,
            surfaces: drain_surfaces_js(ctx, obj, scope)?,
            impact_defaults: drain_impact_defaults_js(ctx, obj, scope)?,
        };
        drained.drop_unregistered_types(scope, vocabulary, entities);
        Ok(drained)
    }

    /// The Luau twin of [`Self::drain_js`].
    pub(crate) fn drain_lua(
        table: &Table,
        scope: &str,
        vocabulary: &DefenseVocabulary,
        entities: &mut [EntityTypeDescriptor],
    ) -> Result<Self, DescriptorError> {
        let mut drained = Self {
            particles: drain_particles_lua(table, scope)?,
            surfaces: drain_surfaces_lua(table, scope)?,
            impact_defaults: drain_impact_defaults_lua(table, scope)?,
        };
        drained.drop_unregistered_types(scope, vocabulary, entities);
        Ok(drained)
    }

    fn drop_unregistered_types(
        &mut self,
        scope: &str,
        vocabulary: &DefenseVocabulary,
        entities: &mut [EntityTypeDescriptor],
    ) {
        let is_registered = |name: &str| vocabulary.type_index(name).is_some();
        self.surfaces.drop_unregistered_types(scope, is_registered);
        let defaults = [
            ("impact.surface", &mut self.impact_defaults.surface),
            ("impact.body", &mut self.impact_defaults.body),
        ];
        for (at, block) in defaults {
            if let Some(block) = block {
                block.drop_unregistered_types(scope, at, is_registered);
            }
        }
        for (index, entity) in entities.iter_mut().enumerate() {
            let impact = entity
                .health
                .as_mut()
                .and_then(|health| health.impact.as_mut());
            if let Some(block) = impact {
                let at = format!("entities[{index}].components.health.impact");
                block.drop_unregistered_types(scope, &at, is_registered);
            }
        }
    }
}
