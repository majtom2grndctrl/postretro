//! A connected client's first start on a weapon it acquired, reacquired or
//! carried fires the host instance's mode, with no correction: a pickup into a
//! holstered slot, a same-weapon reacquire into the slot it left, and the
//! carried loadout across a level transition, a checkpoint and a join seed. An
//! owner selection the host has not applied when the loadout is harvested
//! yields to the carried mode.
// See: context/lib/networking.md §Session-state ledger · §Combat authority
use postretro_combat_model::CarriedState;
use postretro_foundation::Seat;
use postretro_foundation::defense::DefenseVocabulary;

use super::*;
use crate::SeatTable;
use crate::loadout_wire::{HostGear, carried_to_wire, check_join_loadout};
use crate::scripting::builtins::net_descriptor::spawn_net_slot_pawn_with_carried_loadout;
use crate::scripting::map_entity::MapEntity;
use crate::scripting::save_files::LoadoutRecord;

fn placement() -> MapEntity {
    MapEntity {
        map_ordinal: None,
        classname: "player_spawn".to_string(),
        origin: Vec3::ZERO,
        angles: Vec3::ZERO,
        key_values: Default::default(),
        tags: Vec::new(),
    }
}

/// How a carried loadout reaches the next level.
#[derive(Clone, Copy, Debug)]
enum Carry {
    /// The ledger harvest a level unload runs.
    LevelTransition,
    /// The harvest of one leaving client's seat, restored when it rejoins.
    Disconnect,
    /// The same harvest, saved to the character file and restored from it.
    Checkpoint,
    /// The client's join seed, checked against the host's mod.
    JoinSeed,
}

impl Rig {
    /// The host pawn's carry, harvested as a level unload or checkpoint does,
    /// or for one leaving seat.
    fn harvest(&self, one_seat: bool) -> CarriedState {
        let mut seats = SeatTable::local_only();
        seats.bind_pawn(&mut self.host.borrow_mut(), Seat(0), self.host_pawn);
        if one_seat {
            seats.harvest_seat(&self.host.borrow(), Seat(0), &[]);
        } else {
            seats.harvest_bound_pawns(&self.host.borrow(), &[]);
        }
        seats
            .carried_state(Seat(0))
            .expect("the seat carries its pawn's loadout")
            .clone()
    }

    /// The carry `path` delivers to the next level.
    fn carry(&self, path: Carry) -> CarriedState {
        let harvested = self.harvest(matches!(path, Carry::Disconnect));
        match path {
            Carry::LevelTransition | Carry::Disconnect => harvested,
            Carry::Checkpoint => {
                let json =
                    serde_json::to_string(&LoadoutRecord::from_carried(Some(&harvested))).unwrap();
                let record: LoadoutRecord = serde_json::from_str(&json).unwrap();
                let mut warnings = Vec::new();
                let restored = record.to_carried(&mut warnings).unwrap();
                assert!(warnings.is_empty(), "{warnings:?}");
                restored
            }
            Carry::JoinSeed => {
                let wire = carried_to_wire(Some(&harvested)).unwrap();
                let defense = DefenseVocabulary::default();
                let mut seen = std::collections::BTreeSet::new();
                let resources = postretro_foundation::resources::ResourceVocabulary {
                    resources: self
                        .host_descriptors
                        .iter()
                        .filter_map(|d| d.weapon.as_ref()?.ammo.as_ref()?.resolved_resource_name())
                        .filter(|name| seen.insert(name.clone()))
                        .map(
                            |name| postretro_foundation::resources::ResourceDeclaration {
                                name,
                                max: postretro_foundation::NumberOrIr::Literal(10_000.0),
                                refill: None,
                            },
                        )
                        .collect(),
                };
                let gear = HostGear::new(&self.host_descriptors, &defense, &resources, &[]);
                let mut warnings = Vec::new();
                let checked = check_join_loadout(&wire, &gear, &mut warnings).unwrap();
                assert!(warnings.is_empty(), "{warnings:?}");
                checked
            }
        }
    }

    /// The next level: a fresh host composes the owner's pawn from `carried`,
    /// and the owner joins it with nothing in flight.
    fn next_level(rig: Rig, carried: &CarriedState) -> Rig {
        let host = Rc::new(RefCell::new(EntityRegistry::new()));
        let host_pawn = spawn_net_slot_pawn_with_carried_loadout(
            &placement(),
            &rig.host_descriptors,
            &mut host.borrow_mut(),
            None,
            Some(carried),
        )
        .expect("the host composes the carried pawn");
        let mut owners = MovementOwners::new();
        owners.set(host_pawn, CLIENT);
        Rig::rejoin(Rig {
            host,
            host_pawn,
            owners,
            ..rig
        })
    }

