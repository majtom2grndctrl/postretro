//! Shared enemy-to-pawn perception endpoints, and debounced sight and shot-line
//! verdicts along them through static geometry and movers at the tick's pose.
//! See: context/lib/entity_model.md §7c.

use std::collections::HashMap;

use glam::Vec3;

use super::targeting::TargetPawn;
use crate::collision::StopRule;
use crate::collision::moving::CombinedCollisionWorld;
use crate::collision::shot_queries::line_of_sight_combined;
use crate::nav::NavGraph;
use postretro_entities::components::agent::AgentComponent;
use postretro_entities::components::brain::BrainComponent;
use postretro_entities::components::health::HealthComponent;
use postretro_entities::components::player_movement::PlayerMovementComponent;
use postretro_entities::{EntityId, EntityRegistry};

/// Fraction of the baked navigation-agent height used as an enemy eye when an
/// authored health hitbox does not define the exact top-center origin.
pub(super) const EYE_FACTOR: f32 = 0.9;

/// Ticks that a retained target remains visible after raw LOS is
/// first lost. This is host-only feel state; fresh acquisition never uses it.
pub(super) const LOS_GRACE_TICKS: u32 = 3;

/// Persistent state of one verdict for one enemy. The selected target is
/// retained beside the countdown so a grace window cannot leak from an old
/// target to a newly selected pawn.
#[derive(Debug, Clone, Copy)]
struct LosGraceState {
    target: EntityId,
    remaining_ticks: u32,
}

/// Every enemy's loss grace, one table per verdict. Both run one rule on one
/// clock, so a surface that stops shots alone closes the shot line on the tick
/// an opaque one there would have closed sight.
#[derive(Debug, Default)]
pub(super) struct LosGrace {
    sight: HashMap<EntityId, LosGraceState>,
    shot_line: HashMap<EntityId, LosGraceState>,
}

impl LosGrace {
    pub(super) fn remove(&mut self, enemy: EntityId) {
        self.sight.remove(&enemy);
        self.shot_line.remove(&enemy);
    }

    pub(super) fn retain(&mut self, keeps: impl Fn(EntityId) -> bool) {
        self.sight.retain(|enemy, _| keeps(*enemy));
        self.shot_line.retain(|enemy, _| keeps(*enemy));
    }
}

/// The debounced verdicts for one enemy's selected target in one AI compute
/// pass. Every LOS caller derives its endpoints through this module's shared
/// helpers rather than casting a second ray with slightly different points.
#[derive(Debug, Clone, Copy)]
pub(super) struct EnemyTargetPerception {
    pub(super) visible: bool,
    /// The same eye line passes shots, so an attack along it can land. Read
    /// only while `visible`: an unseen target is not attacked at all.
    pub(super) shot_line_clear: bool,
    /// Canonical shared enemy-eye and target-aim endpoints for this pair.
    /// Combat positioning receives them rather than deriving a second ray.
    pub(super) enemy_eye: Vec3,
    pub(super) target_aim: Vec3,
}

/// The undebounced LOS result computed while admitting a fresh target. The
/// selected candidate carries this into perception so acquisition and debounce
/// share one LOS ray on that tick.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct RawTargetPerception {
    pub(super) target: EntityId,
    pub(super) visible: bool,
    pub(super) enemy_eye: Vec3,
    pub(super) target_aim: Vec3,
}

/// Inputs that identify one enemy/selected-target perception query. The grace
/// table and registry stay separate because they are the mutable state and
/// shared entity source the query operates on.
pub(super) struct TargetPerceptionQuery<'a> {
    pub(super) enemy: EntityId,
    pub(super) enemy_position: Vec3,
    pub(super) target: TargetPawn,
    pub(super) nav_graph: Option<&'a NavGraph>,
    pub(super) collision_world: Option<&'a CombinedCollisionWorld<'a>>,
    pub(super) fresh: Option<RawTargetPerception>,
    /// Ticks since the enemy's last run: the grace window counts them all.
    pub(super) span: u32,
}

/// Derive the one enemy eye point used by LOS consumers. An authored health
/// hitbox is exact; otherwise the baked navigation-agent height supplies the
/// consistent fallback for every enemy on the map.
pub(super) fn enemy_eye(
    registry: &EntityRegistry,
    enemy: EntityId,
    position: Vec3,
    nav_graph: Option<&NavGraph>,
) -> Vec3 {
    if let Ok(health) = registry.get_component::<HealthComponent>(enemy)
        && let Some(hitbox) = health.hitbox
    {
        return position + hitbox.offset + Vec3::Y * hitbox.half_extents.y;
    }

    let agent_height = nav_graph.map_or(0.0, |graph| graph.agent_params().height);
    position + Vec3::Y * (EYE_FACTOR * agent_height)
}

