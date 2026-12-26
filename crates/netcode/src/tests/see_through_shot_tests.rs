//! Host validation and the host's splash march against see-through surfaces:
//! a client's shot crosses what passes shots and stops at what stops them.
//! See: context/lib/networking.md §Combat authority, §World-LOS-only validation

use super::allegiance_shot_tests::{client_leaves, orphan_release};
use super::*;
use crate::collision::test_surfaces::{SurfacedLevel, TextureSurface, fence, glass};

/// `surface` across the +X line at `distance`, before a wall 8 m out.
fn pane_before_wall(distance: f32, surface: TextureSurface) -> CollisionWorld {
    SurfacedLevel::default()
        .with_pane(Vec3::X, distance, 0.1, surface)
        .with_pane(Vec3::X, 8.0, 0.1, TextureSurface::Opaque)
        .build()
}

#[test]
fn client_hits_are_accepted_through_a_fence_and_refused_through_glass() {
    for pellets in [1, 3] {
        for (surface, accepted) in [
            (fence(), true),
            (glass(), false),
            (TextureSurface::Opaque, false),
        ] {
            let mut fixture = HitIngestFixture::new(pane_before_wall(2.0, surface));
            fixture.set_live_pellet_count(pellets);
            fixture.mint_shot_from_live_weapon();
            let before = fixture.target_health().current;
            let records = (0..pellets)
                .map(|_| fixture.record(Vec3::new(4.0, 0.5, 0.0), None))
                .collect();
            let declaration = fixture.declaration(records);

            let result = fixture.ingest_result(7, &declaration);

            let what = format!("{pellets} pellets, {surface:?}");
            assert!(result.fire_accepted, "{what}");
            assert_eq!(result.hit_accepted, accepted, "{what}");
            let landed = if accepted { pellets as usize } else { 0 };
            assert_eq!(result.contacts.len(), landed, "{what}");
            assert_eq!(fixture.target_health().current < before, accepted, "{what}");
        }
    }
}

#[test]
fn client_wall_contact_is_kept_through_a_fence_and_dropped_through_glass() {
    for (surface, kept) in [(fence(), true), (glass(), false)] {
        let mut fixture = HitIngestFixture::new(pane_before_wall(2.0, surface));
        let wall = Vec3::new(8.0, 0.5, 0.0);
        let declaration = fixture.declaration(vec![world_contact(wall, Vec3::NEG_X)]);

        let result = fixture.ingest_result(7, &declaration);

        let points: Vec<_> = result
            .contacts
            .iter()
            .map(|contact| contact.point)
            .collect();
        let expected = if kept { vec![wall] } else { Vec::new() };
        assert_eq!(points, expected, "{surface:?}");
    }
}

// The host checks a direct projectile's reach from its fire origin and casts
// nothing, so a hit declared past glass stands: the client's own prediction is
// what stops at the pane.
#[test]
fn client_direct_projectile_hit_declared_past_glass_is_still_accepted() {
    let mut fixture = HitIngestFixture::new(pane_before_wall(2.0, glass()));
    fixture.shot_mut().is_projectile = true;
    let before = fixture.target_health().current;
    let declaration = fixture.declaration(vec![fixture.record(Vec3::new(4.0, 0.5, 0.0), None)]);

    assert!(fixture.ingest(7, &declaration));
    assert!(fixture.target_health().current < before);
}

/// A client splash rocket of `radius` flying +X through `world`.
pub(super) fn rocket_fixture(world: CollisionWorld, radius: f32) -> HitIngestFixture {
    let mut fixture = HitIngestFixture::new(world);
    fixture.configure_projectile_splash(radius);
    fixture.shot_mut().range = 30.0;
    fixture.arm_march();
    fixture
}

pub(super) fn assert_blast_at(result: &HitDeclarationResult, x: f32, what: &str) {
    let blast = result
        .projectile_contact
        .unwrap_or_else(|| panic!("{what}: no blast"));
    assert!(
        blast.distance(Vec3::new(x, 0.0, 0.0)) < 1.0e-3,
        "{what}: {blast} against x = {x}"
    );
}

pub(super) fn hurt(fixture: &HitIngestFixture, target: EntityId) -> bool {
    fixture
        .registry
        .get_component::<HealthComponent>(target)
        .expect("the target keeps its health")
        .current
        < 100.0
}

