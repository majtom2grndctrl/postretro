// Guns that name a quick-melee weapon of their own, in one player's hands: which each
// swings, and that its recovery and swing are the weapon's, not the gun's, while the
// count it spends is the player's.
// See: context/lib/entity_model.md §Components (Weapon activations)

use super::*;
use crate::scripting::builtins::net_descriptor::spawn_net_slot_pawn_with_carried_loadout;
use crate::scripting::builtins::{acquire_wieldable_at_for_test, refresh_quick_melee};
use postretro_combat_model::CarriedState;
use postretro_entities::provenance::DescriptorProvenance;
use postretro_scripting_core::data_descriptors::EntityTypeDescriptor;

const RIFLE: usize = BLADE;
const PISTOL: usize = GUN;
const LAUNCHER: usize = 2;
/// The bayonet recovers 60 ticks after each start and shows its swing for 30.
const BAYONET_RECOVERY: u32 = 60;
const BAYONET_SWING: u32 = 30;

/// Slower and stronger than the player's own knife, with direct ammo good for two swings.
fn bayonet() -> Value {
    json!({
        "damage": 35, "range": 2, "resolution": "melee",
        "primary": { "trigger": "press", "recoveryMs": 990, "steps": [{
            "kind": "strike", "name": "jab", "arc": 100, "swingMs": 500,
            "window": { "startMs": 50, "endMs": 100 },
        }] },
        "ammo": {
            "resource": { "kind": "resource", "name": "bayonet_charge" },
            "costPerShot": 1,
        },
    })
}

fn names(name: &str) -> QuickMeleeChoice {
    QuickMeleeChoice::Weapon(name.to_string())
}

fn choose(entities: &mut [EntityTypeDescriptor], gun: &str, choice: QuickMeleeChoice) {
    let gun = entities
        .iter_mut()
        .find(|entity| entity.canonical_name.as_deref() == Some(gun));
    gun.unwrap().weapon.as_mut().unwrap().quick_melee = choice;
}

/// A player whose own quick melee is the knife, with a rifle that names the bayonet, a
/// pistol that chooses `pistol`, and a launcher that turns quick melee off.
fn arsenal(pistol: QuickMeleeChoice) -> Host {
    let mut host = Host::of_mod(rifle(), Some(knife()), None, |entities| {
        entities.push(weapon_type("bayonet", bayonet()));
        entities.push(weapon_type("launcher", gun()));
        choose(entities, "blade", names("bayonet"));
        choose(entities, "gun", pistol);
        choose(entities, "launcher", QuickMeleeChoice::Off);
        let player = entities[0].inventory.as_mut().unwrap();
        player.loadout.push("launcher".to_string());
    });
    // The fixture's one quick weapon is not what these tests follow.
    host.quick = None;
    {
        let vocab = std::sync::Arc::new(postretro_foundation::resources::ResourceVocabulary {
            resources: vec![postretro_foundation::resources::ResourceDeclaration {
                name: "bayonet_charge".to_string(),
                max: postretro_foundation::NumberOrIr::Literal(2.0),
                refill: Some(postretro_foundation::resources::ResourceRefillDeclaration {
                    per_second: postretro_foundation::NumberOrIr::Literal(0.01),
                    delay_ms: postretro_foundation::NumberOrIr::Literal(60000.0),
                }),
            }],
        });
        let mut registry = host.ctx.registry.borrow_mut();
        registry.set_resource_vocabulary(vocab.clone());
        let reserve = postretro_entities::AmmoReserve::from_vocabulary(&vocab);
        registry.set_component(host.pawn, reserve).unwrap();
    }
    host
}

impl Host {
    fn inventory(&self) -> Inventory {
        let registry = self.ctx.registry.borrow();
        registry
            .get_component::<Inventory>(self.pawn)
            .unwrap()
            .clone()
    }

    fn name_of(&self, weapon: EntityId) -> String {
        let registry = self.ctx.registry.borrow();
        let provenance = registry.get_component::<DescriptorProvenance>(weapon);
        provenance.unwrap().canonical_name.clone()
    }

