// Whether an enemy's swing is committed: begun, so a closed aggro gate waits for
// it to end. The one answer to it.
// See: context/lib/entity_model.md §7c

use postretro_entities::components::brain::BrainComponent;

use crate::brain_programs::BrainEntityPrograms;
use crate::clip_clock::{ClipSource, attack_to_come};

/// A swing is committed from its start through its window (`window_open`), and
/// one its clip times from the entry of the activity that plays it: the clip
/// shows the blow coming. A tell or a hold before it plays another activity, and
/// is no swing. A gun's shots are not swings either, nor is a clip the enemy
/// stood down in: only what began while its gate was open is committed.
pub(super) fn swings(
    brain: &BrainComponent,
    source: &ClipSource<'_>,
    programs: Option<&BrainEntityPrograms>,
    window_open: bool,
) -> bool {
    window_open
        || (!brain.clip_clock.stood_down
            && attack_to_come(brain, source)
                .zip(programs)
                .is_some_and(|(attack, programs)| programs.strike_attacks().get(attack).is_some()))
}
