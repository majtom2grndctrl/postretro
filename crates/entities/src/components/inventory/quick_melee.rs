// Which of a pawn's quick-melee weapons it swings, by the weapon in its hand.
// See: context/lib/entity_model.md §Components (Weapon activations)

use serde::{Deserialize, Serialize};

use super::{Inventory, QUICK_MELEE_SLOT, WIELDABLE_SLOT_CAPACITY};
use crate::registry::EntityId;

/// Start slots a pawn's weapons fill. Each weapon it can start has its own: a
/// wieldable's is its firing slot, the pawn's own quick weapon's is
/// [`QUICK_MELEE_SLOT`], and any other quick weapon's follows the first wieldable
/// slot that names it. All quick weapons share one firing slot, so whatever keeps a
/// record per weapon, as a remote player's cadence does, keeps it by this.
pub const START_SLOT_CAPACITY: usize = QUICK_MELEE_SLOT + 1 + WIELDABLE_SLOT_CAPACITY;

/// What quick melee swings while one carried weapon is in hand.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum HandQuickMelee {
    /// The weapon was picked up and what it names not yet looked up: the pawn's own.
    #[default]
    Unresolved,
    /// The weapon names none: the pawn's own.
    Pawns,
    /// Nothing.
    Off,
    Weapon(EntityId),
}

impl Inventory {
    /// The weapon quick melee swings over the one in hand, or with none in hand.
    pub fn quick_melee(&self) -> Option<EntityId> {
        self.quick_melee_over_slot(self.active_slot)
    }

    /// The weapon quick melee swings while `hand_slot`'s is in hand. An empty slot,
    /// or none, leaves the hand empty.
    pub fn quick_melee_over_slot(&self, hand_slot: usize) -> Option<EntityId> {
        match self.choice_over_slot(hand_slot) {
            HandQuickMelee::Unresolved | HandQuickMelee::Pawns => self.own_quick_melee,
            HandQuickMelee::Off => None,
            HandQuickMelee::Weapon(weapon) => Some(weapon),
        }
    }

    /// The weapon quick melee swings while `hand`, one of the wieldables, is in hand.
    pub fn quick_melee_over(&self, hand: Option<EntityId>) -> Option<EntityId> {
        let slot =
            hand.and_then(|hand| self.wieldables.iter().position(|&item| item == Some(hand)));
        slot.map_or(self.own_quick_melee, |slot| {
            self.quick_melee_over_slot(slot)
        })
    }

    fn choice_over_slot(&self, hand_slot: usize) -> HandQuickMelee {
        match self.wieldables.get(hand_slot) {
            Some(Some(_)) => self.hand_quick_melee[hand_slot],
            _ => HandQuickMelee::Pawns,
        }
    }

    /// Every quick-melee weapon, each once: the pawn's own, then the others by the
    /// first wieldable slot that names them.
    pub fn quick_weapons(&self) -> impl Iterator<Item = EntityId> + '_ {
        (QUICK_MELEE_SLOT..START_SLOT_CAPACITY).filter_map(|slot| self.weapon_by_start_slot(slot))
    }

    /// Whether a carried weapon was never asked what it names for quick melee.
    pub fn has_unresolved_quick_melee(&self) -> bool {
        self.wieldables
            .iter()
            .zip(&self.hand_quick_melee)
            .any(|(item, choice)| item.is_some() && *choice == HandQuickMelee::Unresolved)
    }

    /// Start slot of the weapon quick melee swings while `hand_slot`'s is in hand.
    /// One that swings nothing answers with a slot that holds no weapon.
    pub fn quick_start_slot(&self, hand_slot: usize) -> usize {
        match self.choice_over_slot(hand_slot) {
            HandQuickMelee::Unresolved | HandQuickMelee::Pawns => QUICK_MELEE_SLOT,
            HandQuickMelee::Off => QUICK_MELEE_SLOT + 1 + hand_slot,
            HandQuickMelee::Weapon(weapon) if self.own_quick_melee == Some(weapon) => {
                QUICK_MELEE_SLOT
            }
            HandQuickMelee::Weapon(weapon) => {
                let first = (0..hand_slot)
                    .find(|&slot| self.choice_over_slot(slot) == HandQuickMelee::Weapon(weapon));
                QUICK_MELEE_SLOT + 1 + first.unwrap_or(hand_slot)
            }
        }
    }

    /// The weapon whose start slot is `start_slot`.
    pub fn weapon_by_start_slot(&self, start_slot: usize) -> Option<EntityId> {
        match start_slot.checked_sub(QUICK_MELEE_SLOT) {
            None => self.wieldables[start_slot],
            Some(0) => self.own_quick_melee,
            Some(past) => match self.choice_over_slot(past - 1) {
                HandQuickMelee::Weapon(weapon) if self.quick_start_slot(past - 1) == start_slot => {
                    Some(weapon)
                }
                _ => None,
            },
        }
    }

    pub fn quick_start_slots(&self) -> QuickStartSlots {
        QuickStartSlots(std::array::from_fn(|hand_slot| {
            self.quick_start_slot(hand_slot) as u8
        }))
    }
}

