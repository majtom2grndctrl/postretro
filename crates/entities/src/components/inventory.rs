// Pawn-owned ordered wieldable instances and their committed switch state.
// See: context/lib/entity_model.md §2

use serde::{Deserialize, Serialize};

use crate::registry::EntityId;

/// Engine ceiling on pawn-owned wieldable slots. No longer tied to the ten
/// number-row bindings; a pawn's authored limit (`inventory.slots`) defaults to
/// [`DEFAULT_WIELDABLE_SLOTS`] and may range from `1` to this ceiling.
pub const WIELDABLE_SLOT_CAPACITY: usize = 64;
/// Default authored `inventory.slots` when omitted.
pub const DEFAULT_WIELDABLE_SLOTS: u8 = 10;
/// Firing slot of the quick-melee weapons, just past the ones a player can
/// select. Nothing that walks `wieldables` ever meets it.
pub const QUICK_MELEE_SLOT: usize = WIELDABLE_SLOT_CAPACITY;

/// Serde adapters for `[T; WIELDABLE_SLOT_CAPACITY]` (serde derives arrays only
/// up to length 32). `deserialize_boxed` builds on the heap so large row types
/// never allocate on the stack.
pub mod fixed_slot_array {
    use std::fmt;
    use std::marker::PhantomData;

    use serde::de::{SeqAccess, Visitor};
    use serde::ser::SerializeSeq;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<S, T, const N: usize>(array: &[T; N], serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
        T: Serialize,
    {
        let mut seq = serializer.serialize_seq(Some(N))?;
        for item in array {
            seq.serialize_element(item)?;
        }
        seq.end()
    }

    pub fn deserialize<'de, D, T, const N: usize>(deserializer: D) -> Result<[T; N], D::Error>
    where
        D: Deserializer<'de>,
        T: Deserialize<'de>,
    {
        let boxed = deserialize_boxed::<D, T, N>(deserializer)?;
        Ok(*boxed)
    }

    pub fn deserialize_boxed<'de, D, T, const N: usize>(
        deserializer: D,
    ) -> Result<Box<[T; N]>, D::Error>
    where
        D: Deserializer<'de>,
        T: Deserialize<'de>,
    {
        struct ArrayVisitor<T, const N: usize>(PhantomData<T>);

        impl<'de, T: Deserialize<'de>, const N: usize> Visitor<'de> for ArrayVisitor<T, N> {
            type Value = Box<[T; N]>;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(formatter, "an array of {N} elements")
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                let mut items = Vec::with_capacity(N);
                while items.len() < N {
                    match seq.next_element()? {
                        Some(item) => items.push(item),
                        None => {
                            return Err(serde::de::Error::invalid_length(items.len(), &self));
                        }
                    }
                }
                if seq.next_element::<serde::de::IgnoredAny>()?.is_some() {
                    return Err(serde::de::Error::invalid_length(N + 1, &self));
                }
                items
                    .into_boxed_slice()
                    .try_into()
                    .map_err(|_| serde::de::Error::invalid_length(N, &self))
            }
        }

        deserializer.deserialize_seq(ArrayVisitor::<T, N>(PhantomData))
    }

    pub mod boxed {
        use super::*;

        pub fn serialize<S, T, const N: usize>(
            array: &Box<[T; N]>,
            serializer: S,
        ) -> Result<S::Ok, S::Error>
        where
            S: Serializer,
            T: Serialize,
        {
            super::serialize(array.as_ref(), serializer)
        }

        pub fn deserialize<'de, D, T, const N: usize>(
            deserializer: D,
        ) -> Result<Box<[T; N]>, D::Error>
        where
            D: Deserializer<'de>,
            T: Deserialize<'de>,
        {
            super::deserialize_boxed(deserializer)
        }
    }
}

fn default_max_slots() -> u8 {
    DEFAULT_WIELDABLE_SLOTS
}

fn default_hand_quick_melee() -> [HandQuickMelee; WIELDABLE_SLOT_CAPACITY] {
    [HandQuickMelee::Unresolved; WIELDABLE_SLOT_CAPACITY]
}

/// Warning-once latch excluded from [`Inventory`] equality so recording a
/// diagnostic never triggers inventory replacement or quick-melee settling.
#[derive(Debug, Clone, Copy, Default)]
pub struct DiagnosticLatch(pub bool);

impl PartialEq for DiagnosticLatch {
    fn eq(&self, _other: &Self) -> bool {
        true
    }
}

impl Eq for DiagnosticLatch {}

