// The applied attack mode on the host: the per-player value and `attackMode.is`
// read per player by player events, across selection and the active-slot repoint.
// See: context/lib/scripting.md §5 (Per-player engine slots), §12 (Player events)

use postretro_entities::components::inventory::Inventory;
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::{EntityId, EntityTypeDescriptor, SlotValue, Transform};
use postretro_foundation::{IrNode, Seat, WeaponDescriptor};
use postretro_scripting_core::data_descriptors::PlayerEventEdge;
use postretro_scripting_core::player_slots::{PlayerSlot, player_slot_value};
use postretro_test_log_capture::LogCapture;
use serde_json::json;

use super::tests::{World, input, on_player, player_event};

const ENTERED: f32 = 1.0;
const LEFT: f32 = 10.0;
const START: f32 = 100.0;

fn weapon(name: &str, modes: &[&str]) -> EntityTypeDescriptor {
    let modes: Vec<_> = modes.iter().map(|mode| json!({ "name": mode })).collect();
    let weapon: WeaponDescriptor = serde_json::from_value(json!({
        "damage": 10.0,
        "range": 20.0,
        "resolution": "hitscan",
        "primary": { "trigger": "press", "recoveryMs": 100.0, "steps": [{ "kind": "shot" }] },
        "modes": modes,
    }))
    .unwrap();
    EntityTypeDescriptor {
        canonical_name: Some(name.to_owned()),
        ghost: false,
        faction: None,
        tolerance: None,
        inventory: None,
        light: None,
        emitter: None,
        npc_movement: None,
        movement: None,
        weapon: Some(weapon.validate().unwrap()),
        weapon_speed: None,
        touchable: None,
        mesh: None,
        health: None,
        behavior: None,
        life_states: None,
        equipment: None,
        arms: None,
    }
}

fn is_mode(mode: &str) -> IrNode {
    input(&format!("player.inAttackMode:{mode}"))
}

/// Slot 0 a rifle listing `semi` then `burst`, slot 1 a cannon listing `burst`
/// then `shot` (so `burst` sits at a different index), slot 2 a modeless pistol,
/// slot 3 empty. Each starts in its first listed mode.
const RIFLE: usize = 0;
const CANNON: usize = 1;
const PISTOL: usize = 2;
const EMPTY: usize = 3;

struct Squad {
    world: World,
    pawns: [EntityId; 2],
}

impl Squad {
    fn new() -> Self {
        let world = World::new();
        world
            .script_ctx
            .data_registry
            .borrow_mut()
            .replace_entity_types(vec![
                weapon("rifle", &["semi", "burst"]),
                weapon("cannon", &["burst", "shot"]),
                weapon("pistol", &[]),
            ]);
        let descriptors = world.script_ctx.data_registry.borrow().entities.clone();
        let pawns = [Seat(1), Seat(2)].map(|seat| {
            let pawn = world.spawn_player(Some(seat), START);
            let mut registry = world.script_ctx.registry.borrow_mut();
            let mut inventory = Inventory::default();
            for (slot, descriptor) in descriptors.iter().enumerate() {
                let entity = registry.spawn(Transform::default());
                let component = WeaponComponent::from_descriptor_with_canonical(
                    descriptor.weapon.as_ref().unwrap(),
                    descriptor.canonical_name.as_deref(),
                );
                registry.set_component(entity, component).unwrap();
                inventory.wieldables[slot] = Some(entity);
            }
            registry.set_component(pawn, inventory).unwrap();
            pawn
        });
        Self { world, pawns }
    }

    /// `becomes(attackMode.is(burst))` deals `ENTERED`, and
    /// `becomes(not(attackMode.is(burst)))` deals `LEFT`, to the changing player.
    fn install(&mut self) {
        self.world.install(
            vec![
                on_player("entered", "applyDamage", json!({ "amount": ENTERED })),
                on_player("left", "applyDamage", json!({ "amount": LEFT })),
            ],
            vec![
                player_event(PlayerEventEdge::Becomes, is_mode("burst"), &["entered"]),
                player_event(
                    PlayerEventEdge::Becomes,
                    IrNode::Not {
                        x: Box::new(is_mode("burst")),
                    },
                    &["left"],
                ),
            ],
        );
        assert!(!self.world.table.is_empty());
    }

    fn active_weapon(&self, player: usize) -> EntityId {
        let registry = self.world.script_ctx.registry.borrow();
        registry
            .get_component::<Inventory>(self.pawns[player])
            .unwrap()
            .active_wieldable()
            .unwrap()
    }

    /// Apply `mode` (an index into the active weapon's list) to `player`'s
    /// active weapon, as an applied selection does.
    fn select(&self, player: usize, mode: u8) {
        let weapon = self.active_weapon(player);
        let mut registry = self.world.script_ctx.registry.borrow_mut();
        let mut component = registry
            .get_component::<WeaponComponent>(weapon)
            .unwrap()
            .clone();
        component.applied_mode = Some(mode);
        registry.set_component(weapon, component).unwrap();
    }

