// The dev mod's own rocket, flown at a wall, at a body and into nothing: what
// its trail and its blast name, and what each end of a flight throws.
// See: context/lib/entity_model.md §8

use std::collections::BTreeSet;
use std::path::Path;

use postretro_entities::components::health::HealthComponent;
use postretro_entities::components::projectile::ProjectileComponent;
use postretro_entities::provenance::{DescriptorProvenance, DescriptorSpawnPath};
use postretro_entities::{EntityId, LiveFriendlyFire, ScriptCtx, Transform};
use postretro_foundation::{
    ENGINE_BLOOD, ENGINE_CHIPS, HealthDescriptor, HitboxDescriptor, ParticleEffect,
    WeaponDescriptor, WeaponImpactThrow,
};
use postretro_level_format::sprite_collection::sprite_name_fault;
use postretro_scripting_core::primitives_registry::PrimitiveRegistry;
use postretro_stage_timing::TimingGate;

use super::*;
use crate::collision::CollisionWorld;
use crate::collision::test_movers::DoorPoses;
use crate::scripting_systems::hit_zones::HitZoneStore;
use crate::scripting_systems::mesh_anim::MeshClipTables;
use crate::startup::lifecycle::tests::{script_ctx, test_app};
use crate::startup::surface_report::InstalledSurfaces;

const ROCKET: &str = "reference_rocket";
const DUMMY: &str = "target_dummy";
/// Engine concrete, so the wall throws chips of its own.
const WALL: &str = "walls/concrete_03";
const TICK: f32 = 1.0 / 60.0;
/// The rocket starts this far before the wall.
const RUN_UP: f32 = 6.0;

/// The dev mod's effects, surfaces and entities, with no level.
struct DevMod {
    ctx: ScriptCtx,
    weapon: WeaponDescriptor,
}

impl DevMod {
    fn load() -> Self {
        let mut app = test_app();
        let ctx = script_ctx(&app);
        let mut primitives = PrimitiveRegistry::new();
        crate::scripting::primitives::register_all(&mut primitives, ctx.clone());
        let manifest = crate::coop_fixture_tests::initialize_dev_mod(&mut app, &primitives);
        {
            let mut data = ctx.data_registry.borrow_mut();
            data.replace_particles(manifest.particles.clone());
            data.replace_surfaces(manifest.surfaces.clone());
            data.replace_impact_defaults(manifest.impact_defaults.clone());
        }
        let weapon = manifest
            .entities
            .iter()
            .find(|entity| entity.canonical_name.as_deref() == Some(ROCKET))
            .and_then(|entity| entity.weapon.clone())
            .expect("the dev mod declares its rocket launcher");
        Self { ctx, weapon }
    }

    fn effect(&self, name: &str) -> ParticleEffect {
        let data = self.ctx.data_registry.borrow();
        let effect = data.particles.get(name);
        effect
            .unwrap_or_else(|| panic!("`{name}` is registered"))
            .clone()
    }

    fn trail(&self) -> ParticleEffect {
        let projectile = self.weapon.projectile.as_ref().expect("it fires rockets");
        self.effect(projectile.visual.trail.as_deref().expect("with a trail"))
    }

    fn blast(&self) -> ParticleEffect {
        match &self.weapon.impact.as_ref().expect("with a blast").particles {
            WeaponImpactThrow::Add(name) => self.effect(name),
            WeaponImpactThrow::Replace(name) => {
                panic!("`{name}` hides what the target throws")
            }
        }
    }

    /// A dummy whose box spans the wall's height, two metres before it.
    fn stand_a_dummy(&self) {
        let mut registry = self.ctx.registry.borrow_mut();
        let dummy = registry.spawn(Transform {
            position: Vec3::new(0.0, 1.5, 2.0),
            ..Transform::default()
        });
        let health = HealthComponent::from_descriptor(&HealthDescriptor {
            max: 48.0,
            hitbox: Some(HitboxDescriptor {
                half_extents: [0.5, 1.0, 0.5],
                offset: None,
            }),
            ..HealthDescriptor::default()
        });
        registry.set_component(dummy, health).unwrap();
        registry
            .set_component(
                dummy,
                DescriptorProvenance {
                    canonical_name: DUMMY.to_owned(),
                    owned_components: BTreeSet::new(),
                    map_overrides: BTreeSet::new(),
                    spawn_path: DescriptorSpawnPath::MapPlacement,
                },
            )
            .unwrap();
    }

