// The attack speed an NPC's strike runs at: latched as its release is entered,
// kept through its recover, and gone with the attack. One latch paces the clip,
// the swing's window and the cooldown after it.
// See: context/lib/entity_model.md §7c

use std::sync::Arc;

use postretro_entities::components::brain::{AttackPace, BrainComponent, SeatedPath};
use postretro_entities::components::weapon_speed::attack_speed;
use postretro_entities::{EntityId, EntityRegistry};
use postretro_foundation::{ActionVerb, attack_speed_thousandths};

use crate::attack_turns::{attack_index, path_mark};
use crate::brain_programs::StrikeAttacks;
use crate::graph_eval::drawn_animation;
use crate::kept_target;

/// Follow the path into this run, once its clip clock has settled. `entered`:
/// an activity was entered since the last run, from the path `left`.
pub(crate) fn settle(
    brain: &mut BrainComponent,
    strikes: Option<&StrikeAttacks>,
    registry: &EntityRegistry,
    id: EntityId,
    entered: bool,
    left: SeatedPath,
) {
    // A restored brain is inside its release with no pace yet.
    if entered || brain.attack_pace.is_none() {
        let before = brain.attack_pace.take();
        let released = strikes.and_then(|strikes| release(brain, strikes, before.is_none(), left));
        brain.attack_pace = match released {
            Some((attack, tell)) => Some(AttackPace {
                attack,
                tell,
                speed_thousandths: live_speed(registry, id),
                state: Arc::default(),
            }),
            None => before.filter(|pace| recovers(brain, pace)),
        };
    }
    let Some(drawn) = drawn_animation(brain) else {
        return;
    };
    if brain
        .attack_pace
        .as_ref()
        .is_some_and(|pace| *pace.state != *drawn)
    {
        let drawn = Arc::from(drawn);
        if let Some(pace) = &mut brain.attack_pace {
            pace.state = drawn;
        }
    }
}

/// The strike attack the path's leaf swings, and where its tell began. An attack
/// only a selector's row offers has no activity of its own to pace.
fn release(
    brain: &BrainComponent,
    strikes: &StrikeAttacks,
    unpaced: bool,
    left: SeatedPath,
) -> Option<(u16, Option<SeatedPath>)> {
    let (_, leaf) = brain.activity_at_depth(brain.active_depth().checked_sub(1)?)?;
    let Some(ActionVerb::Attack { name, .. }) = &leaf.action else {
        return None;
    };
    strikes.get(name).filter(|_| !brain.is_staggered())?;
    let attack = attack_index(&brain.graph, name)?;
    let began = brain
        .attack_turns
        .underway
        .and_then(|underway| underway.path)
        .filter(|path| path.attack == attack)
        .map(|path| path.began);
    // Entered straight from the last attack's recover, it has no tell.
    Some((attack, began.or(unpaced.then_some(left))))
}

/// Whether the path runs on from the release `pace` was latched for into its
/// recover.
fn recovers(brain: &BrainComponent, pace: &AttackPace) -> bool {
    path_mark(brain) == Some(pace.attack)
        && pace.tell != Some(SeatedPath::of(brain))
        && kept_target::leaf_only_acts_out(brain)
}

/// The speed `attack` swings and recovers at: its activity's latch, or the
/// NPC's speed now for an attack no activity paces.
pub(crate) fn speed_thousandths(
    brain: &BrainComponent,
    registry: &EntityRegistry,
    id: EntityId,
    attack: &str,
) -> u16 {
    brain
        .attack_pace
        .as_ref()
        .filter(|pace| attack_index(&brain.graph, attack) == Some(pace.attack))
        .map_or_else(|| live_speed(registry, id), |pace| pace.speed_thousandths)
}

fn live_speed(registry: &EntityRegistry, id: EntityId) -> u16 {
    attack_speed_thousandths(attack_speed(registry, id))
}
