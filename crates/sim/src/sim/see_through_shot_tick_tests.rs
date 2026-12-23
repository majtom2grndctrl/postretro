// Projectile flight and splash against see-through surfaces, on the host and in a client's prediction.
// See: context/lib/entity_model.md §7 · context/lib/networking.md §Combat authority
use glam::Vec3;
use postretro_entities::{EntityRegistry, LiveFriendlyFire};
use postretro_foundation::WeaponPlacementDescriptor;

use super::mover_shot_tick_tests::{Rig, STEP};
use super::projectile_stage::{PredictedProjectileResolution, advance_predicted};
use crate::collision::StopRule;
use crate::collision::moving::CombinedCollisionWorld;
use crate::collision::shot_queries::line_of_sight_combined;
use crate::collision::test_surfaces::{
    SeeThroughRules, SurfaceRule, SurfacedLevel, TextureSurface, fence, glass,
};
use crate::scripting_systems::hit_zones::HitZoneStore;
use crate::sim::allegiance::ShotAllegiance;
use crate::weapon::resolve_projectile_launch_pose;

/// A point shot, a rocket and one half a metre in radius.
const RADII: [f32; 3] = [0.0, 0.1, 0.5];
const WALL: f32 = 9.0;
/// Every flight here ends within this many steps of a metre.
const FLIGHT_STEPS: usize = 12;
/// GJK leaves a ball's contact this close to the exact distance.
const EPS: f32 = 1.0e-3;

/// `level` closed by an opaque wall down the -Z flight line.
fn walled(level: &SurfacedLevel) -> Rig {
    Rig::new(
        level
            .clone()
            .with_pane(Vec3::NEG_Z, WALL, 0.1, TextureSurface::Opaque)
            .build(),
    )
}

/// Fly one rocket from the origin; every contact it made.
fn fly(rig: &Rig, radius: f32) -> Vec<Vec3> {
    let rocket = rig.rocket(Vec3::ZERO, Vec3::NEG_Z, radius, None);
    let contacts = (0..FLIGHT_STEPS).flat_map(|_| rig.step()).collect();
    assert!(!rig.exists(rocket), "the rocket ends at its contact");
    contacts
}

/// The rocket's one contact is on the world, its leading surface at `distance`.
fn assert_stops_at(level: &SurfacedLevel, distance: f32, what: &str) {
    for radius in RADII {
        let rig = walled(level);
        let target = rig.target(Vec3::new(0.0, 0.0, -8.0));
        let contacts = fly(&rig, radius);
        let [contact] = contacts.as_slice() else {
            panic!("{what}, radius {radius}: one contact: {contacts:?}");
        };
        let expected = Vec3::new(0.0, 0.0, radius - distance);
        assert!(
            contact.distance(expected) < EPS,
            "{what}, radius {radius}: {contact} against {expected}"
        );
        assert_eq!(rig.health(target), 20.0, "{what}, radius {radius}");
    }
}

/// The rocket strikes the target, and with none its one contact is the wall.
fn assert_passes(level: &SurfacedLevel, what: &str) {
    for radius in RADII {
        let rig = walled(level);
        let target = rig.target(Vec3::new(0.0, 0.0, -8.0));
        assert_eq!(fly(&rig, radius).len(), 1, "{what}, radius {radius}");
        assert!(rig.health(target) < 20.0, "{what}, radius {radius}");

        let contacts = fly(&walled(level), radius);
        let [contact] = contacts.as_slice() else {
            panic!("{what}, radius {radius}: one contact: {contacts:?}");
        };
        assert!(
            (contact.z - (radius - WALL)).abs() < EPS,
            "{what}, radius {radius}: {contact}"
        );
    }
}

fn pane(surface: TextureSurface) -> SurfacedLevel {
    SurfacedLevel::default().with_pane(Vec3::NEG_Z, 3.0, 0.1, surface)
}

fn stopping_fence() -> TextureSurface {
    TextureSurface::Cutout(SeeThroughRules {
        shots: SurfaceRule::Stop,
        ..SeeThroughRules::CUTOUT_DEFAULT
    })
}

fn shot_through_glass() -> TextureSurface {
    TextureSurface::Translucent(SeeThroughRules {
        shots: SurfaceRule::Pass,
        ..SeeThroughRules::TRANSLUCENT_DEFAULT
    })
}

fn blind_glass() -> TextureSurface {
    TextureSurface::Translucent(SeeThroughRules {
        sight: SurfaceRule::Stop,
        ..SeeThroughRules::TRANSLUCENT_DEFAULT
    })
}

