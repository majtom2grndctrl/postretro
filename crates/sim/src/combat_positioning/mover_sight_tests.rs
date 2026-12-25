// Combat-slot sight and shot lines: movers at the tick's pose, and the surfaces,
// static or on a mover, that pass one or the other. Slot placement stays static.
// See: context/lib/entity_model.md §7c (Sight sees movers)
use glam::{Quat, Vec3};

use super::tests::{REST_Y, floor_world, open_nav_graph, query_with};
use super::*;
use crate::collision::test_movers::{DoorPoses, door_slab, surfaced_door_slab};
use crate::nav::{MoverNav, NavGate, NavScratch};

const DOOR: u32 = 9;

/// A door at x = 4 across the line from a slot at x = 3 to a target at x = 5.
fn door_between(open: bool) -> DoorPoses {
    let y = if open { 10.0 } else { 0.0 };
    DoorPoses::default().place(DOOR, Vec3::new(4.0, y, 5.0), Quat::IDENTITY)
}

#[test]
fn slot_behind_a_closed_mover_scores_no_sight_and_one_through_the_gap_is_clear() {
    let nav_graph = open_nav_graph();
    let world = floor_world();
    let movers = [door_slab(DOOR, 0.1, 4.0, 2.0)];
    let held_slot = Vec3::new(3.0, REST_Y, 5.0);
    for open in [false, true] {
        let poses = door_between(open);
        let mut incumbent = query_with(
            1,
            &nav_graph,
            &world,
            held_slot,
            Vec3::new(5.0, REST_Y, 5.0),
            Some(held_slot),
            &[],
        );
        incumbent.mover_nav = MoverNav {
            gate: NavGate::OPEN,
            movers: &movers,
            poses: &poses,
        };
        incumbent.scan_challengers = false;
        assert_eq!(
            combat_candidates(&incumbent).is_empty(),
            !open,
            "door open: {open}"
        );
    }
}

#[test]
fn slot_sees_past_the_static_surfaces_that_pass_sight() {
    use crate::collision::test_surfaces::{SurfacedLevel, TextureSurface, fence, glass};

    let nav_graph = open_nav_graph();
    let slot = Vec3::new(0.0, REST_Y, 0.0);
    for (surface, sees) in [
        (fence(), true),
        (glass(), true),
        (TextureSurface::Opaque, false),
    ] {
        let world = SurfacedLevel::default()
            .with_pane(Vec3::X, 2.0, 0.1, surface)
            .build();
        let target = Vec3::new(4.0, REST_Y, 0.0);
        let query = query_with(1, &nav_graph, &world, slot, target, None, &[]);
        assert_eq!(query.slot_sees_target(slot), sees, "{surface:?}");
    }
}

#[test]
fn slot_needs_both_its_sight_line_and_its_shot_line() {
    use crate::collision::test_surfaces::{
        SeeThroughRules, SurfaceRule, SurfacedLevel, TextureSurface, fence, glass,
    };

    let open_glass = TextureSurface::Translucent(SeeThroughRules {
        shots: SurfaceRule::Pass,
        ..SeeThroughRules::TRANSLUCENT_DEFAULT
    });
    let solid_fence = TextureSurface::Cutout(SeeThroughRules {
        shots: SurfaceRule::Stop,
        ..SeeThroughRules::CUTOUT_DEFAULT
    });
    let blind_fence = TextureSurface::Cutout(SeeThroughRules {
        sight: SurfaceRule::Stop,
        ..SeeThroughRules::CUTOUT_DEFAULT
    });
    let nav_graph = open_nav_graph();
    let slot = Vec3::new(0.0, REST_Y, 0.0);
    for (surface, can_fire) in [
        (fence(), true),
        (open_glass, true),
        (glass(), false),
        (solid_fence, false),
        (blind_fence, false),
        (TextureSurface::Opaque, false),
    ] {
        let world = SurfacedLevel::default()
            .with_pane(Vec3::X, 2.0, 0.1, surface)
            .build();
        let target = Vec3::new(4.0, REST_Y, 0.0);
        let query = query_with(1, &nav_graph, &world, slot, target, None, &[]);
        assert_eq!(query.slot_can_fire(slot), can_fire, "{surface:?}");
    }
}