    /// The launcher's own rocket, in the air and flying at the wall.
    fn launch(&self, remaining_lifetime: f32) -> EntityId {
        let projectile = self.weapon.projectile.as_ref().expect("it fires rockets");
        let mut registry = self.ctx.registry.borrow_mut();
        let owner_pawn = registry.spawn(Transform {
            position: Vec3::new(0.0, 1.5, 50.0),
            ..Transform::default()
        });
        let owner_weapon = registry.spawn(Transform::default());
        let rocket = registry.spawn(Transform {
            position: Vec3::new(0.0, 1.5, RUN_UP),
            ..Transform::default()
        });
        registry
            .set_component(
                rocket,
                ProjectileComponent {
                    source_sounds: None,
                    predicted_visible: true,
                    source_action: None,
                    source_shot: None,
                    direction: [0.0, 0.0, -1.0],
                    speed: projectile.speed,
                    radius: projectile.radius,
                    remaining_range: 100.0,
                    remaining_lifetime,
                    damage: 1.0,
                    knockback_impulse: [0.0; 3],
                    credit_source: "test.rocket".to_owned(),
                    damage_type: None,
                    owner_pawn,
                    owner_life: 0,
                    owner_faction: None,
                    owner_weapon,
                    attackerless: false,
                    spawned: false,
                    predicted_shot_id: None,
                    elapsed_flight_age: 0.0,
                    flipbook_active: false,
                    impact_light: None,
                    splash: None,
                    source_weapon: Some(ROCKET.to_owned()),
                    source_mode: None,
                    activation: None,
                },
            )
            .unwrap();
        rocket
    }

    /// Fly a rocket to its end, then show what it threw for half a second.
    fn fly(&self, remaining_lifetime: f32) -> Flight {
        let collision = wall();
        let hit_zones = HitZoneStore::new();
        let rocket = self.launch(remaining_lifetime);
        let mut contacts = 0;
        for _ in 0..60 {
            let landed = crate::sim::advance(
                &self.ctx.registry,
                LiveFriendlyFire::engine_defaults(),
                &CombinedCollisionWorld::new(
                    &collision,
                    &[],
                    &DoorPoses::default(),
                    MovingBody::Nobody,
                ),
                &hit_zones,
                0.0,
                TICK,
                &mut |_| {},
            );
            contacts += landed.len();
        }
        assert!(!self.ctx.registry.borrow().exists(rocket), "it has ended");

        let mut state = PresentationState::new();
        {
            let data = self.ctx.data_registry.borrow();
            for layer in data.particles.iter().flat_map(|effect| &*effect.layers) {
                state.particle_render.register_sprite(&layer.sprite);
            }
            state.surfaces = InstalledSurfaces::of_textures(&[WALL.to_owned()], &data);
        }
        let mut flight = Flight {
            contacts,
            first_frame: Vec::new(),
            seen: BTreeSet::new(),
            state,
        };
        let world = PresentationWorld {
            script_ctx: &self.ctx,
            level: None,
            collision: &collision,
            movers: &[],
            mesh_clip_tables: &MeshClipTables::new(),
            hit_zone_store: &hit_zones,
            environment_volumes: &Default::default(),
            environment_fluids: &Default::default(),
            net_endpoint: None,
        };
        let cpu = PresentationCpu::new(TimingGate::OFF);
        for frame in 0..30 {
            let step = FrameStep {
                span: StepSpan::Whole,
                frame_dt: TICK,
                alpha: 1.0,
                presentation_tick: 0.0,
                mover_poses: &DoorPoses::default(),
                collision_budget: CollisionBudget::UNLIMITED,
            };
            emit_particles(&mut flight.state, world, step, &cpu);
            step_particles(&mut flight.state, world, step, &cpu);
            let pool = &flight.state.particle_pool;
            let drawn: Vec<usize> = pool.iter().map(|view| view.collection).collect();
            flight.seen.extend(&drawn);
            if frame == 0 {
                flight.first_frame = drawn;
            }
        }
        flight
    }
}

