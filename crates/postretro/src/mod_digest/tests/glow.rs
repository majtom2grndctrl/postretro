// Tests: a peer whose glow differs is never demoted by the mod digest.

use super::*;
use postretro_entities::components::mesh::{AnimationState, InterruptPolicy};
use postretro_foundation::{
    FalloffKind, GLOW_WHITE, GlowDescriptor, GlowLevel, ProjectileBodyVisual, ProjectileDescriptor,
    ProjectileLight, ProjectileVisual, WeaponGlowDescriptor,
};

// The digest hashes no entity descriptor today, so this cannot fail yet. It
// guards against descriptors joining the recipe with their glow.
#[test]
fn digest_ignores_every_glow_and_follow_glow() {
    let digest_with = |glow: Option<GlowDescriptor>, follow_glow: bool| {
        let mut entities: Vec<EntityTypeDescriptor> = entity_descriptor_edits()
            .into_iter()
            .filter(|(field, _)| ["weapon", "presentation"].contains(field))
            .map(|(_, entity)| entity)
            .collect();
        let mut meshes = 0;
        let mut weapons = 0;
        for entity in &mut entities {
            if let Some(mesh) = &mut entity.mesh {
                meshes += 1;
                mesh.glow = glow.clone();
                mesh.animations = HashMap::from([(
                    "idle".to_string(),
                    AnimationState {
                        clip: "idle".to_string(),
                        looping: true,
                        crossfade_ms: 0.0,
                        interrupt: InterruptPolicy::Smooth,
                        travel_speed: None,
                        max_playback_rate: None,
                        scale_with_speed: true,
                        playback_rate: None,
                        clip_index: None,
                        glow: glow.clone(),
                    },
                )]);
            }
            if let Some(weapon) = &mut entity.weapon {
                weapons += 1;
                weapon.glow = glow.clone().map(WeaponGlowDescriptor::Plain);
                weapon.resolution = postretro_entities::ResolutionMode::Projectile;
                weapon.projectile = Some(ProjectileDescriptor {
                    speed: 30.0,
                    radius: 0.1,
                    lifetime_ms: 2_000.0,
                    visual: ProjectileVisual {
                        body: ProjectileBodyVisual::Model {
                            model: "models/rocket.glb".to_string(),
                            glow: glow.clone(),
                        },
                        trail: None,
                        light: Some(ProjectileLight {
                            color: [1.0, 0.5, 0.2],
                            intensity: 2.0,
                            falloff_range: 6.0,
                            falloff_model: FalloffKind::Linear,
                            follow_glow,
                        }),
                        impact_light: None,
                    },
                    ghost: false,
                });
            }
        }
        assert!(meshes > 0 && weapons > 0, "the fixtures hold both");
        let mut manifest = manifest();
        manifest.entities = entities;
        manifest_digest(&manifest)
    };
    let glow = Some(GlowDescriptor::Steady(GlowLevel {
        strength: 2.0,
        color: GLOW_WHITE,
    }));
    let baseline = digest_with(None, false);
    assert_eq!(baseline, digest_with(glow.clone(), false), "glow");
    assert_eq!(baseline, digest_with(glow, true), "followGlow");
}