#[test]
fn march_passes_a_fence_and_lands_the_blast_at_the_declared_wall() {
    for radius in [0.0, 0.5] {
        let mut fixture = rocket_fixture(pane_before_wall(4.0, fence()), radius);
        let by_the_fence = fixture.spawn_splash_target(Vec3::new(3.5, 0.0, 0.8));
        let by_the_wall = fixture.spawn_splash_target(Vec3::new(7.4, 0.0, 0.8));
        let point = Vec3::new(8.0 - radius, 0.0, 0.0);
        let declaration = fixture.declaration(vec![world_contact(point, Vec3::NEG_X)]);

        let (_, result) = fixture.march_result(7, &declaration);

        assert_blast_at(&result, point.x, &format!("radius {radius}"));
        assert!(hurt(&fixture, by_the_wall), "radius {radius}");
        assert!(!hurt(&fixture, by_the_fence), "radius {radius}");
    }
}

#[test]
fn march_lands_the_blast_at_glass_whatever_point_the_client_declared() {
    for radius in [0.0, 0.5] {
        for declared in [8.0 - radius, 6.0, 4.0 - radius] {
            let mut fixture = rocket_fixture(pane_before_wall(4.0, glass()), radius);
            let before_glass = fixture.spawn_splash_target(Vec3::new(3.4, 0.0, 0.8));
            let behind_glass = fixture.spawn_splash_target(Vec3::new(4.6, 0.0, 0.8));
            let point = Vec3::new(declared, 0.0, 0.0);
            let declaration = fixture.declaration(vec![world_contact(point, Vec3::NEG_X)]);

            let (_, result) = fixture.march_result(7, &declaration);

            let what = format!("radius {radius}, declared {declared}");
            assert_blast_at(&result, 4.0 - radius, &what);
            assert!(hurt(&fixture, before_glass), "{what}");
            assert!(!hurt(&fixture, behind_glass), "{what}: the pane shields it");
        }
    }
}

// An undeclared rocket whose client left marches on through the host
// projectile's own query, bodies included, and reads the same rule.
#[test]
fn leaving_clients_march_passes_a_fence_and_lands_at_glass() {
    for (surface, lands_at) in [(fence(), 8.0), (glass(), 4.0)] {
        for radius in [0.0, 0.5] {
            let mut fixture = rocket_fixture(pane_before_wall(4.0, surface), radius);
            let fire_tick = fixture.shot_mut().fire_tick;
            fixture.march_tick(fire_tick + 1);
            client_leaves(&mut fixture, &mut PendingHitDeclarations::new());

            let released = orphan_release(&mut fixture, fire_tick + 2);

            assert_eq!(released.client_id, None);
            let what = format!("{surface:?}, radius {radius}");
            assert_blast_at(&released.result, lands_at - radius, &what);
        }
    }
}

#[test]
fn march_blast_on_a_sky_face_strikes_and_has_no_contact_to_present() {
    for radius in [0.0, 0.5] {
        let mut fixture = rocket_fixture(pane_before_wall(4.0, TextureSurface::Sky), radius);
        let beside = fixture.spawn_splash_target(Vec3::new(3.4, 0.0, 0.8));
        let point = Vec3::new(4.0 - radius, 0.0, 0.0);
        let declaration = fixture.declaration(vec![world_contact(point, Vec3::NEG_X)]);

        let (_, result) = fixture.march_result(7, &declaration);

        assert_blast_at(&result, point.x, &format!("radius {radius}"));
        assert!(result.on_sky, "radius {radius}");
        assert!(result.contacts.is_empty(), "radius {radius}");
        assert!(hurt(&fixture, beside), "radius {radius}: the blast strikes");
    }
}

#[test]
fn a_contact_declared_on_a_sky_face_settles_the_shot_and_presents_nothing() {
    for (surface, presented) in [(TextureSurface::Opaque, 1), (TextureSurface::Sky, 0)] {
        for projectile in [false, true] {
            let mut fixture = HitIngestFixture::new(pane_before_wall(2.0, surface));
            fixture.shot_mut().is_projectile = projectile;
            let point = Vec3::new(2.0, 0.5, 0.0);
            let declaration = fixture.declaration(vec![world_contact(point, Vec3::NEG_X)]);

            let result = fixture.ingest_result(7, &declaration);

            let what = format!("{surface:?}, projectile {projectile}");
            assert!(result.fire_accepted, "{what}");
            assert_eq!(result.contacts.len(), presented, "{what}");
            assert_eq!(result.projectile_contact, projectile.then_some(point));
        }
    }
}
