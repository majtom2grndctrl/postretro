use std::sync::Arc;

use glam::Quat;
use postretro_entities::reactions::emitter::{Emitter, EventMoment, ImpactContact, ThrowSite};
use postretro_foundation::{MoverContact, WeaponImpactThrow};
use postretro_physics::collision::MovingBody;
use postretro_physics::collision::moving::CombinedCollisionWorld;
use postretro_physics::collision::test_movers::{DoorPoses, textured_door_slab};
use postretro_test_log_capture::LogCapture;

use super::super::test_content::{block, body, content, effect, surface, weapon};
use super::super::{BurstSource, spawn_impact_effect_at};
use super::*;
use crate::alloc_probe::AllocSnapshot;

const PLAIN: u16 = 0;
const MOSS: u16 = 1;
const EFFECTS: [&str; 4] = ["grit", "spores", "gore", "arc"];

/// A mossy wall at z = 0 facing +Z, in a level whose movers may wear the plain
/// texture instead.
fn mossy_wall() -> CollisionWorld {
    CollisionWorld::from_textured_triangles_for_test(
        [[-4.0, -4.0], [4.0, -4.0], [4.0, 4.0], [-4.0, 4.0]]
            .map(|[x, y]: [f32; 2]| Vec3::new(x, y, 0.0))
            .to_vec(),
        vec![[0, 1, 2], [0, 2, 3]],
        vec![MOSS, MOSS],
        vec!["tile_01".to_owned(), "walls/moss_01".to_owned()],
    )
}

/// Moss throws spores, anything else grit and a body gore; one weapon adds an
/// arc of its own and one the spores its target may throw too.
fn mod_content() -> DataRegistry {
    let mut data = content(
        vec![surface("moss", block(Some("spores"), &[]))],
        vec![
            body("grunt", Some(block(Some("gore"), &[]))),
            weapon("arcs", Some(WeaponImpactThrow::Add("arc".into()))),
            weapon("sprouts", Some(WeaponImpactThrow::Add("spores".into()))),
            weapon("lost", Some(WeaponImpactThrow::Add("nowhere".into()))),
        ],
        &EFFECTS,
    );
    data.impact_defaults.surface = Some(block(Some("grit"), &[]));
    data
}

fn collection(sprite: &str) -> Option<usize> {
    EFFECTS.iter().position(|name| *name == sprite)
}

struct Scene {
    level: CollisionWorld,
    movers: Vec<MoverCollider>,
    poses: DoorPoses,
    data: DataRegistry,
    surfaces: LevelSurfaces,
    registry: EntityRegistry,
    pool: ParticlePool,
}

impl Scene {
    fn new() -> Self {
        let data = mod_content();
        let level = mossy_wall();
        let names = [PLAIN, MOSS].map(|texture| level.texture_name(texture).unwrap());
        Self {
            surfaces: LevelSurfaces::resolve(names, &data.surfaces),
            level,
            movers: Vec::new(),
            poses: DoorPoses::default(),
            data,
            registry: EntityRegistry::new(),
            pool: ParticlePool::new(),
        }
    }

    fn drain(&mut self, requests: &mut Vec<ImpactParticleRequest>) {
        drain_impact_effects(
            &mut self.registry,
            &mut self.pool,
            requests,
            ImpactEffects {
                data: &self.data,
                surfaces: &self.surfaces,
                level: &self.level,
                movers: &self.movers,
                poses: &self.poses,
            },
            collection,
        );
    }

    /// The effects one contact throws, in the order they are thrown.
    fn throws(&mut self, contact: ImpactParticleRequest) -> Vec<&'static str> {
        self.pool.clear();
        self.registry.push_impact_particle_request(contact);
        self.drain(&mut Vec::new());
        let mut thrown: Vec<_> = self.pool.iter().map(|piece| piece.collection).collect();
        thrown.dedup();
        thrown.into_iter().map(|sprite| EFFECTS[sprite]).collect()
    }
}

/// A ray's contact at `point` on something facing `normal`.
fn contact(point: Vec3, normal: Vec3) -> ImpactParticleRequest {
    ImpactParticleRequest {
        point,
        normal,
        direction: -normal,
        radius: 0.0,
        target: ImpactTarget::World,
        mover: None,
        shot: Default::default(),
        tick: 40,
        order: 3,
        age_secs: 0.1,
    }
}

/// Where each piece of a pool is and where it is going, in a fixed order.
fn pieces(pool: &ParticlePool) -> Vec<[f32; 6]> {
    let mut pieces: Vec<_> = pool
        .iter()
        .map(|piece| {
            let [x, y, z] = piece.position.to_array();
            let [vx, vy, vz] = piece.velocity.to_array();
            [x, y, z, vx, vy, vz]
        })
        .collect();
    pieces.sort_by(|a, b| a.partial_cmp(b).unwrap());
    pieces
}

