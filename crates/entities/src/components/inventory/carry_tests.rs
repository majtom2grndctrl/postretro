// Which switch goes on in the next level's inventory, and which ends.

use super::*;

const LEFT: [u32; 3] = [3, 4, 5];
const HEIRS: [u32; 3] = [13, 14, 15];

fn holding(weapons: [u32; 3]) -> Inventory {
    let mut inventory = Inventory::default();
    for (slot, weapon) in inventory.wieldables.iter_mut().zip(weapons) {
        *slot = Some(EntityId::from_raw(weapon));
    }
    inventory
}

fn heir_of(weapon: EntityId) -> Option<EntityId> {
    let slot = LEFT.iter().position(|&left| left == weapon.to_raw())?;
    Some(EntityId::from_raw(HEIRS[slot]))
}

fn switching() -> Inventory {
    let mut left = holding(LEFT);
    left.begin_switch(2, 250);
    left
}

#[test]
fn a_switch_goes_on_between_the_same_slots() {
    let mut arrived = holding(HEIRS);
    assert!(arrived.go_on_switching(&switching(), heir_of));
    let mut expected = holding(HEIRS);
    expected.begin_switch(2, 250);
    assert_eq!(arrived, expected);
}

#[test]
fn a_switch_ends_where_a_slot_holds_another_weapon() {
    for changed in [0, 2] {
        let mut arrived = holding(HEIRS);
        arrived.wieldables[changed] = Some(EntityId::from_raw(99));
        assert!(!arrived.go_on_switching(&switching(), heir_of), "{changed}");
        let ended = (arrived.switch_target, arrived.switch_raise_ms);
        assert_eq!(ended, (None, None));
    }
    let mut arrived = holding(HEIRS);
    arrived.active_slot = 1;
    let before = arrived.clone();
    assert!(!arrived.go_on_switching(&switching(), heir_of));
    assert_eq!(arrived, before, "another slot is in hand");
}

// Past the repoint the origin alone is left, for the raise to say where it came from.
#[test]
fn a_raise_keeps_the_slot_it_came_from() {
    let mut left = switching();
    left.active_slot = 2;
    left.end_switch();
    let mut arrived = holding(HEIRS);
    arrived.active_slot = 2;
    assert!(!arrived.go_on_switching(&left, heir_of));
    assert_eq!(arrived.switch_origin, Some(0));

    arrived.wieldables[0] = Some(EntityId::from_raw(99));
    assert!(!arrived.go_on_switching(&left, heir_of));
    assert_eq!(arrived.switch_origin, None, "another weapon is there");
}
