// Which rows lead into an attack, read from the graph when its programs bind.
// A flinch holds those rows until it ends, so the walk never searches the graph
// for them.
// See: context/lib/entity_model.md §7c (Stances and attacks, Release exit)

use postretro_foundation::{
    ActionVerb, BehaviorActivityDescriptor, BehaviorGraphDescriptor, BehaviorGraphEnvelope,
    BehaviorLayerDescriptor, BehaviorSelectorEntry, GuardedRow, MotionVerb,
};

use crate::attack_turns::attack_index;

/// What the path a row enters may attack with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct RowLead {
    /// The enemy could attack from there, or it is a stance's hold or release.
    attacks: bool,
    /// The attack (an index into the graph's attacks) the entered path is
    /// marked for, as a hand-written windup's is.
    mark: Option<u16>,
}

impl RowLead {
    /// Whether the row waits out a flinch on a path marked for `live_mark`. A
    /// mark the enemy is already under holds nothing: moving on inside it, to
    /// a recover say, starts no attack.
    pub(crate) fn waits(self, live_mark: Option<u16>) -> bool {
        self.attacks || (self.mark.is_some() && self.mark != live_mark)
    }
}

/// Each row's lead, parallel to `rows`. `enclosing` is every activity around
/// `envelope`, root first.
pub(super) fn row_leads(
    graph: &BehaviorGraphDescriptor,
    enclosing: &[&BehaviorActivityDescriptor],
    envelope: &BehaviorGraphEnvelope,
    rows: &[GuardedRow],
) -> Vec<RowLead> {
    rows.iter()
        .map(|row| row_lead(graph, enclosing, envelope, &row.to))
        .collect()
}

fn row_lead(
    graph: &BehaviorGraphDescriptor,
    enclosing: &[&BehaviorActivityDescriptor],
    envelope: &BehaviorGraphEnvelope,
    target: &str,
) -> RowLead {
    let mut path = enclosing.to_vec();
    let mut stance_strike = false;
    let mut level = Some((envelope, target));
    while let Some((envelope, name)) = level {
        let Some(activity) = envelope.activities.get(name) else {
            // A dangling row enters nothing.
            return RowLead::default();
        };
        path.push(activity);
        stance_strike |= envelope.transitions.get(name).is_some_and(|rows| {
            rows.iter()
                .any(|row| row.release_after.is_some() || row.after_moment)
        });
        level = activity.layers.values().find_map(|layer| match layer {
            BehaviorLayerDescriptor::Graph(child) => Some((child, child.initial.as_str())),
            BehaviorLayerDescriptor::Selector(_) => None,
        });
    }
    // A staggered enemy never attacks, whatever its activity is nested in.
    if path.iter().any(|activity| activity.staggered) {
        return RowLead::default();
    }
    RowLead {
        attacks: stance_strike || may_attack(&path),
        mark: path
            .iter()
            .find_map(|activity| activity.attack_turn.as_deref())
            .and_then(|attack| attack_index(graph, attack)),
    }
}

/// Whether some reading of the path's selectors gives it an attack: the
/// static half of `graph_eval::action_for_path`.
fn may_attack(path: &[&BehaviorActivityDescriptor]) -> bool {
    if always_travels(path) {
        return false;
    }
    for activity in path.iter().rev() {
        if let Some(action) = activity.action.as_ref()
            && !activity.motion.is_some_and(MotionVerb::is_position_goal)
        {
            return matches!(action, ActionVerb::Attack { .. });
        }
        if let Some(BehaviorLayerDescriptor::Selector(entries)) = activity.layers.get("offense")
            && entries.iter().any(|entry| {
                matches!(
                    entry,
                    BehaviorSelectorEntry::Row(row)
                        if matches!(row.action, Some(ActionVerb::Attack { .. }))
                )
            })
        {
            return true;
        }
    }
    false
}

/// Whether the path's motion is a position goal whatever its `move` selectors
/// read: such a path never acts.
fn always_travels(path: &[&BehaviorActivityDescriptor]) -> bool {
    for activity in path.iter().rev() {
        if let Some(motion) = activity.motion {
            return motion.is_position_goal();
        }
        let Some(BehaviorLayerDescriptor::Selector(entries)) = activity.layers.get("move") else {
            continue;
        };
        for entry in entries {
            match entry {
                BehaviorSelectorEntry::Row(row) => {
                    if row.motion.is_some_and(|motion| !motion.is_position_goal()) {
                        return false;
                    }
                }
                BehaviorSelectorEntry::Motion(motion) => return motion.is_position_goal(),
            }
        }
    }
    false
}