struct Flight {
    contacts: usize,
    /// The collection each particle of the first frame draws from.
    first_frame: Vec<usize>,
    /// Every collection drawn over the half second.
    seen: BTreeSet<usize>,
    state: PresentationState,
}

impl Flight {
    fn collections(&self, effect: &ParticleEffect) -> BTreeSet<usize> {
        effect
            .layers
            .iter()
            .map(|layer| {
                let found = self.state.particle_render.find_collection(&layer.sprite);
                found.expect("every sprite was registered")
            })
            .collect()
    }

    /// The first frame's particles of the layers drawing `sprite`.
    fn thrown(&self, sprite: &str) -> usize {
        let collection = self.state.particle_render.find_collection(sprite);
        self.first_frame
            .iter()
            .filter(|&&drawn| Some(drawn) == collection)
            .count()
    }

    /// One contact threw `blast` and `answer` once each, and nothing besides.
    fn assert_threw(&self, blast: &ParticleEffect, answer: &ParticleEffect) {
        assert_eq!(self.contacts, 1);
        assert_eq!(
            self.seen,
            &self.collections(blast) | &self.collections(answer),
            "every layer of both, and no other effect"
        );
        let mut counted = 0;
        for layer in blast.layers.iter().chain(&*answer.layers) {
            let sharing = blast.layers.iter().chain(&*answer.layers);
            let alone = sharing.filter(|other| other.sprite == layer.sprite).count() == 1;
            // A layer whose fewest pieces, thrown twice, pass its most.
            let [least, most] = layer.burst.map(|end| end as usize);
            if alone && layer.delay_ms.max == 0.0 && least * 2 > most {
                let thrown = self.thrown(&layer.sprite);
                assert!(
                    (least..=most).contains(&thrown),
                    "`{}` threw {thrown} once",
                    layer.sprite
                );
                counted += 1;
            }
        }
        assert!(counted >= 2, "some layers must tell one throw from two");
    }
}

/// A wall at z = 0 facing +Z.
fn wall() -> CollisionWorld {
    CollisionWorld::from_textured_triangles_for_test(
        [
            [-10.0, -10.0, 0.0],
            [10.0, -10.0, 0.0],
            [10.0, 10.0, 0.0],
            [-10.0, 10.0, 0.0],
        ]
        .map(Vec3::from)
        .to_vec(),
        vec![[0, 1, 2], [0, 2, 3]],
        vec![0, 0],
        vec![WALL.to_owned()],
    )
}

/// Resolved in the dev mod's own folder, so none falls back on engine art.
#[test]
fn the_dev_rockets_trail_and_blast_name_effects_whose_art_the_dev_mod_ships() {
    let dev = DevMod::load();
    let textures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content/dev/textures");
    let (trail, blast) = (dev.trail(), dev.blast());
    assert_ne!(trail.name, blast.name);
    for effect in [&trail, &blast] {
        for layer in effect.layers.iter() {
            let fault = sprite_name_fault(&[&textures], &layer.sprite);
            assert!(
                fault.is_none(),
                "`{}`: \"{}\" {}",
                effect.name,
                layer.sprite,
                fault.unwrap()
            );
        }
    }
}

#[test]
fn a_dev_rocket_throws_its_blast_once_beside_what_it_strikes() {
    let dev = DevMod::load();
    let blast = dev.blast();

    dev.fly(4.0).assert_threw(&blast, &dev.effect(ENGINE_CHIPS));

    dev.stand_a_dummy();
    dev.fly(4.0).assert_threw(&blast, &dev.effect(ENGINE_BLOOD));
}

#[test]
fn a_dev_rocket_that_expires_in_flight_throws_nothing() {
    let dev = DevMod::load();
    let speed = dev.weapon.projectile.as_ref().unwrap().speed;
    let flight = dev.fly(RUN_UP * 0.5 / speed);
    assert_eq!(flight.contacts, 0);
    assert!(flight.seen.is_empty(), "{:?}", flight.seen);
}
