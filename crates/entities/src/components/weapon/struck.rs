// The bodies a live strike has hit, so its later window ticks hit none twice.
// See: context/lib/entity_model.md §Components (Weapon vocabulary)

use postretro_foundation::ShotId;

use crate::EntityId;

/// Bodies one strike may hit, nearest first.
pub const MAX_STRIKE_VICTIMS: usize = 32;

/// Held inline, so the per-tick component clone never allocates for it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StruckBodies {
    strike: Option<ShotId>,
    count: usize,
    bodies: [EntityId; MAX_STRIKE_VICTIMS],
}

impl Default for StruckBodies {
    fn default() -> Self {
        Self {
            strike: None,
            count: 0,
            bodies: [EntityId::from_raw(0); MAX_STRIKE_VICTIMS],
        }
    }
}

impl StruckBodies {
    /// What `strike` has hit so far, forgetting any other strike's bodies.
    pub fn of(&mut self, strike: ShotId) -> &mut Self {
        if self.strike != Some(strike) {
            (self.strike, self.count) = (Some(strike), 0);
        }
        self
    }

    pub fn bodies(&self) -> &[EntityId] {
        &self.bodies[..self.count]
    }

    /// Ignored once the strike has hit all it may.
    pub fn add(&mut self, body: EntityId) {
        if let Some(slot) = self.bodies.get_mut(self.count) {
            *slot = body;
            self.count += 1;
        }
    }
}