#[test]
fn a_contact_throws_at_its_own_moment_along_its_shot() {
    let mut scene = Scene::new();
    let struck = ImpactParticleRequest {
        direction: Vec3::new(0.6, 0.0, -0.8),
        ..contact(Vec3::Y, Vec3::Z)
    };
    assert_eq!(scene.throws(struck.clone()), ["spores"]);

    let spores = effect("spores");
    let mut expected = ParticlePool::new();
    let throw = EffectThrow {
        effect: &spores,
        point: Vec3::Y + Vec3::Z * SURFACE_OFFSET,
        normal: Vec3::Z,
        struck: true,
        shot: Some(struck.direction),
        velocity: Vec3::ZERO,
        tick: struck.tick,
        order: struck.order,
        age: struck.age_secs,
    };
    expected.throw(&throw, collection);
    assert_eq!(pieces(&scene.pool), pieces(&expected));

    // Its tick and its place there tell it from any other at the same point.
    let first = pieces(&scene.pool);
    for other in [
        ImpactParticleRequest {
            tick: 41,
            ..struck.clone()
        },
        ImpactParticleRequest { order: 4, ..struck },
    ] {
        scene.throws(other);
        assert_ne!(pieces(&scene.pool), first);
    }
}

#[test]
fn a_weapon_that_adds_its_targets_own_effect_throws_a_second_burst() {
    let mut scene = Scene::new();
    let armed = |name: &str| {
        let mut contact = contact(Vec3::Y, Vec3::Z);
        contact.shot.weapon = Some(name.into());
        contact
    };
    assert_eq!(scene.throws(armed("arcs")), ["spores", "arc"]);

    scene.throws(armed("sprouts"));
    let mut thrown = pieces(&scene.pool);
    assert_eq!(thrown.len(), 8);
    thrown.dedup();
    assert_eq!(thrown.len(), 8, "no piece is another's double");
}

#[test]
fn a_world_contact_is_looked_up_where_it_lies() {
    let mut scene = Scene::new();
    let centre = |radius| ImpactParticleRequest {
        radius,
        ..contact(Vec3::Y + Vec3::Z * radius, Vec3::Z)
    };
    assert_eq!(scene.throws(centre(0.0)), ["spores"]);
    assert_eq!(scene.throws(centre(0.4)), ["spores"], "a projectile's");
    for nowhere in [
        contact(Vec3::Y + Vec3::Z * 3.0, Vec3::Z),
        contact(Vec3::Y, Vec3::ZERO),
        contact(Vec3::Y, Vec3::splat(f32::NAN)),
    ] {
        assert_eq!(scene.throws(nowhere), ["grit"]);
        assert!(scene.pool.iter().all(|piece| piece.position.is_finite()));
    }
    // A body before the wall never throws the wall's.
    let on_a_body = |target| ImpactParticleRequest {
        target,
        ..contact(Vec3::Y, Vec3::Z)
    };
    let grunt = ImpactTarget::Body("grunt".into());
    assert_eq!(scene.throws(on_a_body(grunt)), ["gore"]);
}

#[test]
fn a_mover_contact_throws_its_own_faces_effect_after_the_mover_has_gone() {
    let mut scene = Scene::new();
    scene.movers = vec![
        textured_door_slab(4, 0.1, 2.0, 1.0, MOSS),
        textured_door_slab(5, 0.1, 2.0, 1.0, PLAIN),
    ];
    let foot = Vec3::new(20.0, 0.0, 8.0);
    let point = foot + Vec3::new(-0.1, 1.0, 0.0);
    let struck = {
        let poses = DoorPoses::default().place(4, foot, Quat::IDENTITY);
        let world =
            CombinedCollisionWorld::new(&scene.level, &scene.movers, &poses, MovingBody::Nobody);
        spawn_impact_effect_at(
            &mut scene.registry,
            &ImpactContact::new(point, Vec3::NEG_X, None),
            &BurstSource {
                world: Some(&world),
                ..BurstSource::default()
            },
        );
        let mut requests = Vec::new();
        scene
            .registry
            .drain_impact_particle_requests_into(&mut requests);
        requests.remove(0)
    };
    // The drain is told no pose at all: the contact kept its place on the face.
    assert_eq!(scene.throws(struck.clone()), ["spores"]);

    let on = |mover_id| ImpactParticleRequest {
        mover: struck.mover.map(|face| MoverContact { mover_id, ..face }),
        ..struck.clone()
    };
    assert_eq!(scene.throws(on(5)), ["grit"]);
    assert_eq!(scene.throws(on(99)), ["grit"], "a mover not known here");
}

#[test]
fn a_burst_leaves_the_face_where_its_mover_is_drawn_and_draws_as_it_would_have() {
    let mut scene = Scene::new();
    scene.movers = vec![textured_door_slab(4, 0.1, 2.0, 1.0, MOSS)];
    let local = Vec3::new(-0.1, 1.0, 0.0);
    let struck = ImpactParticleRequest {
        mover: Some(MoverContact {
            mover_id: 4,
            point: local,
            normal: Vec3::NEG_X,
        }),
        ..contact(Vec3::new(20.0, 0.0, 8.0) + local, Vec3::NEG_X)
    };
    assert_eq!(scene.throws(struck.clone()), ["spores"]);
    let still = pieces(&scene.pool);

    // It has come 30 cm toward the shooter since.
    let shift = Vec3::new(-0.3, 0.0, 0.0);
    let foot = Vec3::new(20.0, 0.0, 8.0) + shift;
    scene.poses.set(4, foot, Quat::IDENTITY);
    assert_eq!(scene.throws(struck), ["spores"]);
    let moved = pieces(&scene.pool);
    assert_eq!(moved.len(), still.len());
    for (moved, still) in moved.iter().zip(&still) {
        assert!((moved[0] - still[0] - shift.x).abs() < 1e-4);
        assert!((1..6).all(|field| (moved[field] - still[field]).abs() < 1e-4));
    }
}