    /// The host pawn takes `weapon` into `slot`, as a pickup leaves it.
    fn host_acquire(&mut self, slot: usize, weapon: EntityId) -> Option<EntityId> {
        let mut host = self.host.borrow_mut();
        let mut inventory = host
            .get_component::<Inventory>(self.host_pawn)
            .unwrap()
            .clone();
        let previous = inventory.wieldables[slot].replace(weapon);
        host.set_component(self.host_pawn, inventory).unwrap();
        previous
    }

    /// A rifle instance outside every inventory, applied to `mode` and with no
    /// switch hold: what another player's drop leaves (sim
    /// `selection_and_drop_on_one_tick_carry_the_mode`).
    fn host_dropped_rifle(&mut self, mode: u8) -> EntityId {
        let descriptor = weapon_of(&self.host_descriptors, "rifle");
        let mut host = self.host.borrow_mut();
        let weapon = spawn_weapon(&mut host, &descriptor, "rifle");
        host_apply_mode(&mut host, weapon, mode);
        assert_eq!(
            host.get_component::<WeaponComponent>(weapon)
                .unwrap()
                .mode_switch_hold_until,
            None
        );
        weapon
    }

    fn switch_and_fire(&mut self, slot: u8) {
        self.run(&[Input {
            slot: Some(slot),
            fire: Fire::Press,
            ..Input::default()
        }]);
        self.settle();
    }
}

// L3, and P7's netcode half (O18): a weapon another player left in `long`,
// picked up into a holstered slot, fires `long` on the client's first start
// after switching to it, with no correction, even inside the switch delay the
// dropper's selection started.
#[test]
fn client_acquired_weapon_fires_its_host_mode() {
    let mut rig = Rig::new(&ALL, &ALL, 200, 3);
    let dropped = rig.host_dropped_rifle(2);
    rig.host_acquire(2, dropped);
    rig.settle();
    assert_eq!(rig.client_mode(2).as_deref(), Some("long"));
    assert_eq!(
        rig.client_mode(0).as_deref(),
        Some("semi"),
        "slot 0 keeps its own"
    );
    rig.switch_and_fire(2);
    assert_eq!(
        rig.client_shots.first(),
        Some(&(rig.client_base + 4 * rig.latency + 40, 200.0)),
        "the first start fires on the tick it is pressed, in `long`"
    );
    rig.shots_agree();
    assert!(rig.host_corrections.is_empty());
    rig.modes_agree(2, "long");
}

// L4 (O16): the client leaves the rifle it selected `burst` on holstered; on
// one tick that instance drops and another instance of the rifle, in `long`,
// takes its slot. The first start after switching to it fires `long`. A
// selection the owner presses after the next such pickup, before its row
// lands, applies to the picked-up instance on the host; the row's older mode
// never rewinds the owner on the way to the host's answer.
#[test]
fn same_canonical_reacquire_adopts_the_picked_up_mode() {
    let mut rig = Rig::new(&ALL, &ALL, 0, 3);
    rig.run(&[select(1)]);
    rig.run(&[Input {
        slot: Some(1),
        ..Input::default()
    }]);
    rig.settle();
    rig.modes_agree(0, "burst");
    let replacement = rig.host_dropped_rifle(2);
    let old = rig.host_acquire(0, replacement).unwrap();
    rig.host.borrow_mut().despawn(old).unwrap();
    rig.settle();
    assert_eq!(rig.client_mode(0).as_deref(), Some("long"));
    rig.switch_and_fire(0);
    assert_eq!(rig.client_shots.first().map(|shot| shot.1), Some(200.0));
    rig.shots_agree();
    rig.modes_agree(0, "long");

    let replacement = rig.host_dropped_rifle(2);
    let old = rig.host_acquire(0, replacement).unwrap();
    rig.host.borrow_mut().despawn(old).unwrap();
    let pressed = rig.client_modes.len();
    rig.run(&[select(0)]);
    rig.settle();
    assert!(
        rig.client_modes[pressed..]
            .iter()
            .all(|mode| mode.as_deref() == Some("semi")),
        "the owner never rewinds to the picked-up instance's older mode: {:?}",
        &rig.client_modes[pressed..]
    );
    rig.modes_agree(0, "semi");
    rig.run(&[fire()]);
    rig.settle();
    assert_eq!(rig.client_shots.last().map(|shot| shot.1), Some(100.0));
    rig.shots_agree();
}