/// [`Inventory::quick_start_slot`] by hand slot, for a reader with no inventory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QuickStartSlots([u8; WIELDABLE_SLOT_CAPACITY]);

impl Default for QuickStartSlots {
    fn default() -> Self {
        Self([QUICK_MELEE_SLOT as u8; WIELDABLE_SLOT_CAPACITY])
    }
}

impl QuickStartSlots {
    pub fn over(self, hand_slot: u8) -> u8 {
        self.0
            .get(usize::from(hand_slot))
            .copied()
            .unwrap_or(QUICK_MELEE_SLOT as u8)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RIFLE: usize = 0;
    const CARBINE: usize = 2;
    const PISTOL: usize = 3;
    const BLADE: usize = 5;
    const BATON: usize = 6;
    const EMPTY: usize = 8;

    /// A rifle and a carbine that swing one knife, a pistol that names nothing, a
    /// blade that turns quick melee off, and a baton that names the player's fists.
    /// Returns them with the fists and the knife.
    fn arsenal() -> (Inventory, EntityId, EntityId) {
        let mut registry = crate::EntityRegistry::new();
        let mut spawn = || registry.spawn(crate::Transform::default());
        let (fists, knife) = (spawn(), spawn());
        let mut inventory = Inventory {
            own_quick_melee: Some(fists),
            ..Inventory::default()
        };
        for (slot, choice) in [
            (RIFLE, HandQuickMelee::Weapon(knife)),
            (CARBINE, HandQuickMelee::Weapon(knife)),
            (PISTOL, HandQuickMelee::Pawns),
            (BLADE, HandQuickMelee::Off),
            (BATON, HandQuickMelee::Weapon(fists)),
        ] {
            inventory.wieldables[slot] = Some(spawn());
            inventory.hand_quick_melee[slot] = choice;
        }
        (inventory, fists, knife)
    }

    #[test]
    fn each_weapon_in_hand_swings_its_own_choice_and_an_empty_hand_the_players() {
        let (mut inventory, fists, knife) = arsenal();
        for (slot, swung) in [
            (RIFLE, Some(knife)),
            (CARBINE, Some(knife)),
            (PISTOL, Some(fists)),
            (BLADE, None),
            (BATON, Some(fists)),
            (EMPTY, Some(fists)),
            (WIELDABLE_SLOT_CAPACITY, Some(fists)),
        ] {
            inventory.active_slot = slot;
            assert_eq!(inventory.quick_melee(), swung, "slot {slot}");
            assert_eq!(inventory.weapon_at(QUICK_MELEE_SLOT), swung, "slot {slot}");
            let hand = inventory.active_wieldable();
            assert_eq!(inventory.quick_melee_over(hand), swung, "slot {slot}");
        }
        // Whatever the slot was left saying, nothing is in it now.
        inventory.wieldables[BLADE] = None;
        assert_eq!(inventory.quick_melee_over_slot(BLADE), Some(fists));
        // Picked up, and what it names not yet looked up.
        inventory.hand_quick_melee[RIFLE] = HandQuickMelee::Unresolved;
        assert_eq!(inventory.quick_melee_over_slot(RIFLE), Some(fists));
    }

    #[test]
    fn every_startable_weapon_has_one_start_slot_of_its_own() {
        let (inventory, fists, knife) = arsenal();
        let slots = inventory.quick_start_slots();
        assert_eq!(slots.over(RIFLE as u8), slots.over(CARBINE as u8));
        for hand_slot in 0..WIELDABLE_SLOT_CAPACITY {
            let start_slot = usize::from(slots.over(hand_slot as u8));
            assert_eq!(
                inventory.weapon_by_start_slot(start_slot),
                inventory.quick_melee_over_slot(hand_slot),
                "slot {hand_slot}"
            );
        }
        let mut quick = Vec::new();
        for start_slot in 0..START_SLOT_CAPACITY {
            let weapon = inventory.weapon_by_start_slot(start_slot);
            if start_slot < QUICK_MELEE_SLOT {
                assert_eq!(weapon, inventory.wieldables[start_slot]);
            } else {
                quick.extend(weapon);
            }
        }
        assert_eq!(quick, [fists, knife]);
    }

    #[test]
    fn a_dead_weapon_leaves_nothing_of_its_choice_to_the_next_in_its_slot() {
        let (mut inventory, fists, knife) = arsenal();
        let blade = inventory.wieldables[BLADE].unwrap();
        let next = inventory.wieldables[PISTOL].take();
        assert!(!inventory.forget_dead(|_| true));
        assert!(inventory.forget_dead(|item| item != blade && item != knife));
        inventory.wieldables[BLADE] = next;
        for slot in [BLADE, RIFLE] {
            assert_eq!(inventory.quick_melee_over_slot(slot), Some(fists));
        }
        assert_eq!(inventory.quick_weapons().collect::<Vec<_>>(), [fists]);
    }
}