    /// The names of every quick weapon the player carries.
    fn quick_names(&self) -> Vec<String> {
        let inventory = self.inventory();
        inventory
            .quick_weapons()
            .map(|weapon| self.name_of(weapon))
            .collect()
    }

    fn quick_named(&self, name: &str) -> (EntityId, WeaponComponent) {
        let weapon = self
            .inventory()
            .quick_weapons()
            .find(|&weapon| self.name_of(weapon) == name)
            .unwrap_or_else(|| panic!("no {name} among {:?}", self.quick_names()));
        let registry = self.ctx.registry.borrow();
        let component = registry.get_component::<WeaponComponent>(weapon).unwrap();
        (weapon, component.clone())
    }

    /// Put `slot` in hand, which these guns do at once.
    fn hold(&mut self, slot: usize) {
        self.step(Hands {
            select: Some(slot),
            ..OPEN
        });
        while self.inventory().active_slot != slot || self.inventory().switch_target.is_some() {
            self.step(OPEN);
        }
        self.step(OPEN);
    }

    /// Tap quick melee now. Returns the name of the weapon it started.
    fn swing(&mut self) -> Option<String> {
        let tick = self.tick;
        self.step(QUICK);
        self.inventory()
            .quick_weapons()
            .find(|&weapon| {
                let registry = self.ctx.registry.borrow();
                let weapon = registry.get_component::<WeaponComponent>(weapon).unwrap();
                let cursor = weapon.state.activation_cursor();
                cursor.is_some_and(|cursor| cursor.token.start_tick == tick)
            })
            .map(|weapon| self.name_of(weapon))
    }

    fn wait(&mut self, ticks: u32) {
        self.play(self.tick + ticks - 1, |_| OPEN);
    }

    fn drop_from_hand(&mut self) -> EntityId {
        let dropped = self.inventory().active_wieldable().unwrap();
        self.step(Hands { drop: true, ..OPEN });
        assert!(!self.inventory().carries(dropped), "fixture: it dropped");
        dropped
    }
}

#[test]
fn quick_melee_swings_what_the_gun_in_hand_names_and_the_players_own_with_none() {
    let mut host = arsenal(QuickMeleeChoice::Omitted);
    assert_eq!(host.quick_names(), ["knife", "bayonet"]);
    for (slot, swung, damage) in [
        (RIFLE, Some("bayonet"), 35.0),
        (PISTOL, Some("knife"), 20.0),
        (LAUNCHER, None, 0.0),
    ] {
        host.hold(slot);
        let body = host.body(1.0);
        assert_eq!(host.swing().as_deref(), swung, "slot {slot}");
        host.wait(LIVE);
        let dealt = host.damage(body);
        assert!((dealt - damage).abs() < 1e-3, "slot {slot}: {dealt}");
        host.ctx.registry.borrow_mut().despawn(body).unwrap();
        host.wait(BAYONET_RECOVERY);
    }
    for _ in 0..3 {
        host.drop_from_hand();
        host.step(OPEN);
    }
    assert_eq!(host.inventory().active_wieldable(), None, "fixture");
    assert_eq!(host.quick_names(), ["knife"]);
    assert_eq!(host.swing().as_deref(), Some("knife"));
}

#[test]
fn two_guns_that_name_one_weapon_share_it_and_its_recovery() {
    let mut host = arsenal(names("bayonet"));
    let (bayonet, _) = host.quick_named("bayonet");
    assert_eq!(host.quick_names(), ["knife", "bayonet"]);
    let start = host.tick;
    assert_eq!(host.swing().as_deref(), Some("bayonet"));
    host.wait(LIVE);
    host.hold(PISTOL);
    assert_eq!(host.inventory().quick_melee(), Some(bayonet));
    assert!(host.tick < start + BAYONET_RECOVERY - BUFFER, "fixture");
    assert_eq!(host.swing(), None, "still the bayonet's recovery");
    host.wait(start + BAYONET_RECOVERY - host.tick);
    assert_eq!(host.swing().as_deref(), Some("bayonet"));
}