/// Derive the selected pawn's one target-aim point from the transform snapshot
/// carried by targeting.
///
/// Player pawns retain their exact authored capsule-eye behavior. A
/// brain-bearing peer is also a targetable pawn, so it uses the same geometry
/// contract as an enemy eye: its authored health hitbox top-center is exact,
/// while a hitbox-less peer falls back to its own baked agent height. The
/// fallback deliberately requires `Brain` plus `Agent`; arbitrary props with
/// health or nav data never become aimable through this helper.
pub(super) fn target_aim(registry: &EntityRegistry, target: TargetPawn) -> Option<Vec3> {
    if let Ok(movement) = registry.get_component::<PlayerMovementComponent>(target.entity) {
        return Some(target.position + Vec3::Y * movement.capsule.eye_height);
    }

    registry
        .get_component::<BrainComponent>(target.entity)
        .ok()?;

    if let Ok(health) = registry.get_component::<HealthComponent>(target.entity)
        && let Some(hitbox) = health.hitbox
    {
        return Some(target.position + hitbox.offset + Vec3::Y * hitbox.half_extents.y);
    }

    let agent = registry
        .get_component::<AgentComponent>(target.entity)
        .ok()?;
    (agent.height.is_finite() && agent.height > 0.0)
        .then(|| target.position + Vec3::Y * (EYE_FACTOR * agent.height))
}

/// Whether the eye sees the aim point. A missing collision world is clear.
fn eye_sees_aim(eye: Vec3, aim: Vec3, world: Option<&CombinedCollisionWorld<'_>>) -> bool {
    world.is_none_or(|world| line_of_sight_combined(eye, aim, world, StopRule::Sight))
}

/// Whether shots pass along an eye line that sees. No cast where no surface of
/// the level or its movers tells the two apart. A missing collision world is
/// clear.
fn eye_line_passes_shots(eye: Vec3, aim: Vec3, world: Option<&CombinedCollisionWorld<'_>>) -> bool {
    world.is_none_or(|world| {
        !world.shots_and_sight_differ() || line_of_sight_combined(eye, aim, world, StopRule::Shots)
    })
}

/// Raw (undebounced) LOS for a fresh candidate, through static geometry and
/// movers at this tick's pose. This uses the same
/// canonical pawn-eye helper as selected-target perception; a missing aim point
/// fails candidacy rather than admitting a target the fire gate cannot describe.
/// A missing collision world remains clear, matching the selected-target path.
pub(super) fn raw_target_perception(
    registry: &EntityRegistry,
    enemy_eye: Vec3,
    target: TargetPawn,
    collision_world: Option<&CombinedCollisionWorld<'_>>,
) -> Option<RawTargetPerception> {
    let target_aim = target_aim(registry, target)?;
    Some(RawTargetPerception {
        target: target.entity,
        visible: eye_sees_aim(enemy_eye, target_aim, collision_world),
        enemy_eye,
        target_aim,
    })
}

/// Compute this tick's one enemy-to-selected-target perception result. A
/// missing collision world intentionally means clear sight, preserving
/// headless and no-world ticks from before LOS existed.
///
/// The shot line costs one more cast, and only on a tick the eye sees the
/// target, on a level where some surface, a mover's included, stops shots or
/// sight alone.
pub(super) fn perceive_target(
    registry: &EntityRegistry,
    grace: &mut LosGrace,
    query: TargetPerceptionQuery<'_>,
) -> Option<EnemyTargetPerception> {
    let TargetPerceptionQuery {
        enemy,
        enemy_position,
        target,
        nav_graph,
        collision_world,
        fresh,
        span,
    } = query;
    let raw = match fresh {
        Some(raw) if raw.target == target.entity => raw,
        _ => {
            let target_aim = match target_aim(registry, target) {
                Some(aim) => aim,
                None => {
                    grace.remove(enemy);
                    return None;
                }
            };
            let enemy_eye = enemy_eye(registry, enemy, enemy_position, nav_graph);
            RawTargetPerception {
                target: target.entity,
                visible: eye_sees_aim(enemy_eye, target_aim, collision_world),
                enemy_eye,
                target_aim,
            }
        }
    };
    let raw_shot_line =
        raw.visible && eye_line_passes_shots(raw.enemy_eye, raw.target_aim, collision_world);

    Some(EnemyTargetPerception {
        visible: debounce_los(&mut grace.sight, enemy, target.entity, raw.visible, span),
        shot_line_clear: debounce_los(
            &mut grace.shot_line,
            enemy,
            target.entity,
            raw_shot_line,
            span,
        ),
        enemy_eye: raw.enemy_eye,
        target_aim: raw.target_aim,
    })
}

