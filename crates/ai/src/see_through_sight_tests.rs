// NPC sight past see-through surfaces: a surface's sight rule decides, never its shot rule.
// See: context/lib/entity_model.md §7c

use super::*;
use crate::collision::moving::CombinedCollisionWorld;
use crate::collision::test_surfaces::{
    SeeThroughRules, SurfaceRule, SurfacedLevel, TextureSurface, fence, glass,
};
use crate::targeting::TargetPawn;

#[test]
fn npc_sees_a_player_past_the_surfaces_that_pass_sight() {
    let stopping_fence = TextureSurface::Cutout(SeeThroughRules {
        shots: SurfaceRule::Stop,
        ..SeeThroughRules::CUTOUT_DEFAULT
    });
    let blind_glass = TextureSurface::Translucent(SeeThroughRules {
        sight: SurfaceRule::Stop,
        ..SeeThroughRules::TRANSLUCENT_DEFAULT
    });
    for (surface, sees) in [
        (fence(), true),
        (glass(), true),
        (stopping_fence, true),
        (blind_glass, false),
        (TextureSurface::Opaque, false),
    ] {
        let mut registry = EntityRegistry::new();
        let position = Vec3::new(5.0, 0.0, 0.0);
        let entity = spawn_player(&mut registry, position);
        let world = SurfacedLevel::default()
            .with_pane(Vec3::X, 2.5, 0.1, surface)
            .build();
        let world = CombinedCollisionWorld::static_only(&world);

        let seen = perception::raw_target_perception(
            &registry,
            Vec3::Y * 0.5,
            TargetPawn {
                entity,
                position,
                life: 0,
            },
            Some(&world),
        )
        .expect("a player has an aim point");

        assert_eq!(seen.visible, sees, "{surface:?}");
    }
}
