// Hitscan and muzzle launches against see-through surfaces: the next surface that stops shots decides.
// See: context/lib/entity_model.md §7 · context/lib/networking.md §Combat authority
use super::mover_shot_tests::fire_along_x;
use super::tests::{
    assert_vec3_approx, only_impact, projectile_weapon_component, spawn_hitbox_entity,
    weapon_component,
};
use super::*;
use crate::collision::CollisionWorld;
use crate::collision::test_surfaces::{
    SeeThroughRules, SurfaceRule, SurfacedLevel, TextureSurface, fence, glass,
};
use postretro_foundation::ActivationTrigger;

const TARGET_X: f32 = 8.0;
/// The near face of the wall behind the target.
const WALL_X: f32 = 9.0;

/// Fire along +X through `level`, a wall closing it; what the shot struck.
fn fire_through(level: SurfacedLevel, target: bool) -> (Option<EntityId>, WeaponFireEvents) {
    let mut registry = EntityRegistry::new();
    let target = target.then(|| {
        spawn_hitbox_entity(
            &mut registry,
            Vec3::new(TARGET_X, 0.0, 0.0),
            Vec3::splat(0.5),
            Vec3::ZERO,
        )
    });
    let world = level
        .with_pane(Vec3::X, WALL_X, 0.1, TextureSurface::Opaque)
        .build();
    let events = fire_along_x(&mut registry, &CombinedCollisionWorld::static_only(&world));
    (target, events)
}

/// The shot draws its one impact on the world at `x`, whether or not a target
/// stands behind.
fn assert_stops_at(level: &SurfacedLevel, x: f32, what: &str) {
    for with_target in [false, true] {
        let (_, events) = fire_through(level.clone(), with_target);
        let impact = only_impact(&events);
        assert_eq!(impact.target, None, "{what}");
        assert_vec3_approx(impact.point, Vec3::new(x, 0.0, 0.0));
    }
}

/// The shot strikes the target, and with none its one impact is on the wall.
fn assert_passes(level: &SurfacedLevel, what: &str) {
    let (target, events) = fire_through(level.clone(), true);
    assert_eq!(only_impact(&events).target, target, "{what}");
    let (_, events) = fire_through(level.clone(), false);
    let impact = only_impact(&events);
    assert_eq!(impact.target, None, "{what}");
    assert_vec3_approx(impact.point, Vec3::new(WALL_X, 0.0, 0.0));
}

fn pane(surface: TextureSurface) -> SurfacedLevel {
    SurfacedLevel::default().with_pane(Vec3::X, 3.0, 0.1, surface)
}

#[test]
fn hitscan_passes_a_fence_and_stops_at_glass_and_an_opaque_wall() {
    assert_passes(&pane(fence()), "a fence");
    assert_stops_at(&pane(glass()), 3.0, "glass");
    assert_stops_at(&pane(TextureSurface::Opaque), 3.0, "an opaque wall");
}

#[test]
fn hitscan_reads_an_authored_shot_rule_over_its_class() {
    let stopping_fence = TextureSurface::Cutout(SeeThroughRules {
        shots: SurfaceRule::Stop,
        ..SeeThroughRules::CUTOUT_DEFAULT
    });
    assert_stops_at(&pane(stopping_fence), 3.0, "a fence authored to stop shots");
    let shot_through_glass = TextureSurface::Translucent(SeeThroughRules {
        shots: SurfaceRule::Pass,
        ..SeeThroughRules::TRANSLUCENT_DEFAULT
    });
    assert_passes(&pane(shot_through_glass), "glass authored to pass shots");
    let blind_glass = TextureSurface::Translucent(SeeThroughRules {
        sight: SurfaceRule::Stop,
        ..SeeThroughRules::TRANSLUCENT_DEFAULT
    });
    assert_stops_at(&pane(blind_glass), 3.0, "glass authored to stop sight");
}

fn three_fences() -> SurfacedLevel {
    [2.0, 4.0, 6.0]
        .into_iter()
        .fold(SurfacedLevel::default(), |level, x| {
            level.with_pane(Vec3::X, x, 0.1, fence())
        })
}

#[test]
fn hitscan_crosses_three_fences_and_stops_at_glass_anywhere_on_the_line() {
    assert_passes(&three_fences(), "three fences");
    for x in [1.0, 3.0, 7.0] {
        let glazed = three_fences().with_pane(Vec3::X, x, 0.1, glass());
        assert_stops_at(&glazed, x, "glass among three fences");
    }
}

#[test]
fn hitscan_stops_at_a_surface_flush_behind_a_passed_one() {
    let grate_on_wall = pane(fence()).with_pane(Vec3::X, 3.1, 0.1, TextureSurface::Opaque);
    assert_stops_at(&grate_on_wall, 3.1, "a grate laid on a wall");
    let fence_before_glass = SurfacedLevel::default()
        .with_pane(Vec3::X, 3.0, 0.05, fence())
        .with_pane(Vec3::X, 3.07, 0.05, glass());
    assert_stops_at(&fence_before_glass, 3.07, "a fence just before glass");
}