/// The engine-floor fire gate's eye half. It intentionally has no graph or
/// cooldown dependency: the caller layers those gates around this one shared
/// verdict. A blocked shot line does not fail it: that attack is due and is
/// held where it would have started. The gun's near-path half runs at the
/// launch (`npc_launch::NpcShooter::decide`), which perception never reads.
pub(super) fn fire_gate(perception: Option<EnemyTargetPerception>) -> bool {
    perception.is_some_and(|perception| perception.visible)
}

/// The verdict holds clear for [`LOS_GRACE_TICKS`] ticks after the last clear
/// one, counted in elapsed ticks: a run `span` ticks after the previous one
/// spends `span` of the window, and closes it on the first run at or past it.
fn debounce_los(
    grace: &mut HashMap<EntityId, LosGraceState>,
    enemy: EntityId,
    target: EntityId,
    raw_visible: bool,
    span: u32,
) -> bool {
    if raw_visible {
        grace.insert(
            enemy,
            LosGraceState {
                target,
                remaining_ticks: LOS_GRACE_TICKS,
            },
        );
        return true;
    }

    // A span of 0 reads as one tick: a first run or restored state has no previous run.
    let span = span.max(1);
    let Some(state) = grace.get_mut(&enemy) else {
        return false;
    };
    if state.target != target {
        grace.remove(&enemy);
        return false;
    }
    if state.remaining_ticks < span {
        grace.remove(&enemy);
        return false;
    }

    state.remaining_ticks -= span;
    if state.remaining_ticks == 0 {
        grace.remove(&enemy);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::collision::MovingBody;
    use postretro_entities::EntityRegistry;

    #[test]
    fn display_hit_volume_does_not_supply_ai_eye_target_or_aim() {
        use postretro_entities::components::{health::Hitbox, hit_volume::HitVolumeComponent};
        let mut registry = EntityRegistry::new();
        let entity = registry.spawn(Default::default());
        registry
            .set_component(
                entity,
                HitVolumeComponent {
                    hitbox: Hitbox {
                        half_extents: Vec3::splat(20.0),
                        offset: Vec3::Y * 100.0,
                    },
                    on_pawn: false,
                },
            )
            .unwrap();
        let position = Vec3::new(1.0, 2.0, 3.0);
        assert_eq!(enemy_eye(&registry, entity, position, None), position);
        assert_eq!(
            target_aim(
                &registry,
                TargetPawn {
                    entity,
                    position,
                    life: 0,
                }
            ),
            None
        );
        assert!(crate::targeting::target_candidate(&registry, entity, Vec3::ZERO).is_none());
    }

    #[test]
    fn debounce_holds_exactly_the_configured_loss_grace_ticks() {
        let mut grace = HashMap::new();
        let mut registry = EntityRegistry::new();
        let enemy = registry.spawn(Default::default());
        let target = registry.spawn(Default::default());

        assert!(debounce_los(&mut grace, enemy, target, true, 1));
        for _ in 0..LOS_GRACE_TICKS {
            assert!(
                debounce_los(&mut grace, enemy, target, false, 1),
                "the previous clear verdict survives its grace window"
            );
        }
        assert!(
            !debounce_los(&mut grace, enemy, target, false, 1),
            "the first loss tick after grace closes the verdict"
        );
        assert!(grace.is_empty(), "expired state is pruned immediately");
    }

    // P18: the grace window counts elapsed ticks, so a run that spans several
    // closes it on the first run at or past its length, never earlier.
    #[test]
    fn debounce_grace_expires_on_the_first_run_at_or_past_it_at_any_span() {
        let mut registry = EntityRegistry::new();
        let enemy = registry.spawn(Default::default());
        let target = registry.spawn(Default::default());
        // (span of each losing run, verdicts expected)
        let cases: [(&[u32], &[bool]); 5] = [
            (&[30], &[false]),
            (&[1, 1, 1, 1], &[true, true, true, false]),
            (&[2, 2], &[true, false]),
            (&[3, 1], &[true, false]),
            (&[2, 1, 1], &[true, true, false]),
        ];
        for (spans, expected) in cases {
            let mut grace = HashMap::new();
            assert!(debounce_los(&mut grace, enemy, target, true, 1));
            let verdicts: Vec<bool> = spans
                .iter()
                .map(|&span| debounce_los(&mut grace, enemy, target, false, span))
                .collect();
            assert_eq!(verdicts, expected, "spans {spans:?}");
        }
    }

    #[test]
    fn debounce_does_not_carry_visibility_to_a_replaced_target() {
        let mut grace = HashMap::new();
        let mut registry = EntityRegistry::new();
        let enemy = registry.spawn(Default::default());
        let first_target = registry.spawn(Default::default());
        let second_target = registry.spawn(Default::default());

        assert!(debounce_los(&mut grace, enemy, first_target, true, 1));
        assert!(
            !debounce_los(&mut grace, enemy, second_target, false, 1),
            "a newly selected target has no inherited grace"
        );
        assert!(grace.is_empty(), "mismatched state is pruned");
    }

    #[test]
    fn fire_gate_projects_the_shared_perception_verdict() {
        // P4: the floor's fire gate consumes the same already-debounced scalar
        // that the brain-fact refresh receives from the AI compute pass.
        assert!(fire_gate(Some(EnemyTargetPerception {
            visible: true,
            shot_line_clear: true,
            enemy_eye: Vec3::ZERO,
            target_aim: Vec3::ZERO,
        })));
        assert!(!fire_gate(Some(EnemyTargetPerception {
            visible: false,
            shot_line_clear: false,
            enemy_eye: Vec3::ZERO,
            target_aim: Vec3::ZERO,
        })));
        assert!(
            !fire_gate(None),
            "no selected target cannot inherit visibility"
        );
    }

    #[test]
    fn fresh_perception_consumes_the_acquisition_verdict_without_recasting() {
        let mut grace = LosGrace::default();
        let mut registry = EntityRegistry::new();
        let enemy = registry.spawn(Default::default());
        let target = registry.spawn(Default::default());
        let raw = RawTargetPerception {
            target,
            visible: true,
            enemy_eye: Vec3::new(1.0, 2.0, 3.0),
            target_aim: Vec3::new(4.0, 5.0, 6.0),
        };

        // A fresh candidate already proved it carried an aim-point-capable
        // pawn component when the offer was built. Omitting every such
        // component here makes any fallback lookup fail, so this pins the
        // no-second-query handoff rather than LOS geometry.
        let perception = perceive_target(
            &registry,
            &mut grace,
            TargetPerceptionQuery {
                enemy,
                enemy_position: Vec3::ZERO,
                target: TargetPawn {
                    entity: target,
                    position: Vec3::ZERO,
                    life: 0,
                },
                nav_graph: None,
                collision_world: Some(&CombinedCollisionWorld::static_only(
                    &crate::collision::CollisionWorld::new(),
                    MovingBody::Nobody,
                )),
                fresh: Some(raw),
                span: 1,
            },
        )
        .expect("the acquisition result is sufficient for this tick");

        assert!(perception.visible);
        assert_eq!(perception.enemy_eye, raw.enemy_eye);
        assert_eq!(perception.target_aim, raw.target_aim);
    }

    // The handed-over sight verdict is clear through a wall no cast would
    // pass, so the shot line reads clear exactly when it was not cast.
    #[test]
    fn shot_line_is_cast_only_where_shots_and_sight_differ() {
        use crate::collision::test_movers::{DoorPoses, surfaced_door_slab};
        use crate::collision::test_surfaces::{SurfacedLevel, fence, glass};
        use glam::Quat;
        use postretro_level_format::surface_class::TextureSurface;

        let mut registry = EntityRegistry::new();
        let enemy = registry.spawn(Default::default());
        let target = registry.spawn(Default::default());
        let reads_clear = |world: &CombinedCollisionWorld<'_>| {
            perceive_target(
                &registry,
                &mut LosGrace::default(),
                TargetPerceptionQuery {
                    enemy,
                    enemy_position: Vec3::ZERO,
                    target: TargetPawn {
                        entity: target,
                        position: Vec3::X * 6.0,
                        life: 0,
                    },
                    nav_graph: None,
                    collision_world: Some(world),
                    fresh: Some(RawTargetPerception {
                        target,
                        visible: true,
                        enemy_eye: Vec3::ZERO,
                        target_aim: Vec3::X * 6.0,
                    }),
                    span: 1,
                },
            )
            .expect("the handed-over verdict describes the target")
            .shot_line_clear
        };
        let walled =
            || SurfacedLevel::default().with_pane(Vec3::X, 3.0, 0.1, TextureSurface::Opaque);
        let level = walled().build();
        let poses = DoorPoses::default().place(1, Vec3::new(-3.0, -2.0, 0.0), Quat::IDENTITY);
        for (aside, shot_line_clear) in [
            (TextureSurface::Opaque, true),
            (fence(), true),
            (glass(), false),
        ] {
            let paned = walled().with_pane(Vec3::NEG_X, 3.0, 0.1, aside).build();
            assert_eq!(
                reads_clear(&CombinedCollisionWorld::static_only(
                    &paned,
                    MovingBody::Nobody
                )),
                shot_line_clear,
                "a static pane of {aside:?}"
            );
            let doors = [surfaced_door_slab(1, 0.1, 4.0, 2.0, aside)];
            assert_eq!(
                reads_clear(&CombinedCollisionWorld::new(
                    &level,
                    &doors,
                    &poses,
                    MovingBody::Nobody
                )),
                shot_line_clear,
                "a door of {aside:?}"
            );
        }
    }
}
