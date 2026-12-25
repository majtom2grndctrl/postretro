// NPC perception past see-through surfaces: a surface's sight rule decides sight, its shot rule the
// shot line beside it, and both end on one loss grace.
// See: context/lib/entity_model.md §7c

use super::*;
use crate::collision::MovingBody;
use crate::collision::moving::CombinedCollisionWorld;
use crate::collision::test_surfaces::{
    SeeThroughRules, SurfaceRule, SurfacedLevel, TextureSurface, fence, glass,
};
use crate::perception::{LOS_GRACE_TICKS, LosGrace, TargetPerceptionQuery, perceive_target};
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
        let world = CombinedCollisionWorld::static_only(&world, MovingBody::Nobody);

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

#[test]
fn shot_line_closes_on_the_tick_sight_would_at_an_opaque_wall() {
    // (surface, sight stays, the shot line stays)
    for (surface, sees, passes) in [
        (fence(), true, true),
        (glass(), true, false),
        (TextureSurface::Opaque, false, false),
    ] {
        let mut registry = EntityRegistry::new();
        let position = Vec3::new(5.0, 0.0, 0.0);
        let target = TargetPawn {
            entity: spawn_player(&mut registry, position),
            position,
            life: 0,
        };
        let enemy = registry.spawn(Transform::default());
        let open = CollisionWorld::new();
        let blocked = SurfacedLevel::default()
            .with_pane(Vec3::X, 2.5, 0.1, surface)
            .build();
        let mut grace = LosGrace::default();
        let mut perceive = |world: &CollisionWorld| {
            let perceived = perceive_target(
                &registry,
                &mut grace,
                TargetPerceptionQuery {
                    enemy,
                    enemy_position: Vec3::ZERO,
                    target,
                    nav_graph: None,
                    collision_world: Some(&CombinedCollisionWorld::static_only(
                        world,
                        MovingBody::Nobody,
                    )),
                    fresh: None,
                    span: 1,
                },
            )
            .expect("a player has an aim point");
            (perceived.visible, perceived.shot_line_clear)
        };

        assert_eq!(
            perceive(&blocked),
            (sees, passes),
            "{surface:?}: no grace before a first clear line"
        );
        assert_eq!(perceive(&open), (true, true));
        for tick in 0..LOS_GRACE_TICKS {
            assert_eq!(
                perceive(&blocked),
                (true, true),
                "{surface:?}: tick {tick} of the grace"
            );
        }
        assert_eq!(
            perceive(&blocked),
            (sees, passes),
            "{surface:?}: the grace ends for both verdicts on one tick"
        );
    }
}