#[test]
fn hitscan_crosses_eight_fence_layers() {
    let layers = (0..8).fold(SurfacedLevel::default(), |level, layer| {
        level.with_pane(Vec3::X, 1.0 + 0.5 * layer as f32, 0.1, fence())
    });
    assert_passes(&layers, "eight layers");
}

// ---- Muzzle launches, aimed down -Z ----

const MUZZLE: Vec3 = Vec3::new(0.5, 0.0, -0.8);

fn launch_pose(world: &CollisionWorld, radius: f32) -> (Vec3, Vec3) {
    resolve_projectile_launch_pose(
        None,
        Vec3::ZERO,
        Vec3::NEG_Z,
        &WeaponPlacementDescriptor::default(),
        Some(MUZZLE),
        radius,
        &CombinedCollisionWorld::static_only(world),
        &EntityRegistry::new(),
        &HitZoneStore::new(),
        ShotAllegiance::unattributed(),
        0.0,
        10.0,
    )
}

/// `surface` across the aim at `distance`, before a wall 5 m out.
fn aim_world(distance: f32, surface: TextureSurface) -> CollisionWorld {
    SurfacedLevel::default()
        .with_pane(Vec3::NEG_Z, distance, 0.05, surface)
        .with_pane(Vec3::NEG_Z, 5.0, 0.1, TextureSurface::Opaque)
        .build()
}

fn toward(z: f32) -> Vec3 {
    (Vec3::new(0.0, 0.0, z) - MUZZLE).normalize()
}

#[test]
fn muzzle_offset_shot_converges_behind_a_fence_and_on_glass() {
    for radius in [0.0, 0.1] {
        let (origin, direction) = launch_pose(&aim_world(3.0, fence()), radius);
        assert_vec3_approx(origin, MUZZLE);
        assert_vec3_approx(direction, toward(-5.0));

        let (origin, direction) = launch_pose(&aim_world(3.0, glass()), radius);
        assert_vec3_approx(origin, MUZZLE);
        assert_vec3_approx(direction, toward(-3.0));
    }
}

#[test]
fn muzzle_pushed_through_glass_launches_from_the_eye_and_through_a_fence_from_the_muzzle() {
    // The pane stands between the eye and the muzzle's 0.8 m reach.
    for radius in [0.0, 0.1] {
        let (origin, direction) = launch_pose(&aim_world(0.5, glass()), radius);
        assert_vec3_approx(origin, Vec3::ZERO);
        assert_vec3_approx(direction, Vec3::NEG_Z);

        let (origin, direction) = launch_pose(&aim_world(0.5, fence()), radius);
        assert_vec3_approx(origin, MUZZLE);
        assert_vec3_approx(direction, toward(-5.0));
    }
}

fn client_fire(
    weapon: &mut WeaponComponent,
    muzzle: Option<Vec3>,
    world: &CollisionWorld,
    registry: &EntityRegistry,
) -> ClientFireResolution {
    resolve_test_client_shot(
        None,
        weapon,
        "weapon.test.see-through",
        0,
        FireButtonState {
            pressed: true,
            active: true,
        },
        Vec3::ZERO,
        Vec3::NEG_Z,
        &WeaponPlacementDescriptor::default(),
        muzzle,
        1,
        &[],
        &[],
        &CombinedCollisionWorld::static_only(world),
        registry,
        &HitZoneStore::new(),
        LiveFriendlyFire::engine_defaults(),
        0.0,
        1.0 / 60.0,
    )
    .expect("client fires")
}

#[test]
fn client_predicts_its_hitscan_and_launch_with_the_same_rule() {
    let mut registry = EntityRegistry::new();
    let target = spawn_hitbox_entity(
        &mut registry,
        Vec3::new(0.0, 0.0, -4.0),
        Vec3::splat(0.25),
        Vec3::ZERO,
    );
    let hitscan = |surface| {
        let mut weapon = weapon_component(ActivationTrigger::Press, 0.0);
        client_fire(&mut weapon, None, &aim_world(3.0, surface), &registry)
    };
    let through = hitscan(fence());
    let struck: Vec<_> = through.hits.iter().map(|hit| hit.target).collect();
    assert_eq!(struck, [target]);
    assert!(through.world_contacts.is_empty());

    let stopped = hitscan(glass());
    assert!(stopped.hits.is_empty());
    let [contact] = stopped.world_contacts.as_slice() else {
        panic!("one contact on the glass: {:?}", stopped.world_contacts);
    };
    assert_vec3_approx(contact.point, Vec3::new(0.0, 0.0, -3.0));

    let empty = EntityRegistry::new();
    for (surface, converges_at) in [(fence(), -5.0), (glass(), -3.0)] {
        let mut weapon = projectile_weapon_component(Some(MUZZLE));
        let world = aim_world(3.0, surface);
        let launch = client_fire(&mut weapon, Some(MUZZLE), &world, &empty)
            .projectile_launch
            .expect("a projectile weapon launches");
        assert_vec3_approx(launch.origin, MUZZLE);
        assert_vec3_approx(launch.direction, toward(converges_at));
    }
}