#[test]
fn switching_guns_neither_skips_a_quick_weapons_recovery_nor_refills_what_it_spends() {
    let mut host = arsenal(QuickMeleeChoice::Omitted);
    let start = host.tick;
    assert_eq!(host.swing().as_deref(), Some("bayonet"));
    host.wait(BAYONET_SWING);
    let left = |host: &Host| {
        let (_, bayonet) = host.quick_named("bayonet");
        let charge = host
            .ctx
            .registry
            .borrow()
            .get_component::<postretro_entities::AmmoReserve>(host.pawn)
            .unwrap()
            .available("bayonet_charge") as f32;
        (bayonet.cooldown_remaining_ms, charge)
    };
    let before = left(&host);
    assert!((before.1 - 1.0).abs() < 1e-3, "fixture: {before:?}");
    // Over the pistol the knife is its own weapon, with nothing to recover from.
    host.hold(PISTOL);
    assert_eq!(host.swing().as_deref(), Some("knife"));
    host.hold(LAUNCHER);
    let away = left(&host);
    let ticks = (host.tick - start) as f32 - 1.0;
    let recovered = 990.0 - ticks * DT * 1000.0;
    assert!(
        (away.0 - recovered).abs() < 1.0,
        "{away:?} is not {recovered}"
    );
    assert!((away.1 - 1.0).abs() < 1e-3, "{away:?}");
    host.hold(RIFLE);
    assert!(host.tick < start + BAYONET_RECOVERY - BUFFER, "fixture");
    assert_eq!(host.swing(), None);
    host.wait(start + BAYONET_RECOVERY - host.tick);
    assert_eq!(host.swing().as_deref(), Some("bayonet"));
}

#[test]
fn a_switch_ends_a_quick_swing_which_does_not_come_back_with_the_gun() {
    use crate::weapon::shown_swing::quick_swing;
    for held in [1, LIVE] {
        let mut host = arsenal(QuickMeleeChoice::Omitted);
        let body = host.body(1.0);
        let start = host.tick;
        assert_eq!(host.swing().as_deref(), Some("bayonet"));
        host.wait(held);
        let shows = |host: &Host| quick_swing(&host.ctx.registry.borrow(), host.pawn).is_some();
        assert!(shows(&host), "fixture");
        host.hold(PISTOL);
        assert!(!shows(&host));
        host.hold(RIFLE);
        assert!(host.tick < start + BAYONET_SWING, "fixture");
        while host.tick < start + BAYONET_SWING {
            host.step(OPEN);
            assert!(!shows(&host), "tick {}", host.tick - start);
        }
        let dealt = host.damage(body);
        let landed = if held == 1 { 0.0 } else { 35.0 };
        assert!((dealt - landed).abs() < 1e-3, "cut after {held}: {dealt}");
    }
}

#[test]
fn a_dropped_gun_takes_the_weapon_only_it_names_and_brings_one_back() {
    let mut host = arsenal(QuickMeleeChoice::Omitted);
    let (bayonet, _) = host.quick_named("bayonet");
    let rifle = host.drop_from_hand();
    assert_eq!(host.quick_names(), ["knife"]);
    assert!(!host.ctx.registry.borrow().exists(bayonet));

    let registry = host.ctx.registry.clone();
    assert!(acquire_wieldable_at_for_test(
        &mut registry.borrow_mut(),
        host.pawn,
        RIFLE,
        rifle,
    ));
    host.step(OPEN);
    assert_eq!(host.quick_names(), ["knife", "bayonet"]);
    host.hold(RIFLE);
    assert_eq!(host.swing().as_deref(), Some("bayonet"));

    // The pistol names it too, so it outlives the rifle, swing and all but its cut.
    let mut host = arsenal(names("bayonet"));
    let (bayonet, _) = host.quick_named("bayonet");
    host.swing();
    host.drop_from_hand();
    assert_eq!(host.quick_names(), ["knife", "bayonet"]);
    let (kept, component) = host.quick_named("bayonet");
    assert_eq!(kept, bayonet);
    assert!(component.state.activation_cursor().is_none());
    assert!(component.cooldown_remaining_ms > 900.0);
}

