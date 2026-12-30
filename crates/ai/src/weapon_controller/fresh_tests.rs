// What NPCs that enter together hold in common of their weapons, and what each
// keeps for itself. NPCs here spawn as a map's placements do.
// See: context/lib/entity_model.md §7c

use postretro_entities::EntityTypeDescriptor;
use postretro_foundation::CompiledActivation;
use postretro_sim::scripting::builtins::data_archetype::apply_data_archetype_dispatch;
use postretro_sim::scripting::builtins::data_archetype_test_fixtures::{
    behavior_enemy_descriptor, mesh_descriptor, placement, weapon_attack,
};
use serde_json::json;

use super::fresh::FreshWeapons;
use super::*;

const RIFLE: &str = "rifle";

fn rifle() -> WeaponDescriptor {
    serde_json::from_value(json!({
        "damage": 1, "range": 20, "resolution": "projectile",
        "primary": { "trigger": "press", "recoveryMs": 100, "steps": [{ "kind": "shot" }] },
        "projectile": {
            "speed": 20, "radius": 0.1, "lifetimeMs": 1000,
            "visual": { "body": { "kind": "sprite", "sprite": "fx/bolt.png" } }
        }
    }))
    .expect("a projectile weapon")
}

/// An archetype with its own `claw` strike and an attack that fires the rifle.
fn gunner(name: &str) -> EntityTypeDescriptor {
    let mut descriptor = behavior_enemy_descriptor(name);
    let graph = Arc::make_mut(descriptor.behavior.as_mut().unwrap());
    graph.attacks.insert("shot".into(), weapon_attack(RIFLE));
    descriptor
}

fn program(weapon: &WeaponComponent) -> &Arc<CompiledActivation> {
    let programs = &weapon.activation_programs;
    programs.primary.as_ref().expect("its action compiles")
}

/// A crowd of `grunts` of one kind and one `brute`, placed on one tick, and the
/// weapons that tick built for them.
struct Crowd {
    registry: EntityRegistry,
    programs: BrainPrograms,
    descriptors: [EntityTypeDescriptor; 3],
    controllers: AiWeaponControllers,
    grunts: Vec<EntityId>,
    brute: EntityId,
    built: usize,
}

impl Crowd {
    fn entering(grunts: usize) -> Self {
        let mut rifle_entity = mesh_descriptor(RIFLE, false);
        rifle_entity.weapon = Some(rifle());
        let descriptors = [gunner("grunt"), gunner("brute"), rifle_entity];
        let mut placements = vec![placement("grunt", &[]); grunts];
        placements.push(placement("brute", &[]));
        let mut registry = EntityRegistry::new();
        apply_data_archetype_dispatch(
            &placements,
            &descriptors,
            &HashSet::new(),
            &mut registry,
            None,
        );
        let mut npcs: Vec<_> = registry
            .iter_with_kind(ComponentKind::Brain)
            .map(|(id, _)| id)
            .collect();
        assert_eq!(npcs.len(), grunts + 1);
        let brute = npcs.pop().unwrap();
        let mut programs = BrainPrograms::new();
        programs.sync(&registry, &descriptors, 1, &mut HashSet::new());
        let mut crowd = Self {
            registry,
            programs,
            descriptors,
            controllers: AiWeaponControllers::default(),
            grunts: npcs,
            brute,
            built: 0,
        };
        crowd.built = crowd.tick();
        crowd
    }

    /// One tick's weapon setup; how many weapons it built.
    fn tick(&mut self) -> usize {
        let before = WEAPONS_BUILT.get();
        self.controllers
            .sync(&mut self.registry, &self.programs, &self.descriptors, 1);
        WEAPONS_BUILT.get() - before
    }

    fn weapon(&self, npc: EntityId, name: &str) -> &WeaponComponent {
        self.controllers.weapon(npc, name).unwrap()
    }
}

// Regression: a crowd's first tick compiled every weapon again for each NPC.
#[test]
fn a_crowd_entering_together_builds_each_weapon_once_however_many_it_is() {
    for grunts in [2, 60] {
        let mut crowd = Crowd::entering(grunts);
        // A claw for each of the two kinds, and the one rifle both fire.
        assert_eq!(crowd.built, 3, "{grunts} of one kind and one of another");
        assert_eq!(crowd.tick(), 0, "{grunts}: they keep what they hold");

        let first = crowd.grunts[0];
        for name in ["grunt:claw", RIFLE] {
            for &npc in &crowd.grunts {
                assert!(
                    Arc::ptr_eq(
                        program(crowd.weapon(first, name)),
                        program(crowd.weapon(npc, name))
                    ),
                    "{name} compiled once for all {grunts}"
                );
            }
        }
        assert!(Arc::ptr_eq(
            program(crowd.weapon(first, RIFLE)),
            program(crowd.weapon(crowd.brute, RIFLE))
        ));
        assert!(
            !Arc::ptr_eq(
                program(crowd.weapon(first, "grunt:claw")),
                program(crowd.weapon(crowd.brute, "brute:claw"))
            ),
            "each archetype's strike is its own"
        );
    }
}

#[test]
fn npcs_that_share_a_weapons_program_keep_their_own_state() {
    let mut crowd = Crowd::entering(2);
    let [fires, waits] = crowd.grunts[..] else {
        unreachable!("two of them");
    };
    let unfired = crowd.weapon(waits, RIFLE).clone();
    let fired = crowd.controllers.weapon_mut(fires, RIFLE).unwrap();
    fired.cooldown_remaining_ms = 80.0;
    crowd.tick();
    let recovery = |npc| crowd.weapon(npc, RIFLE).cooldown_remaining_ms;
    assert_eq!((recovery(fires), recovery(waits)), (80.0, 0.0));
    assert_eq!(crowd.weapon(waits, RIFLE), &unfired);
}

#[test]
fn a_copied_weapon_is_the_one_its_descriptor_name_and_incarnation_ask_for() {
    let mut fresh = FreshWeapons::default();
    let first = Arc::new(rifle());
    let mut stronger = rifle();
    stronger.damage = 9.0;
    let stronger = Arc::new(stronger);

    for (descriptor, name, incarnation) in [
        (&first, "a", 0),
        (&first, "a", 3),
        (&first, "b", 0),
        (&stronger, "a", 0),
    ] {
        let mut weapon = fresh.weapon(descriptor, name, incarnation);
        assert!(Arc::ptr_eq(&weapon.descriptor, descriptor));
        assert_eq!(weapon.incarnation, incarnation);
        assert_eq!(
            weapon.component,
            WeaponComponent::from_descriptor_with_canonical(descriptor, Some(name)),
            "{name} as its descriptor makes it"
        );
        // Nothing a holder does reaches the next copy.
        weapon.component.cooldown_remaining_ms = 50.0;
        weapon.attack_name = Some("shot".into());
        assert_eq!(
            fresh.weapon(descriptor, name, incarnation).attack_name,
            None
        );
    }
}
