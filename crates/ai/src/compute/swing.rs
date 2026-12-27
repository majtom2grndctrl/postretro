// The gates of an attack that swings a strike, and the swing apply starts.
// See: context/lib/entity_model.md §7c (Stances and attacks)

use postretro_entities::EntityRegistry;
use postretro_entities::components::brain::BrainComponent;

use super::attack::Inputs;
use crate::brain_programs::{ResolvedStrikeAttack, StrikeWeapon};
use crate::clip_clock::Moment;
use crate::targeting::selected_target_alive;
use crate::weapon_controller::{SwingMoment, SwingRequest};
use crate::{AttackOutcome, PendingAttack, attack_pace, clip_clock, perception};

/// The swing of the path's attack `name`, off cooldown. With no clip moment it
/// waits for a live target in sight, ahead and within reach, which its sweep
/// measures in height too. At a clip moment the NPC is seen to swing, so none of
/// that is asked: the sweep hits whoever stands in it.
pub(super) fn propose(
    registry: &EntityRegistry,
    brain: &BrainComponent,
    name: &str,
    strike: &ResolvedStrikeAttack,
    later_moment: bool,
    inputs: &Inputs<'_>,
) -> Option<PendingAttack> {
    let source = &inputs.clip_source;
    let clip_moment = inputs.moment.is_clip_moment();
    if !clip_moment {
        let target = inputs.target?.entity;
        let in_reach = || {
            perception::strike_reach(registry, source.clips, inputs.nav_graph, source.id, target)
                .is_some_and(|reach| reach <= strike.reach)
        };
        if !inputs.within_attack_tolerance
            || !perception::fire_gate(inputs.target_perception)
            || !selected_target_alive(registry, target)
            || !in_reach()
        {
            return None;
        }
    }
    Some(PendingAttack {
        attack_name: name.to_string(),
        effect: AttackOutcome::Swing {
            request: SwingRequest {
                attack_name: name.to_string(),
                carried: match &strike.weapon {
                    StrikeWeapon::BuiltIn(_) => None,
                    StrikeWeapon::Carried { canonical, mode } => Some((canonical.clone(), *mode)),
                },
                clip_moment,
                moments: swing_moments(brain, inputs),
                later_moment,
                speed_thousandths: attack_pace::speed_thousandths(brain, registry, source.id, name),
                // Only a surface the target is seen through holds a swing. With
                // the target out of sight or gone, the sweep judges what it meets.
                shot_line_clear: inputs
                    .target_perception
                    .is_none_or(|perception| perception.shot_line_clear || !perception.visible),
            },
        },
    })
}

/// A swing for each clip moment this run reached, in clip order; one now with
/// none. Every one but the last starts on the tick it fell on, and the next
/// closes it; the last starts now, with what is left of its span.
fn swing_moments(brain: &BrainComponent, inputs: &Inputs<'_>) -> Vec<SwingMoment> {
    let Moment::Reached(reached) = &inputs.moment else {
        return vec![SwingMoment::NOW];
    };
    let mut cooldown_pass = brain.clip_clock.cooldown_pass;
    let last = reached.len() - 1;
    let moments = reached.iter().enumerate().map(|(index, moment)| {
        let starts_cooldown = cooldown_pass != Some(moment.pass);
        cooldown_pass = Some(moment.pass);
        SwingMoment {
            ago_ticks: if index == last { 0 } else { moment.ago_ticks },
            span_ms: clip_clock::moment_span_ms(
                brain,
                &inputs.clip_source,
                moment.event,
                index == last,
            ),
            pass: Some(moment.pass),
            starts_cooldown,
        }
    });
    moments.collect()
}
