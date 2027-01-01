// The visual heat of each holder's weapon: presentation memory, warmed by the
// shots this machine presents and cooled by the animation clock. Nothing else
// reads it.
// See: context/lib/entity_model.md §2 (Model glow)

use std::collections::HashMap;

use postretro_entities::{EntityId, EntityRegistry};
use postretro_foundation::VisualHeat;

use super::weapon_glows::NameId;
use crate::seam_carry::Heirs;

/// A weapon's heat as its last shot left it.
#[derive(Clone, Copy, Debug)]
struct Fired {
    heat: f64,
    /// On the animation clock.
    at: f64,
}

impl Fired {
    /// The heat left at `now`: a function of time alone, so frame rate never
    /// changes it, and a weapon put away cools as one in hand does.
    fn heat_at(self, now: f64, tuning: VisualHeat) -> f64 {
        let delay = f64::from(tuning.cool_delay_ms) / 1000.0;
        let cooling = (now - self.at - delay).max(0.0);
        // A reload may have lowered the ceiling since the shot.
        let heat = self.heat.min(f64::from(tuning.hot_at));
        (heat - cooling * f64::from(tuning.cool_per_second)).max(0.0)
    }
}

/// By holder and weapon name, so two weapons of one name share their heat.
/// Kept while the holder exists.
#[derive(Clone, Debug, Default)]
pub(super) struct VisualHeats(HashMap<(EntityId, NameId), Fired>);

impl VisualHeats {
    /// Count one shot at `now`.
    pub(super) fn fire(&mut self, weapon: (EntityId, NameId), tuning: VisualHeat, now: f64) {
        let left = self.heat(weapon, tuning, now);
        let heat = (left + f64::from(tuning.heat_per_shot)).min(f64::from(tuning.hot_at));
        self.0.insert(weapon, Fired { heat, at: now });
    }

    /// Heat ÷ `hot_at` at `now`. A weapon never seen to fire is cold.
    pub(super) fn share_of_hot(
        &self,
        weapon: (EntityId, NameId),
        tuning: VisualHeat,
        now: f64,
    ) -> f32 {
        (self.heat(weapon, tuning, now) / f64::from(tuning.hot_at)) as f32
    }

    fn heat(&self, weapon: (EntityId, NameId), tuning: VisualHeat, now: f64) -> f64 {
        self.0
            .get(&weapon)
            .map_or(0.0, |fired| fired.heat_at(now, tuning))
    }

    #[cfg(test)]
    pub(super) fn holders(&self) -> impl Iterator<Item = EntityId> {
        self.0.keys().map(|&(holder, _)| holder)
    }

    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.0.len()
    }

    pub(super) fn pass_to(&mut self, heirs: &Heirs) {
        self.0 = heirs.keyed(std::mem::take(&mut self.0));
    }

    /// Forget the holders that are gone.
    pub(super) fn end_frame(&mut self, registry: &EntityRegistry) {
        self.0.retain(|&(holder, _), _| registry.exists(holder));
    }
}
