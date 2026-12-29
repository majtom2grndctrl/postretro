// The quick weapon's place in the inventory: owned, and out of the player's
// reach but for its own command.

use super::*;
use postretro_entities::components::inventory::QUICK_MELEE_SLOT;
use postretro_entities::provenance::DescriptorProvenance;

#[test]
fn quick_melee_swings_its_weapon_whatever_the_hand_holds() {
    for (what, mut host) in [
        ("a rifle", Host::holding(rifle())),
        ("a blade", Host::holding(blade())),
        ("nothing", Host::empty_handed()),
    ] {
        let body = host.body(1.0);
        host.play(40, quick_taps(&[4]));
        assert_eq!(host.quick_started(), [4], "{what}");
        let dealt = host.damage(body);
        assert!((dealt - 20.0).abs() < 1e-3, "{what}: the knife's {dealt}");
        let swept = host.sweeps(80, quick_taps(&[50]));
        let window: Vec<_> = KNIFE_WINDOW.map(|tick| 50 + tick).collect();
        assert_eq!(swept, window, "{what}");
    }
}

#[test]
fn no_slot_key_reaches_the_quick_weapon_and_a_drop_leaves_it() {
    let mut host = Host::holding(rifle());
    let knife = host.quick.unwrap();
    let inventory = |host: &Host| {
        let registry = host.ctx.registry.borrow();
        registry
            .get_component::<Inventory>(host.pawn)
            .unwrap()
            .clone()
    };
    host.step(Hands {
        select: Some(QUICK_MELEE_SLOT),
        ..OPEN
    });
    host.play(20, |_| OPEN);
    assert_eq!(inventory(&host).active_slot, BLADE);
    for _ in 0..3 {
        host.step(Hands { drop: true, ..OPEN });
        host.step(OPEN);
    }
    let left = inventory(&host);
    assert_eq!(left.active_wieldable(), None, "fixture: both guns dropped");
    assert_eq!(left.quick_melee(), Some(knife));
    let start = host.tick;
    host.step(QUICK);
    assert_eq!(host.quick_started(), [start]);
}

/// Reload the mod with `choice` on its player and `added` among its entities.
/// Returns the name of the quick weapon the player then has.
fn reload_naming(
    host: &mut Host,
    choice: QuickMeleeChoice,
    added: Option<EntityTypeDescriptor>,
) -> Option<String> {
    let old = host.ctx.data_registry.borrow().entities.clone();
    let mut new = old.clone();
    new.extend(added);
    let mut inventories = new
        .iter_mut()
        .filter_map(|entity| entity.inventory.as_mut());
    inventories.next().unwrap().quick_melee = choice;
    host.commit(&old, new);
    crate::scripting::builtins::refresh_quick_melee(
        &mut host.ctx.registry.borrow_mut(),
        &host.ctx.data_registry.borrow().entities,
    );
    let registry = host.ctx.registry.borrow();
    let inventory = registry.get_component::<Inventory>(host.pawn).unwrap();
    host.quick = inventory.quick_melee();
    let provenance = registry.get_component::<DescriptorProvenance>(host.quick?);
    Some(provenance.unwrap().canonical_name.clone())
}

#[test]
fn a_reload_of_the_mod_gives_the_player_the_quick_weapon_it_names_now() {
    let mut host = Host::holding(rifle());
    let knife = host.quick.unwrap();
    let sword = weapon_type("sword", blade());
    let choice = QuickMeleeChoice::Weapon("sword".to_string());
    let name = reload_naming(&mut host, choice, Some(sword));
    assert_eq!(name.as_deref(), Some("sword"));
    assert!(!host.ctx.registry.borrow().exists(knife));
    assert_eq!(reload_naming(&mut host, QuickMeleeChoice::Off, None), None);
}

#[test]
fn a_player_who_names_no_quick_weapon_punches_with_the_engines_fists() {
    let mut host = Host::holding(rifle());
    let body = host.body(1.0);
    let fists = postretro_entities::data_descriptors::fists_entity();
    let name = reload_naming(&mut host, QuickMeleeChoice::Omitted, Some(fists));
    assert_eq!(name.as_deref(), Some("fists"));
    let start = host.tick;
    host.play(start + 40, |tick| if tick == start { QUICK } else { OPEN });
    assert_eq!(host.quick_started(), [start]);
    let dealt = host.damage(body);
    assert!((dealt - 15.0).abs() < 1e-3, "one punch: {dealt}");
}