/// A pane across some candidate lines: glass takes exactly the spots an opaque
/// pane there does, a fence takes none, and the cached and uncached batches
/// agree at each.
#[test]
fn glass_across_a_line_rejects_the_slots_an_opaque_pane_does() {
    use crate::collision::test_surfaces::{SurfacedLevel, TextureSurface, fence, glass};

    let nav_graph = open_nav_graph();
    let target = Vec3::new(5.0, REST_Y, 5.0);
    let slots = |surface: TextureSurface| {
        let world = SurfacedLevel::default()
            .with_box(
                Vec3::new(-20.0, -0.5, -20.0),
                Vec3::new(20.0, 0.0, 20.0),
                TextureSurface::Opaque,
            )
            .with_box(
                Vec3::new(3.95, 0.0, 3.0),
                Vec3::new(4.05, 4.0, 7.0),
                surface,
            )
            .build();
        let queries = batch(&nav_graph, &world, target, &[], MoverNav::none());
        let live = select_combat_positions_batch_in(&queries, &mut NavScratch::new());
        let reference = select_combat_positions_batch_uncached(&queries, &mut NavScratch::new());
        assert_eq!(live, reference, "{surface:?}");
        queries
            .iter()
            .map(|query| {
                combat_candidates(query)
                    .iter()
                    .map(|candidate| candidate.position)
                    .collect::<Vec<_>>()
            })
            .collect::<Vec<_>>()
    };
    let (fenced, glazed) = (slots(fence()), slots(glass()));
    assert_eq!(glazed, slots(TextureSurface::Opaque));
    for (fenced, glazed) in fenced.iter().zip(&glazed) {
        assert!(!glazed.is_empty(), "spots off the glass remain");
        assert!(
            glazed.len() < fenced.len(),
            "the glass takes the spots behind it: {glazed:?} of {fenced:?}"
        );
        assert!(glazed.iter().all(|slot| fenced.contains(slot)));
    }
}

/// With a closed door across some candidate lines, the cached and uncached
/// batches agree, and every slot that survives grounds where it does with no
/// mover at all.
#[test]
fn closed_mover_changes_slot_sight_only() {
    let nav_graph = open_nav_graph();
    let world = floor_world();
    let movers = [door_slab(DOOR, 0.1, 4.0, 2.0)];
    let poses = door_between(false);
    let target = Vec3::new(5.0, REST_Y, 5.0);
    let others: [CombatAgentSnapshot; 0] = [];
    let with_door = batch(
        &nav_graph,
        &world,
        target,
        &others,
        MoverNav {
            gate: NavGate::OPEN,
            movers: &movers,
            poses: &poses,
        },
    );
    let live = select_combat_positions_batch_in(&with_door, &mut NavScratch::new());
    let reference = select_combat_positions_batch_uncached(&with_door, &mut NavScratch::new());
    assert_eq!(live, reference);

    let without = batch(&nav_graph, &world, target, &others, MoverNav::none());
    let mut blocked = 0;
    for (with_door, without) in with_door.iter().zip(&without) {
        let clear = combat_candidates(without);
        let seen = combat_candidates(with_door);
        blocked += clear.len() - seen.len();
        for candidate in &seen {
            assert!(
                clear
                    .iter()
                    .any(|other| other.position == candidate.position),
                "{:?} grounds where it does with no mover",
                candidate.position
            );
        }
    }
    assert!(blocked > 0, "the door hides at least one candidate");
}

