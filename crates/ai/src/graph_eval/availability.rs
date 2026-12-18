// Whether an active activity may stay, and a row may enter an initial descent.
// See: context/lib/entity_model.md §7c (Equipment and switching)

use crate::brain_programs::BrainEntityPrograms;
use postretro_foundation::{ActionVerb, BehaviorActivityDescriptor, BehaviorLayerDescriptor};

pub(super) fn action_available(bound: &BrainEntityPrograms, action: &ActionVerb) -> bool {
    match action {
        ActionVerb::Attack { name, .. } => bound.attack_available(name),
        ActionVerb::Wield { name, .. } => bound.can_enter_wield(name),
    }
}

/// Selectors are policy, not activity ownership: losing one selector attack
/// never evicts its enclosing activity.
pub(super) fn activity_available(
    bound: &BrainEntityPrograms,
    activity: &BehaviorActivityDescriptor,
) -> bool {
    activity.action.as_ref().is_none_or(|action| match action {
        ActionVerb::Wield { name, .. } => bound.keeps_wield_activity(name),
        action => action_available(bound, action),
    }) && activity
        .attack_turn
        .as_deref()
        .is_none_or(|name| bound.attack_available(name))
}

pub(super) fn initial_descent_available(
    bound: &BrainEntityPrograms,
    mut activity: &BehaviorActivityDescriptor,
) -> bool {
    loop {
        if activity
            .action
            .as_ref()
            .is_some_and(|action| !action_available(bound, action))
            || activity
                .attack_turn
                .as_deref()
                .is_some_and(|name| !bound.attack_available(name))
        {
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
