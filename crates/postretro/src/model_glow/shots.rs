// The shots a frame presents, each once, by who fired which weapon.
// See: context/lib/networking.md §Presentation events vs. replicated state

use postretro_entities::EntityId;
use postretro_sim::emission::{AiEmission, Emitter, WeaponEmission};

use crate::netcode::weapon_cues::{ObserverWeaponCueDelivery, WeaponCueKind};

/// The events that sound this frame's shots. Each shot is in one of them, once,
/// whatever its pellets: prediction and reconciliation never raise it again,
/// and a dry pull raises no shot.
#[derive(Clone, Copy, Default)]
pub(crate) struct FrameShots<'a> {
    /// Every pawn's on a machine that simulates; a client's own on a client.
    pub(crate) weapon: &'a [WeaponEmission],
    /// NPCs', on a machine that simulates.
    pub(crate) ai: &'a [AiEmission],
    /// Other holders', on a connected client.
    pub(crate) observed: &'a [ObserverWeaponCueDelivery],
}

impl FrameShots<'_> {
    /// Call `fired` with the holder and weapon of each shot. The weapon is the
    /// one its event names, whatever the holder has drawn since. One naming no
    /// weapon, or no holder here, is left out.
    pub(super) fn each(&self, mut fired: impl FnMut(EntityId, &str)) {
        let weapon = self
            .weapon
            .iter()
            .filter(|shot| shot.is_shot())
            .map(|shot| (&shot.emitter, &shot.weapon));
        // An NPC's event names a weapon only where that weapon fired.
        let ai = self.ai.iter().map(|shot| (&shot.emitter, &shot.weapon));
        let observed = self
            .observed
            .iter()
            .filter(|cue| cue.kind == WeaponCueKind::Activate)
            .map(|cue| (&cue.emitter, &cue.weapon));
        for (emitter, weapon) in weapon.chain(ai).chain(observed) {
            if let (Emitter::Entity { id, .. }, Some(weapon)) = (emitter, weapon) {
                fired(*id, weapon);
            }
        }
    }
}

/// The shots a glow counts for `holder` in what the sim, or prediction,
/// emitted.
#[cfg(test)]
pub(crate) fn shots_of(holder: EntityId, weapon: &[WeaponEmission]) -> u32 {
    let shots = FrameShots {
        weapon,
        ..Default::default()
    };
    let mut count = 0;
    shots.each(|shooter, _| count += u32::from(shooter == holder));
    count
}