#[test]
fn projectile_passes_a_fence_and_stops_at_glass_and_an_opaque_wall() {
    assert_passes(&pane(fence()), "a fence");
    assert_stops_at(&pane(glass()), 3.0, "glass");
    assert_stops_at(&pane(TextureSurface::Opaque), 3.0, "an opaque wall");
}

#[test]
fn projectile_reads_an_authored_shot_rule_over_its_class() {
    assert_stops_at(
        &pane(stopping_fence()),
        3.0,
        "a fence authored to stop shots",
    );
    assert_passes(&pane(shot_through_glass()), "glass authored to pass shots");
    assert_stops_at(&pane(blind_glass()), 3.0, "glass authored to stop sight");
}

fn three_fences() -> SurfacedLevel {
    [2.0, 4.0, 6.0]
        .into_iter()
        .fold(SurfacedLevel::default(), |level, z| {
            level.with_pane(Vec3::NEG_Z, z, 0.1, fence())
        })
}

#[test]
fn projectile_crosses_three_fences_and_stops_at_glass_anywhere_on_the_line() {
    assert_passes(&three_fences(), "three fences");
    for z in [1.0, 3.0, 7.0] {
        let glazed = three_fences().with_pane(Vec3::NEG_Z, z, 0.1, glass());
        assert_stops_at(&glazed, z, "glass among three fences");
    }
}

#[test]
fn projectile_stops_at_a_surface_flush_behind_a_passed_one() {
    let grate_on_wall = pane(fence()).with_pane(Vec3::NEG_Z, 3.1, 0.1, TextureSurface::Opaque);
    assert_stops_at(&grate_on_wall, 3.1, "a grate laid on a wall");
    let fence_before_glass = SurfacedLevel::default()
        .with_pane(Vec3::NEG_Z, 3.0, 0.05, fence())
        .with_pane(Vec3::NEG_Z, 3.07, 0.05, glass());
    assert_stops_at(&fence_before_glass, 3.07, "a fence just before glass");
}

#[test]
fn projectile_crosses_eight_fence_layers() {
    let layers = (0..8).fold(SurfacedLevel::default(), |level, layer| {
        level.with_pane(Vec3::NEG_Z, 1.0 + 0.5 * layer as f32, 0.1, fence())
    });
    assert_passes(&layers, "eight layers");
}

/// Blast a wall at z = -6 with `surface` standing on its side between the
/// blast and one of two targets; whether each was hurt, open side first.
fn blast_beside(surface: TextureSurface) -> [bool; 2] {
    let rig = Rig::new(
        SurfacedLevel::default()
            .with_pane(Vec3::NEG_Z, 6.0, 0.1, TextureSurface::Opaque)
            .with_box(
                Vec3::new(0.95, -1.0, -6.0),
                Vec3::new(1.05, 2.0, -3.0),
                surface,
            )
            .build(),
    );
    let open = rig.target(Vec3::new(-1.5, 0.0, -5.5));
    let behind = rig.target(Vec3::new(2.0, 0.0, -5.5));
    rig.rocket(Vec3::ZERO, Vec3::NEG_Z, 0.1, Some(3.0));
    for _ in 0..FLIGHT_STEPS {
        rig.step();
    }
    [open, behind].map(|target| rig.health(target) < 20.0)
}

#[test]
fn splash_reaches_past_the_surfaces_shots_pass_and_no_others() {
    for (surface, passes) in [
        (fence(), true),
        (glass(), false),
        (TextureSurface::Opaque, false),
        (stopping_fence(), false),
        (shot_through_glass(), true),
        (blind_glass(), false),
    ] {
        assert_eq!(blast_beside(surface), [true, passes], "{surface:?}");
    }
}

#[test]
fn a_shot_rule_leaves_sight_alone_and_a_sight_rule_leaves_shots_alone() {
    for (surface, shots, sight) in [
        (stopping_fence(), false, true),
        (blind_glass(), false, false),
        (shot_through_glass(), true, true),
    ] {
        let world = pane(surface).build();
        let clear = |rule| {
            line_of_sight_combined(
                Vec3::ZERO,
                Vec3::NEG_Z * 5.0,
                &CombinedCollisionWorld::static_only(&world),
                rule,
            )
        };
        assert_eq!(clear(StopRule::Shots), shots, "{surface:?}");
        assert_eq!(clear(StopRule::Sight), sight, "{surface:?}");
    }
}

