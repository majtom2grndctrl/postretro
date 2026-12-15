// Bind-time named equipment guard reads, refreshed from one bound actor snapshot.
use crate::brain_programs::equipment::EquipmentSnapshot;
use std::cell::RefCell;

#[derive(Debug, Default)]
pub(super) struct EquipmentReads {
    names: RefCell<Vec<(String, bool)>>,
    values: RefCell<Vec<bool>>,
}
impl EquipmentReads {
    pub(super) fn bind(&self, weapon: &str, wields: bool) -> usize {
        let mut names = self.names.borrow_mut();
        if let Some(index) = names
            .iter()
            .position(|(name, held)| name == weapon && *held == wields)
        {
            return index;
        }
        let index = names.len();
        names.push((weapon.to_string(), wields));
        self.values.borrow_mut().push(false);
        index
    }
    pub(super) fn seed(&self, snapshot: &EquipmentSnapshot) {
        for (value, (name, wields)) in self
            .values
            .borrow_mut()
            .iter_mut()
            .zip(self.names.borrow().iter())
        {
            *value = if *wields {
                snapshot.wields(name)
            } else {
                snapshot.carries(name)
            };
        }
    }
    pub(super) fn read(&self, index: usize) -> bool {
        self.values.borrow()[index]
    }
}

impl super::BrainScope {
    pub(crate) fn seed_equipment(&self, snapshot: &EquipmentSnapshot) {
        self.equipment.seed(snapshot);
    }
}