fn named_at(point: Vec3, normal: Vec3, direction: Vec3) -> ThrowSite {
    ThrowSite::Point {
        point,
        normal,
        direction,
    }
}

#[test]
fn an_effect_a_script_names_throws_from_the_facts_it_was_given() {
    let spores = effect("spores");
    let shot = Vec3::new(0.6, 0.0, -0.8);
    for (normal, direction, expected) in [
        (Vec3::Z, shot, (Vec3::Z, Vec3::Z, true, Some(shot))),
        (Vec3::Z, Vec3::ZERO, (Vec3::Z, Vec3::Z, true, None)),
        // No surface and no shot: up, off the point itself.
        (Vec3::ZERO, Vec3::ZERO, (Vec3::Y, Vec3::ZERO, false, None)),
    ] {
        let mut scene = Scene::new();
        let tick = scene.registry.advance_host_tick();
        scene.registry.set_hit_age_secs(-0.01);
        let site = named_at(Vec3::X, normal, direction);
        scene.registry.throw_named_effect("spores", &site);
        scene.drain(&mut Vec::new());

        let (off, normal, struck, shot) = expected;
        let mut thrown = ParticlePool::new();
        let throw = EffectThrow {
            effect: &spores,
            point: Vec3::X + off * SURFACE_OFFSET,
            normal,
            struck,
            shot,
            velocity: Vec3::ZERO,
            tick,
            order: 0,
            age: -0.01,
        };
        thrown.throw(&throw, collection);
        assert_eq!(pieces(&scene.pool), pieces(&thrown));
    }
}

/// A contact, a policy and two reactions all throw one effect from one point on
/// one tick.
#[test]
fn throws_at_one_point_on_one_tick_each_draw_their_own_burst_and_repeat() {
    let run = || {
        let mut scene = Scene::new();
        let tick = scene.registry.advance_host_tick();
        let (_, order) = scene.registry.next_throw_stamp();
        let at = Vec3::Y;
        let struck = ImpactParticleRequest {
            tick,
            order,
            age_secs: 0.0,
            ..contact(at, Vec3::Z)
        };
        scene.registry.push_impact_particle_request(struck.clone());
        let policy = named_at(at, Vec3::Z, struck.direction);
        scene.registry.throw_named_effect("spores", &policy);
        let mut met = ImpactContact::new(at, Vec3::Z, None);
        met.direction = struck.direction;
        let reaction = ThrowSite::Event {
            emitter: Emitter::Contacts(vec![met]),
            moment: Some(EventMoment {
                tick,
                age_secs: 0.0,
            }),
        };
        for _ in 0..2 {
            scene.registry.throw_named_effect("spores", &reaction);
        }
        scene.drain(&mut Vec::new());
        pieces(&scene.pool)
    };
    let first = run();
    assert_eq!(first, run());
    assert_eq!(first.len(), 4 * 4);
    let mut distinct = first;
    distinct.dedup();
    assert_eq!(distinct.len(), 4 * 4, "no piece is another's double");
}

#[test]
fn an_effect_this_peer_lacks_draws_nothing_and_warns_once() {
    let capture = LogCapture::start();
    let mut scene = Scene::new();
    let mut lost = contact(Vec3::Y, Vec3::Z);
    lost.shot.weapon = Some("lost".into());
    let named = named_at(Vec3::Y, Vec3::Z, Vec3::ZERO);
    for _ in 0..3 {
        scene.registry.throw_named_effect("nowhere", &named);
        assert_eq!(scene.throws(lost.clone()), ["spores"]);
    }
    capture.assert_logged_once(log::Level::Warn, "nowhere");
}

#[test]
fn a_warm_drain_allocates_nothing() {
    let mut scene = Scene::new();
    let mut requests = Vec::new();
    let weapon: Arc<str> = "arcs".into();
    let mut volley = |scene: &mut Scene| {
        for order in 0..32 {
            let mut contact = contact(Vec3::Y, Vec3::Z);
            contact.shot.weapon = Some(Arc::clone(&weapon));
            contact.order = order;
            scene.registry.push_impact_particle_request(contact);
        }
        scene.drain(&mut requests);
        assert_eq!(scene.pool.len(), 32 * 8);
        scene.pool.clear();
    };
    volley(&mut scene);
    let probe = AllocSnapshot::arm();
    volley(&mut scene);
    assert_eq!(probe.allocs_since(), 0);
}
