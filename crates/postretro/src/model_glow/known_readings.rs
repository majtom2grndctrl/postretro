// The last answer this machine had for each holder's weapon, so a glow does
// not drop to rest while the lookup cannot answer.
// See: context/lib/entity_model.md §2 (Model glow)

use std::collections::HashMap;

use postretro_entities::{EntityId, EntityRegistry};
use postretro_render_cpu::model_glow::{WeaponGlowReading, WeaponHeatReading};

use super::weapon_glows::NameId;
use super::weapon_state::WeaponAnswer;
use crate::seam_carry::Heirs;

#[derive(Clone, Copy, Debug, Default)]
struct Known {
    heat: Option<WeaponHeatReading>,
    ammo: Option<f32>,
}

/// By holder and weapon name, as the lookup answers. Kept while the holder
/// exists, so a weapon put away and drawn again resumes from what was known.
#[derive(Clone, Debug, Default)]
pub(super) struct KnownReadings(HashMap<(EntityId, NameId), Known>);

impl KnownReadings {
    /// What the glow reads: `answer`, with a heat or ammo fraction it leaves
    /// unanswered taken from the last one known. Never known, it is absent, and
    /// the glow shows rest. An unanswered charge is no held shot.
    pub(super) fn settle(
        &mut self,
        weapon: (EntityId, NameId),
        answer: WeaponAnswer,
    ) -> WeaponGlowReading {
        let known = self.0.entry(weapon).or_default();
        known.heat = answer.heat.unwrap_or(known.heat);
        known.ammo = answer.ammo.unwrap_or(known.ammo);
        WeaponGlowReading {
            heat: known.heat,
            charge: answer.charge,
            ammo: known.ammo,
        }
    }

    pub(super) fn pass_to(&mut self, heirs: &Heirs) {
        self.0 = heirs.keyed(std::mem::take(&mut self.0));
    }

    /// Forget the holders that are gone.
    pub(super) fn end_frame(&mut self, registry: &EntityRegistry) {
        self.0.retain(|&(holder, _), _| registry.exists(holder));
    }
}