/// The level holds no see-through surface of its own, so the second cast hangs
/// on what the door wears.
#[test]
fn slot_needs_both_lines_past_a_door_on_a_level_with_nothing_else_see_through() {
    use crate::collision::test_surfaces::{
        TextureSurface, blind_glass, fence, glass, shot_through_glass, stopping_fence,
    };

    let nav_graph = open_nav_graph();
    let world = floor_world();
    let slot = Vec3::new(3.0, REST_Y, 5.0);
    let target = Vec3::new(5.0, REST_Y, 5.0);
    for (surface, sees, can_fire) in [
        (fence(), true, true),
        (shot_through_glass(), true, true),
        (glass(), true, false),
        (stopping_fence(), true, false),
        (blind_glass(), false, false),
        (TextureSurface::Opaque, false, false),
    ] {
        let movers = [surfaced_door_slab(DOOR, 0.1, 4.0, 2.0, surface)];
        for open in [false, true] {
            let poses = door_between(open);
            let mut query = query_with(1, &nav_graph, &world, slot, target, None, &[]);
            query.mover_nav = MoverNav {
                gate: NavGate::OPEN,
                movers: &movers,
                poses: &poses,
            };
            let at = format!("{surface:?}, door open: {open}");
            assert_eq!(query.slot_sees_target(slot), sees || open, "{at}");
            assert_eq!(query.slot_can_fire(slot), can_fire || open, "{at}");
        }
    }
}

/// A glass door takes exactly the spots an opaque one does and a cutout one
/// takes none, and the cached and uncached batches agree at each.
#[test]
fn a_glass_door_rejects_the_slots_an_opaque_door_does() {
    use crate::collision::test_surfaces::{TextureSurface, fence, glass};

    let nav_graph = open_nav_graph();
    let world = floor_world();
    let target = Vec3::new(5.0, REST_Y, 5.0);
    let poses = door_between(false);
    let slots = |mover_nav: MoverNav<'_>| {
        let queries = batch(&nav_graph, &world, target, &[], mover_nav);
        let live = select_combat_positions_batch_in(&queries, &mut NavScratch::new());
        let reference = select_combat_positions_batch_uncached(&queries, &mut NavScratch::new());
        assert_eq!(live, reference);
        queries
            .iter()
            .map(|query| {
                combat_candidates(query)
                    .iter()
                    .map(|candidate| candidate.position)
                    .collect::<Vec<_>>()
            })
            .collect::<Vec<_>>()
    };
    let behind = |surface: TextureSurface| {
        let movers = [surfaced_door_slab(DOOR, 0.1, 4.0, 2.0, surface)];
        slots(MoverNav {
            gate: NavGate::OPEN,
            movers: &movers,
            poses: &poses,
        })
    };
    let (open_floor, glazed) = (slots(MoverNav::none()), behind(glass()));
    assert_eq!(behind(fence()), open_floor);
    assert_eq!(glazed, behind(TextureSurface::Opaque));
    for (glazed, open_floor) in glazed.iter().zip(&open_floor) {
        assert!(!glazed.is_empty(), "spots off the glass remain");
        assert!(
            glazed.len() < open_floor.len(),
            "the glass takes the spots behind it: {glazed:?} of {open_floor:?}"
        );
    }
}

/// Two enemies west and east of `target`, scanning for slots.
fn batch<'a>(
    nav_graph: &'a NavGraph,
    world: &'a CollisionWorld,
    target: Vec3,
    others: &'a [CombatAgentSnapshot],
    mover_nav: MoverNav<'a>,
) -> Vec<CombatQuery<'a>> {
    [Vec3::new(1.0, REST_Y, 5.0), Vec3::new(8.0, REST_Y, 6.0)]
        .into_iter()
        .enumerate()
        .map(|(index, agent)| {
            let mut query = query_with(
                1 + index as u32,
                nav_graph,
                world,
                agent,
                target,
                None,
                others,
            );
            query.mover_nav = mover_nav;
            query
        })
        .collect()
}