#[test]
fn a_mover_between_two_fences_stops_shots_and_sight() {
    for (door, reaches) in [(None, true), (Some(-4.0), false)] {
        let fences = SurfacedLevel::default()
            .with_pane(Vec3::NEG_Z, 2.0, 0.1, fence())
            .with_pane(Vec3::NEG_Z, 6.0, 0.1, fence());
        let mut rig = walled(&fences);
        if let Some(z) = door {
            rig.close_door_at(z);
        }
        let target = rig.target(Vec3::new(0.0, 0.0, -8.0));
        for rule in [StopRule::Shots, StopRule::Sight] {
            assert_eq!(
                line_of_sight_combined(Vec3::ZERO, Vec3::NEG_Z * 8.0, &rig.world(), rule),
                reaches,
                "{rule:?}, door at {door:?}"
            );
        }
        fly(&rig, 0.1);
        assert_eq!(rig.health(target) < 20.0, reaches, "door at {door:?}");
    }
}

/// Launch from a muzzle 0.5 m right of the eye and fly to the first contact.
fn fly_from_the_muzzle(level: &SurfacedLevel, radius: f32) -> Vec3 {
    let rig = walled(level);
    let (origin, direction) = resolve_projectile_launch_pose(
        None,
        Vec3::ZERO,
        Vec3::NEG_Z,
        &WeaponPlacementDescriptor::default(),
        Some(Vec3::new(0.5, 0.0, -0.8)),
        radius,
        &rig.world(),
        &EntityRegistry::new(),
        &HitZoneStore::new(),
        ShotAllegiance::unattributed(),
        0.0,
        20.0,
    );
    rig.rocket(origin, direction, radius, None);
    let contacts: Vec<_> = (0..FLIGHT_STEPS).flat_map(|_| rig.step()).collect();
    let [contact] = contacts.as_slice() else {
        panic!("one contact: {contacts:?}");
    };
    *contact
}

#[test]
fn muzzle_offset_projectile_lands_on_the_crosshair_behind_a_fence() {
    let point = fly_from_the_muzzle(&pane(fence()), 0.0);
    assert!(
        point.distance(Vec3::new(0.0, 0.0, -WALL)) < EPS,
        "on the wall at the crosshair, not off it past the fence: {point}"
    );
}

#[test]
fn projectile_whose_muzzle_is_through_glass_stops_at_the_glass() {
    let near_glass = SurfacedLevel::default().with_pane(Vec3::NEG_Z, 0.5, 0.05, glass());
    for radius in [0.0, 0.1] {
        let point = fly_from_the_muzzle(&near_glass, radius);
        let expected = Vec3::new(0.0, 0.0, radius - 0.5);
        assert!(
            point.distance(expected) < EPS,
            "radius {radius}: {point} against {expected}"
        );
    }
}

/// Fly one client-predicted rocket; the impact points it declares.
fn predicted_impacts(rig: &Rig) -> Vec<Vec3> {
    let rocket = rig.rocket(Vec3::ZERO, Vec3::NEG_Z, 0.1, None);
    rig.edit_rocket(rocket, |component| {
        component.predicted_shot_id = Some(postretro_foundation::ShotId::from_parts(
            4,
            1,
            postretro_foundation::ActivationLane::Primary,
            0,
        ));
    });
    let mut impacts = Vec::new();
    for _ in 0..FLIGHT_STEPS {
        advance_predicted(
            rig.registry(),
            LiveFriendlyFire::engine_defaults(),
            &rig.world(),
            &HitZoneStore::new(),
            0.0,
            STEP,
            &mut |resolution| {
                if let PredictedProjectileResolution::Impact { impact, .. } = resolution {
                    assert_eq!(impact.target, None);
                    impacts.push(impact.point);
                }
            },
        );
    }
    impacts
}

#[test]
fn client_predicted_projectile_passes_a_fence_and_stops_at_glass() {
    for (surface, stops_at) in [(fence(), WALL), (glass(), 3.0)] {
        let impacts = predicted_impacts(&walled(&pane(surface)));
        let [impact] = impacts.as_slice() else {
            panic!("{surface:?}: one impact: {impacts:?}");
        };
        let expected = Vec3::new(0.0, 0.0, 0.1 - stops_at);
        assert!(
            impact.distance(expected) < EPS,
            "{surface:?}: {impact} against {expected}"
        );
    }
}