#[test]
fn a_gun_picked_up_with_an_empty_hand_mid_swing_lets_that_swing_land() {
    let mut host = arsenal(QuickMeleeChoice::Omitted);
    let rifle = host.drop_from_hand();
    host.drop_from_hand();
    host.drop_from_hand();
    host.wait(2);
    let body = host.body(1.0);
    assert_eq!(host.swing().as_deref(), Some("knife"));
    let registry = host.ctx.registry.clone();
    let pawn = host.pawn;
    acquire_wieldable_at_for_test(&mut registry.borrow_mut(), pawn, RIFLE, rifle);
    host.step(OPEN);
    let (bayonet, _) = host.quick_named("bayonet");
    assert_eq!(host.inventory().quick_melee(), Some(bayonet), "fixture");
    host.wait(LIVE);
    let dealt = host.damage(body);
    assert!((dealt - 20.0).abs() < 1e-3, "the knife's {dealt}");
    assert_eq!(host.swing().as_deref(), Some("bayonet"));
}

#[test]
fn a_reload_of_the_mod_reaches_what_the_guns_in_play_name() {
    let mut host = arsenal(QuickMeleeChoice::Omitted);
    let (knife, _) = host.quick_named("knife");
    let (bayonet, _) = host.quick_named("bayonet");
    host.swing();
    let reload = |host: &mut Host, rifle: QuickMeleeChoice, pistol: QuickMeleeChoice| {
        let old = host.ctx.data_registry.borrow().entities.clone();
        let mut new = old.clone();
        choose(&mut new, "blade", rifle);
        choose(&mut new, "gun", pistol);
        host.commit(&old, new);
        refresh_quick_melee(
            &mut host.ctx.registry.borrow_mut(),
            &host.ctx.data_registry.borrow().entities,
        );
    };
    // The bayonet moves to the pistol in the middle of its recovery.
    reload(&mut host, QuickMeleeChoice::Omitted, names("bayonet"));
    let (moved, component) = host.quick_named("bayonet");
    assert_eq!(moved, bayonet);
    assert!(component.cooldown_remaining_ms > 900.0);
    assert_eq!(host.inventory().quick_melee(), Some(knife));
    assert_eq!(
        host.inventory().quick_melee_over_slot(PISTOL),
        Some(bayonet)
    );

    reload(&mut host, QuickMeleeChoice::Off, QuickMeleeChoice::Omitted);
    assert_eq!(host.quick_names(), ["knife"]);
    assert!(!host.ctx.registry.borrow().exists(bayonet));
    assert_eq!(host.swing(), None);
}

#[test]
fn a_player_restored_with_the_guns_they_carried_has_what_those_name() {
    let host = arsenal(QuickMeleeChoice::Omitted);
    let carried = CarriedState {
        wieldables: std::array::from_fn(|slot| (slot == 4).then(|| "blade".to_string())),
        active_slot: 4,
        ..CarriedState::default()
    };
    let descriptors = host.ctx.data_registry.borrow().entities.clone();
    let mut registry = host.ctx.registry.borrow_mut();
    let pawn = spawn_net_slot_pawn_with_carried_loadout(
        &placement("player_spawn", &[]),
        &descriptors,
        &mut registry,
        None,
        Some(&carried),
    )
    .unwrap();
    let inventory = registry.get_component::<Inventory>(pawn).unwrap().clone();
    drop(registry);
    let names: Vec<_> = inventory
        .quick_weapons()
        .map(|weapon| host.name_of(weapon))
        .collect();
    assert_eq!(names, ["knife", "bayonet"]);
    assert_eq!(
        inventory.quick_melee().map(|weapon| host.name_of(weapon)),
        Some("bayonet".to_string())
    );
    assert!(!inventory.has_unresolved_quick_melee());
}
