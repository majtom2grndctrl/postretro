// The attack speed an NPC's strike runs at, held from its release to the end of
// its recover. Storage only: `postretro-ai`'s `attack_pace` owns every rule that
// writes it.
// See: context/lib/entity_model.md §7c, §Components (Weapon speed)

use std::sync::Arc;

use postretro_foundation::UNIT_SPEED_THOUSANDTHS;

use super::{SeatedPath, TravelVariant};

/// Transient, like the mesh's rate scale it sets: a brain restored mid-release
/// takes its speed afresh.
#[derive(Debug, Clone, PartialEq)]
pub struct AttackPace {
    /// The attack's index in the brain graph's `attacks`.
    pub attack: u16,
    /// Where its tell began: seated there again, the NPC is in the next tell and
    /// not this attack's recover. `None` for an attack that had no tell.
    pub tell: Option<SeatedPath>,
    /// The speed latched as the release was entered. The swing's window and
    /// cooldown divide by the same thousandths the mesh plays at.
    pub speed_thousandths: u16,
    /// The state its activity draws, without a travel suffix.
    pub state: Arc<str>,
}

impl AttackPace {
    /// The scale a drawn `state` plays at, any travel variant included. `None`
    /// for a state this activity does not draw, such as a flinch or an airborne
    /// clip.
    pub fn rate_scale(&self, state: &str) -> Option<f32> {
        TravelVariant::of_state(&self.state, state)
            .map(|_| f32::from(self.speed_thousandths) / f32::from(UNIT_SPEED_THOUSANDTHS))
    }
}
