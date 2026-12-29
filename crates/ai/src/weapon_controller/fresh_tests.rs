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

// Regression: a crowd's first tick compiled every weapon again for each NPC.
#[test]
fn npcs_entering_together_share_what_a_weapon_compiled_and_keep_their_own_state() {
    let mut rifle_entity = mesh_descriptor(RIFLE, false);
    rifle_entity.weapon = Some(rifle());
    let descriptors = [gunner("grunt"), gunner("brute"), rifle_entity];
    let placements = ["grunt", "grunt", "brute"].map(|name| placement(name, &[]));
    let mut registry = EntityRegistry::new();
    apply_data_archetype_dispatch(
        &placements,
        &descriptors,
        &HashSet::new(),
        &mut registry,
        None,
    );
    let npcs: Vec<_> = registry
        .iter_with_kind(ComponentKind::Brain)
        .map(|(id, _)| id)
        .collect();
    let mut programs = BrainPrograms::new();
    programs.sync(&registry, &descriptors, 1, &mut HashSet::new());
    let mut controllers = AiWeaponControllers::default();
    controllers.sync(&mut registry, &programs, &descriptors, 1);

    let weapon = |npc: usize, name: &str| controllers.weapon(npcs[npc], name).unwrap();
    for name in ["grunt:claw", RIFLE] {
        assert!(
            Arc::ptr_eq(program(weapon(0, name)), program(weapon(1, name))),
            "{name} compiled once for both"
        );
    }
    assert!(Arc::ptr_eq(
        program(weapon(0, RIFLE)),
        program(weapon(2, RIFLE))
    ));
    assert!(
        !Arc::ptr_eq(
            program(weapon(0, "grunt:claw")),
            program(weapon(2, "brute:claw"))
        ),
        "each archetype's strike is its own"
    );

    let unfired = weapon(1, RIFLE).clone();
    let fired = controllers.weapon_mut(npcs[0], RIFLE).unwrap();
    fired.cooldown_remaining_ms = 80.0;
    controllers.sync(&mut registry, &programs, &descriptors, 1);
    let recovery = |npc: usize| {
        let weapon = controllers.weapon(npcs[npc], RIFLE).unwrap();
        weapon.cooldown_remaining_ms
    };
    assert_eq!((recovery(0), recovery(1)), (80.0, 0.0));
    assert_eq!(controllers.weapon(npcs[1], RIFLE), Some(&unfired));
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
