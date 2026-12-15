// Entry eligibility for activities and their complete initial descents.
// See: context/lib/entity_model.md §7c (Equipment and switching)

use crate::brain_programs::BrainEntityPrograms;
use postretro_foundation::{ActionVerb, BehaviorActivityDescriptor, BehaviorLayerDescriptor};

pub(super) fn action_available(bound: &BrainEntityPrograms, action: &ActionVerb) -> bool {
    match action {
        ActionVerb::Attack { name, .. } => bound.attack_available(name),
        // Schema admission precedes the canonical switch predicate integration.
        ActionVerb::Wield { .. } => false,
    }
}

/// Selectors are policy, not activity ownership: losing one selector attack
/// never evicts its enclosing activity.
pub(super) fn activity_available(
    bound: &BrainEntityPrograms,
    activity: &BehaviorActivityDescriptor,
) -> bool {
    activity
        .action
        .as_ref()
        .is_none_or(|action| action_available(bound, action))
        && activity
            .attack_turn
            .as_deref()
            .is_none_or(|name| bound.attack_available(name))
}

pub(super) fn initial_descent_available(
    bound: &BrainEntityPrograms,
    mut activity: &BehaviorActivityDescriptor,
) -> bool {
    loop {
        if !activity_available(bound, activity) {
            return false;
        }
        let Some(child) = activity.layers.values().find_map(|layer| match layer {
            BehaviorLayerDescriptor::Graph(graph) => Some(graph),
            BehaviorLayerDescriptor::Selector(_) => None,
        }) else {
            return true;
        };
        let Some(initial) = child.activities.get(&child.initial) else {
            return false;
        };
        activity = initial;
    }
}
