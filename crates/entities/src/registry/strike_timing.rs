// The host's resolved strike timing, applied to every melee weapon that enters
// the registry. A connected client's weapons run the numbers in their tuning
// rows instead.
// See: context/lib/entity_model.md §Components (Weapon activations)

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use postretro_foundation::StrikeTimings;

use crate::components::weapon::WeaponComponent;
use crate::registry::{ComponentKind, ComponentValue, EntityRegistry};

#[derive(Clone, Default)]
pub(super) struct HostStrikeTiming {
    table: Arc<StrikeTimings>,
    /// The host / single-player role gate, read at each application.
    authoritative: Rc<Cell<bool>>,
}

impl HostStrikeTiming {
    pub(super) fn apply(&self, weapon: &mut WeaponComponent) {
        if self.authoritative.get() {
            weapon.time_strikes(&self.table);
        }
    }
}

impl EntityRegistry {
    /// The resolved timing of every strike this machine's mod declares.
    pub fn strike_timings(&self) -> &Arc<StrikeTimings> {
        &self.strike_timing.table
    }

    /// Install `table` and time every weapon already here by it. `authoritative`
    /// tells whether this machine decides timing.
    pub fn set_strike_timings(&mut self, table: StrikeTimings, authoritative: Rc<Cell<bool>>) {
        let timing = HostStrikeTiming {
            table: Arc::new(table),
            authoritative,
        };
        self.for_each_with_kind_mut(ComponentKind::Weapon, |_, value| {
            if let ComponentValue::Weapon(weapon) = value {
                timing.apply(weapon);
            }
        });
        self.strike_timing = timing;
    }
}