    /// Repoint `player`'s active slot, as a completed switch does.
    fn repoint(&self, player: usize, slot: usize) {
        let mut registry = self.world.script_ctx.registry.borrow_mut();
        let mut inventory = registry
            .get_component::<Inventory>(self.pawns[player])
            .unwrap()
            .clone();
        inventory.active_slot = slot;
        registry
            .set_component(self.pawns[player], inventory)
            .unwrap();
    }

    /// Damage each player took since the last call.
    fn fired(&self) -> [f32; 2] {
        self.pawns.map(|pawn| {
            let lost = START - self.world.health(pawn);
            self.world.set_health(pawn, START);
            lost
        })
    }

    fn value(&self, player: usize) -> Option<SlotValue> {
        player_slot_value(
            &self.world.script_ctx.registry.borrow(),
            PlayerSlot::AttackMode,
            self.pawns[player],
        )
    }

    fn number(&self, mode: &str) -> f32 {
        self.world
            .script_ctx
            .data_registry
            .borrow()
            .attack_mode_numbers()
            .number(mode)
            .unwrap() as f32
    }
}

// V1: the condition fires once for the changing player only, on two weapons
// listing `burst` at different positions.
#[test]
fn attack_mode_condition_fires_for_the_changing_player() {
    let mut squad = Squad::new();
    squad.install();
    squad.world.tick();
    // First observation: both in semi, so only the negated condition fires.
    assert_eq!(squad.fired(), [LEFT, LEFT]);
    assert_eq!(
        squad.value(0),
        Some(SlotValue::Number(squad.number("semi")))
    );

    squad.select(0, 1);
    squad.world.tick();
    assert_eq!(squad.fired(), [ENTERED, 0.0]);
    assert_eq!(
        squad.value(0),
        Some(SlotValue::Number(squad.number("burst")))
    );
    squad.world.tick();
    assert_eq!(squad.fired(), [0.0, 0.0]);

    // The other player reaches burst on the cannon, where it is listed first.
    squad.repoint(1, CANNON);
    squad.world.tick();
    assert_eq!(squad.fired(), [0.0, ENTERED]);
    assert_eq!(squad.value(1), squad.value(0));
}

// V2 (research O9): switching to a weapon in burst fires at the repoint,
// switching between two weapons both in burst fires nothing, and an empty hand
// or a modeless weapon reads false for every mode.
#[test]
fn attack_mode_value_follows_the_repoint() {
    let mut squad = Squad::new();
    squad.install();
    squad.world.tick();
    squad.fired();

    squad.repoint(0, CANNON);
    squad.world.tick();
    assert_eq!(squad.fired(), [ENTERED, 0.0]);

    // Rifle in burst too: the repoint between two weapons in burst is silent.
    squad.repoint(0, RIFLE);
    squad.select(0, 1);
    squad.world.tick();
    squad.fired();
    squad.repoint(0, CANNON);
    squad.world.tick();
    assert_eq!(squad.fired(), [0.0, 0.0]);

    for slot in [PISTOL, EMPTY] {
        squad.repoint(0, slot);
        squad.world.tick();
        assert_eq!(squad.fired(), [LEFT, 0.0], "slot {slot}");
        assert_eq!(squad.value(0), Some(SlotValue::Number(0.0)), "slot {slot}");
        squad.repoint(0, CANNON);
        squad.world.tick();
        assert_eq!(squad.fired(), [ENTERED, 0.0], "slot {slot}");
    }
}

// A condition naming a mode no weapon lists does not install; nor does one
// naming a mode a reload removed, whose number then matches no listed mode.
#[test]
fn unlisted_attack_mode_condition_fails_install() {
    let capture = LogCapture::start();
    let errors = |needle: &str| {
        capture
            .records()
            .into_iter()
            .filter(|record| record.level == log::Level::Error && record.message.contains(needle))
            .count()
    };
    let mut squad = Squad::new();
    squad.world.install(
        vec![on_player(
            "entered",
            "applyDamage",
            json!({ "amount": ENTERED }),
        )],
        vec![player_event(
            PlayerEventEdge::Becomes,
            is_mode("charge"),
            &["entered"],
        )],
    );
    assert!(squad.world.table.is_empty());
    assert_eq!(errors("no weapon lists attack mode `charge`"), 1);
    assert_eq!(errors("condition failed to bind"), 1);

    squad
        .world
        .script_ctx
        .data_registry
        .borrow_mut()
        .replace_entity_types(vec![weapon("rifle", &["auto", "burst"])]);
    squad.world.install(
        vec![on_player(
            "entered",
            "applyDamage",
            json!({ "amount": ENTERED }),
        )],
        vec![player_event(
            PlayerEventEdge::Becomes,
            is_mode("semi"),
            &["entered"],
        )],
    );
    assert!(squad.world.table.is_empty());
    assert_eq!(errors("no weapon lists attack mode `semi`"), 1);
}