// L5: a holstered rifle carried in `long` across a level transition, a
// checkpoint and a join seed fires `long` on the client's first start after
// switching to it, with no correction.
#[test]
fn carried_mode_reaches_a_client_holstered_slot() {
    for path in [Carry::LevelTransition, Carry::Checkpoint, Carry::JoinSeed] {
        let mut rig = Rig::new(&ALL, &ALL, 0, 3);
        rig.run(&[select(2)]);
        rig.run(&[Input {
            slot: Some(1),
            ..Input::default()
        }]);
        rig.settle();
        rig.modes_agree(0, "long");
        {
            let mut host = rig.host.borrow_mut();
            let mut inventory = host
                .get_component::<Inventory>(rig.host_pawn)
                .unwrap()
                .clone();
            inventory.active_slot = 1;
            host.set_component(rig.host_pawn, inventory).unwrap();
        }
        let carried = rig.carry(path);
        assert_eq!(carried.modes[0].as_deref(), Some("long"), "{path:?}");
        assert_eq!(carried.modes[1], None, "a modeless pistol carries no mode");
        let mut rig = Rig::next_level(rig, &carried);
        rig.modes_agree(0, "long");
        rig.switch_and_fire(0);
        assert_eq!(
            rig.client_shots.first().map(|shot| shot.1),
            Some(200.0),
            "{path:?}"
        );
        rig.shots_agree();
        rig.modes_agree(0, "long");
    }
}

// L7 (O6, O20): a selection the host has not applied when the loadout is
// harvested leaves host and owner on the carried mode in the next level, with
// nothing pending on the owner; one the host applied by the harvest is carried.
#[test]
fn unapplied_selection_yields_to_the_carried_mode() {
    for path in [
        Carry::LevelTransition,
        Carry::Disconnect,
        Carry::Checkpoint,
        Carry::JoinSeed,
    ] {
        let mut rig = Rig::new(&ALL, &ALL, 0, 6);
        rig.run(&[select(2)]);
        assert_eq!(rig.client_mode(0).as_deref(), Some("long"));
        assert_eq!(rig.host_mode(0).as_deref(), Some("semi"), "not yet applied");
        let carried = rig.carry(path);
        assert_eq!(carried.modes[0].as_deref(), Some("semi"), "{path:?}");
        let mut rig = Rig::next_level(rig, &carried);
        rig.modes_agree(0, "semi");
        rig.run(&[fire()]);
        rig.settle();
        assert_eq!(rig.client_shots.first().map(|shot| shot.1), Some(100.0));
        rig.shots_agree();

        // Applied on the exit tick: the host holds `long`, the owner's press
        // still unanswered.
        let mut rig = Rig::new(&ALL, &ALL, 0, 6);
        rig.run(&[select(2)]);
        while rig.host_mode(0).as_deref() != Some("long") {
            rig.tick(IDLE);
        }
        assert!(
            rig.selections.is_pending(),
            "the acknowledgement is in flight"
        );
        let carried = rig.carry(path);
        assert_eq!(carried.modes[0].as_deref(), Some("long"), "{path:?}");
        let mut rig = Rig::next_level(rig, &carried);
        rig.modes_agree(0, "long");
        rig.run(&[fire()]);
        rig.settle();
        assert_eq!(rig.client_shots.first().map(|shot| shot.1), Some(200.0));
        rig.shots_agree();
    }
}

// L6: every carry path keeps the mode by name: a level transition, a
// disconnect and rejoin, a checkpoint's character save and a join seed. A
// character carried before a content change that lists new modes ahead of the
// carried one restores the carried mode.
#[test]
fn carried_mode_survives_every_carry_path() {
    for path in [
        Carry::LevelTransition,
        Carry::Disconnect,
        Carry::Checkpoint,
        Carry::JoinSeed,
    ] {
        for reordered in [false, true] {
            let mut rig = Rig::new(&ALL, &ALL, 0, 3);
            rig.run(&[select(3)]);
            rig.settle();
            rig.modes_agree(0, "charge");
            let carried = rig.carry(path);
            assert_eq!(carried.modes[0].as_deref(), Some("charge"), "{path:?}");
            if reordered {
                let mut descriptor = rifle(&["spare", "lob", "semi", "burst", "long", "charge"], 0);
                rig.host_numbers.stamp(&mut descriptor);
                for entry in &mut rig.host_descriptors {
                    if entry.canonical_name.as_deref() == Some("rifle") {
                        entry.weapon = Some(descriptor.clone());
                    }
                }
            }
            let rig = Rig::next_level(rig, &carried);
            rig.modes_agree(0, "charge");
            let host = rig.host.borrow();
            let weapon = host
                .get_component::<WeaponComponent>(rig.host_weapon(0))
                .unwrap();
            assert_eq!(
                weapon.applied_mode,
                Some(if reordered { 5 } else { 3 }),
                "{path:?}: restored by name, at its new index"
            );
        }
    }
}