mod carry;
mod quick_melee;
pub use quick_melee::{HandQuickMelee, QuickStartSlots, START_SLOT_CAPACITY};

/// Ordered pawn-owned wieldable instances.
///
/// The active slot remains the outgoing instance until lowering completes. The
/// optional target records an accepted in-flight switch; input cursor and dwell
/// state intentionally do not belong in simulation state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Inventory {
    #[serde(with = "fixed_slot_array")]
    pub wieldables: [Option<EntityId>; WIELDABLE_SLOT_CAPACITY],
    /// The pawn's own quick-melee weapon, swung with no weapon in hand and over
    /// every one that chooses no other. No switch, pickup or drop reaches it.
    #[serde(default)]
    pub own_quick_melee: Option<EntityId>,
    /// What quick melee swings over the weapon in each wieldable slot. Two that
    /// name one weapon, or one that names the pawn's own, share its instance.
    /// Read through [`Self::quick_melee`]: an entry is ignored once its slot is empty.
    #[serde(default = "default_hand_quick_melee", with = "fixed_slot_array")]
    pub hand_quick_melee: [HandQuickMelee; WIELDABLE_SLOT_CAPACITY],
    /// Effective weapon slot limit (`1..=64`), evaluated from `inventory.slots`.
    #[serde(default = "default_max_slots")]
    pub max_slots: u8,
    /// True after warning once about clamping an evaluated `inventory.slots`
    /// expression to `1..=64` on this pawn.
    #[serde(skip)]
    pub slots_clamp_warned: DiagnosticLatch,
    pub active_slot: usize,
    pub switch_target: Option<usize>,
    /// Slot active when the current local switch began. It lets a delayed host
    /// refusal restore the prior holder even after the local lower has repointed.
    /// The cursor and dwell remain input-only; this is switch lifecycle state.
    pub switch_origin: Option<usize>,
    /// The raise the switch in flight owes its target, latched at the press;
    /// `Some` exactly while `switch_target` is. The repoint raises by this and
    /// never by the target's own tuning, which can change under the lower.
    #[serde(default)]
    pub switch_raise_ms: Option<u32>,
    /// Slot this inventory was composed active with (0 for an inventory never
    /// composed). No switch, acquire or release moves it. The host's tuning
    /// payload carries it so a connected client composes its own copy with the
    /// same selection; a later payload never re-applies it to the selection
    /// (`networking.md` §What gates, and what replicates instead).
    pub spawn_active_slot: usize,
}

impl Default for Inventory {
    fn default() -> Self {
        Self {
            wieldables: [None; WIELDABLE_SLOT_CAPACITY],
            own_quick_melee: None,
            hand_quick_melee: [HandQuickMelee::Unresolved; WIELDABLE_SLOT_CAPACITY],
            max_slots: DEFAULT_WIELDABLE_SLOTS,
            slots_clamp_warned: DiagnosticLatch(false),
            active_slot: 0,
            switch_target: None,
            switch_origin: None,
            switch_raise_ms: None,
            spawn_active_slot: 0,
        }
    }
}

/// Host-installed evaluator for `components.inventory.slots` expressions.
pub trait InventorySlotSource {
    /// Evaluate `descriptor`'s `inventory.slots` expression for `pawn` and
    /// return the effective limit in `1..=WIELDABLE_SLOT_CAPACITY`. Returns
    /// `None` when the evaluator is inactive or the descriptor uses a literal.
    fn evaluate_slots(
        &self,
        registry: &crate::registry::EntityRegistry,
        pawn: EntityId,
        descriptor: &str,
        warned: &mut bool,
        shared_tick: Option<u64>,
    ) -> Option<u8>;

    /// Whether any descriptor declares a dynamic `inventory.slots` expression.
    fn has_any_dynamic(&self) -> bool;
}

impl Inventory {
    /// Number of occupied wieldable slots (quick-melee weapons are excluded).
    pub fn occupied_wieldable_count(&self) -> usize {
        self.wieldables.iter().filter(|slot| slot.is_some()).count()
    }

    /// Number of additional weapons this pawn may acquire under `max_slots`.
    /// Returns `0` when an over-limit save holds more weapons than `max_slots`.
    pub fn free_wieldable_slots(&self) -> usize {
        usize::from(self.max_slots).saturating_sub(self.occupied_wieldable_count())
    }

