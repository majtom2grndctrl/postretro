// What earlier work in this apply pass did to an enemy since compute decided
// for it: a reaction played on it, or its brain stopped and handed back.
// See: context/lib/entity_model.md §7c

use postretro_entities::EntityRegistry;
use postretro_entities::components::brain::BrainComponent;

use crate::EnemyOutcome;
use crate::attack_cut::AttackCut;
use crate::clip_clock::{self, ClipSource, flinch_due};
use crate::engine_floor::SteeringIntent;
use crate::scripting_systems::hit_zones::HitZoneStore;

/// Whether the enemy's brain was stopped and came back since compute, by a
/// policy that downed and revived it: it was handed its mesh back, and nothing
/// decided before then is still its decision. The apply pass published the
/// outcome's own clock, so only that hand-off leaves a redraw it lacks, or the
/// failed draw that stands for one on a mesh with nothing to draw.
pub(super) fn recovered_since_compute(registry: &EntityRegistry, outcome: &EnemyOutcome) -> bool {
    registry
        .get_component::<BrainComponent>(outcome.id)
        .is_ok_and(|brain| {
            let clock = &brain.clip_clock;
            (clock.redraw || clock.own_switch_failed) && *clock != outcome.brain.clip_clock
        })
}

/// Take a switch made on the enemy since compute, such as the reaction to an
/// earlier outcome's contact hit, as the flinch it is. From here the enemy
/// strikes, starts and moves for nothing: its proposed attack is dropped before
/// anything commits, its burst cancels, and its moment is spent. An entry that
/// draws is about to draw over the reaction, so it goes ahead.
///
/// The published brain takes the clock at once, so the commits that follow
/// keep it.
pub(super) fn flinch_since_compute(
    registry: &mut EntityRegistry,
    clips: Option<&HitZoneStore>,
    outcome: &mut EnemyOutcome,
    entry_draws: bool,
) {
    if entry_draws {
        return;
    }
    let source = ClipSource {
        registry,
        clips,
        id: outcome.id,
    };
    let seen = outcome.brain.clip_clock.mesh_switches;
    let flinched = clip_clock::note_foreign_switch(&mut outcome.brain.clip_clock, &source);
    if outcome.brain.clip_clock.mesh_switches == seen {
        return;
    }
    if flinched {
        outcome.attack = None;
        outcome.steering = SteeringIntent::Clear;
        outcome.leap = None;
        // The reaction moved the end a flinch had reached to its own.
        outcome.flinch_ends &= flinch_due(&outcome.brain.clip_clock);
        if outcome.attack_cut == AttackCut::None {
            outcome.attack_cut = AttackCut::Flinch;
        }
    }
    if let Ok(mut brain) = registry
        .get_component::<BrainComponent>(outcome.id)
        .cloned()
    {
        brain.clip_clock = outcome.brain.clip_clock.clone();
        let _ = registry.set_component(outcome.id, brain);
    }
}