    /// Whether acquiring another weapon fits inside `max_slots`.
    pub fn has_free_wieldable_slot(&self) -> bool {
        self.occupied_wieldable_count() < usize::from(self.max_slots)
    }
    /// Record an accepted switch from the slot in hand. A re-target supersedes
    /// the origin, target and raise together.
    pub fn begin_switch(&mut self, target: usize, raise_ms: u32) {
        self.switch_origin = Some(self.active_slot);
        self.switch_target = Some(target);
        self.switch_raise_ms = Some(raise_ms);
    }

    /// End the switch in flight, however it ends, and hand over the raise it
    /// latched. `switch_origin` stays: a repoint keeps it for a late refusal,
    /// and an ending with nothing left to roll back clears it itself.
    pub fn end_switch(&mut self) -> Option<u32> {
        self.switch_target = None;
        self.switch_raise_ms.take()
    }

    /// Every weapon this pawn owns, each once, with its firing slot: the
    /// wieldables in order, then the quick-melee ones, which share theirs.
    pub fn carried(&self) -> impl Iterator<Item = (usize, EntityId)> + '_ {
        self.wieldables
            .iter()
            .enumerate()
            .filter_map(|(slot, item)| item.map(|item| (slot, item)))
            .chain(self.quick_weapons().map(|item| (QUICK_MELEE_SLOT, item)))
    }

    /// Forget every weapon that is not `live`. Whether there was one.
    pub fn forget_dead(&mut self, live: impl Fn(EntityId) -> bool) -> bool {
        let mut changed = false;
        for slot in 0..WIELDABLE_SLOT_CAPACITY {
            if self.wieldables[slot].is_some_and(|item| !live(item)) {
                self.wieldables[slot] = None;
                self.hand_quick_melee[slot] = HandQuickMelee::Unresolved;
                changed = true;
            }
            if matches!(self.hand_quick_melee[slot], HandQuickMelee::Weapon(item) if !live(item)) {
                self.hand_quick_melee[slot] = HandQuickMelee::Unresolved;
                changed = true;
            }
        }
        if self.own_quick_melee.is_some_and(|item| !live(item)) {
            self.own_quick_melee = None;
            changed = true;
        }
        changed
    }

    pub fn carries(&self, item: EntityId) -> bool {
        self.carried().any(|(_, carried)| carried == item)
    }

    /// The weapon that fires from `firing_slot`: for the quick-melee one, the
    /// weapon it swings over the weapon in hand.
    pub fn weapon_at(&self, firing_slot: usize) -> Option<EntityId> {
        if firing_slot == QUICK_MELEE_SLOT {
            self.quick_melee()
        } else {
            self.wieldables.get(firing_slot).copied().flatten()
        }
    }

    pub const fn active_wieldable(&self) -> Option<EntityId> {
        if self.active_slot < WIELDABLE_SLOT_CAPACITY {
            self.wieldables[self.active_slot]
        } else {
            None
        }
    }

    pub const fn target_wieldable(&self) -> Option<EntityId> {
        match self.switch_target {
            Some(slot) if slot < WIELDABLE_SLOT_CAPACITY => self.wieldables[slot],
            None => None,
            Some(_) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_inventory_is_empty_and_has_no_switch_target() {
        let inventory = Inventory::default();
        assert_eq!(inventory.wieldables, [None; WIELDABLE_SLOT_CAPACITY]);
        assert_eq!(inventory.active_slot, 0);
        assert_eq!(inventory.switch_target, None);
        assert_eq!(inventory.switch_origin, None);
    }

    #[test]
    fn a_switch_latches_and_releases_its_raise_with_its_target() {
        let mut inventory = Inventory {
            active_slot: 2,
            ..Inventory::default()
        };
        inventory.begin_switch(1, 300);
        inventory.begin_switch(3, 40);
        assert_eq!(inventory.switch_origin, Some(2));
        assert_eq!(inventory.switch_target, Some(3));
        assert_eq!(inventory.end_switch(), Some(40));
        assert_eq!(inventory.switch_target, None);
        assert_eq!(inventory.switch_raise_ms, None);
        assert_eq!(inventory.switch_origin, Some(2), "kept for a late refusal");
        assert_eq!(inventory.end_switch(), None);
    }

    #[test]
    fn malformed_slot_indices_degrade_to_no_wieldable() {
        let inventory = Inventory {
            active_slot: WIELDABLE_SLOT_CAPACITY,
            switch_target: Some(WIELDABLE_SLOT_CAPACITY),
            ..Inventory::default()
        };

        assert_eq!(inventory.active_wieldable(), None);
        assert_eq!(inventory.target_wieldable(), None);
    }
}
