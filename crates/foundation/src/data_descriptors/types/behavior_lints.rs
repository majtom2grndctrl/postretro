// Parse-time advisory diagnostics for authored behavior statecharts.

use crate::data_descriptors::types::behavior::{
    BehaviorGraphDescriptor, BehaviorGraphEnvelope, BehaviorLayerDescriptor, unreachable_activities,
};

/// An advisory finding about an envelope's declared activities.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BehaviorLint {
    pub kind: BehaviorLintKind,
    /// The wire-cased envelope path containing the reported activities.
    pub envelope_path: String,
    /// Activity names in deterministic map-key order.
    pub activities: Vec<String>,
}

/// The closed vocabulary of behavior-statechart advisory findings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BehaviorLintKind {
    /// Activities have no incoming row and are not the envelope's initial one.
    UnreachableActivity,
    /// The one activity named declares `staggered`, and no row leads out of it.
    StaggeredWithoutExit,
}

/// Inspect every recursive envelope for activities that cannot be entered from
/// the envelope's declared `initial` or any of its transition rows, and for
/// staggered activities no row leads out of.
///
/// This deliberately is not a transitive graph-reachability proof. An author
/// may be staging an unreachable source row, but any activity referenced by a
/// row is still declared reachable in the lint's simple authoring sense.
pub fn inspect(graph: &BehaviorGraphDescriptor) -> Vec<BehaviorLint> {
    let mut lints = Vec::new();
    inspect_envelope(
        &graph.envelope,
        "components.behavior",
        Around::default(),
        &mut lints,
    );
    lints
}

/// What the activities around an envelope mean for the ones inside it.
#[derive(Debug, Clone, Copy, Default)]
struct Around {
    /// A row leads out of one of them, and so out of everything inside it.
    exit: bool,
    /// One of them is staggered. Its own check covers everything inside: an
    /// inner staggered activity with a row to a sibling is still no way out.
    staggered: bool,
}

fn inspect_envelope(
    envelope: &BehaviorGraphEnvelope,
    path: &str,
    around: Around,
    lints: &mut Vec<BehaviorLint>,
) {
    let activities = unreachable_activities(envelope);
    if !activities.is_empty() {
        lints.push(BehaviorLint {
            kind: BehaviorLintKind::UnreachableActivity,
            envelope_path: path.to_string(),
            activities,
        });
    }
    for (activity_name, activity) in &envelope.activities {
        let exit = around.exit || has_exit_row(envelope, activity_name);
        if activity.staggered && !around.staggered && !exit {
            lints.push(BehaviorLint {
                kind: BehaviorLintKind::StaggeredWithoutExit,
                envelope_path: path.to_string(),
                activities: vec![activity_name.clone()],
            });
        }
        let inside = Around {
            exit,
            staggered: around.staggered || activity.staggered,
        };
        for (layer_name, layer) in &activity.layers {
            if let BehaviorLayerDescriptor::Graph(nested) = layer {
                inspect_envelope(
                    nested,
                    &format!("{path}.activities.{activity_name}.layers.{layer_name}"),
                    inside,
                    lints,
                );
            }
        }
    }
}

/// Whether a row at `activity`'s own level leads somewhere else: one of its
/// rows, or a `"*"` row, which the engine skips into the current activity. The
/// guard is never judged, so a row that can never pass still counts.
fn has_exit_row(envelope: &BehaviorGraphEnvelope, activity: &str) -> bool {
    [activity, "*"]
        .into_iter()
        .filter_map(|source| envelope.transitions.get(source))
        .flatten()
        .any(|row| row.to != activity)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::data_descriptors::types::behavior::{
        BehaviorActivityDescriptor, BehaviorGraphEnvelope, GuardedRow,
    };
    use crate::ir::{IrNode, IrValue};

    fn leaf() -> BehaviorActivityDescriptor {
        BehaviorActivityDescriptor {
            pose: None,
            flinch_to: None,
            staggered: false,
            passes: None,
            sound: None,
            animation: Some("idle".to_string()),
            motion: None,
            action: None,
            on_enter: None,
            facing: None,
            reposition: None,
            attack_turn: None,
            speed: None,
            layers: BTreeMap::new(),
        }
    }

    fn graph() -> BehaviorGraphDescriptor {
        BehaviorGraphDescriptor {
            ai: Default::default(),
            knockback: Default::default(),
            envelope: BehaviorGraphEnvelope {
                rest_exits: Default::default(),
                initial: "initial".to_string(),
                activities: BTreeMap::from([
                    ("initial".to_string(), leaf()),
                    ("reachable".to_string(), leaf()),
                    ("orphan".to_string(), leaf()),
                ]),
                transitions: BTreeMap::from([(
                    "initial".to_string(),
                    vec![GuardedRow {
                        release_after: None,
                        queue: None,
                        after_moment: false,
                        when: IrNode::Const {
                            value: IrValue::Bool(true),
                        },
                        to: "reachable".to_string(),
                    }],
                )]),
            },
            candidate_filter: None,
            retaliation: None,
            patrol: None,
            attacks: BTreeMap::new(),
            engagement_radius: None,
            move_speed: 3.0,
        }
    }

    #[test]
    fn reports_an_activity_without_initial_or_incoming_row() {
        assert_eq!(
            inspect(&graph()),
            vec![BehaviorLint {
                kind: BehaviorLintKind::UnreachableActivity,
                envelope_path: "components.behavior".to_string(),
                activities: vec!["orphan".to_string()],
            }]
        );
    }

    fn row(to: &str) -> GuardedRow {
        GuardedRow {
            release_after: None,
            queue: None,
            after_moment: false,
            when: IrNode::Const {
                value: IrValue::Bool(true),
            },
            to: to.to_string(),
        }
    }

    fn envelope(
        activities: Vec<(&str, BehaviorActivityDescriptor)>,
        rows: &[(&str, &str)],
    ) -> BehaviorGraphEnvelope {
        let mut transitions: BTreeMap<String, Vec<GuardedRow>> = BTreeMap::new();
        for (source, to) in rows {
            transitions
                .entry(source.to_string())
                .or_default()
                .push(row(to));
        }
        BehaviorGraphEnvelope {
            rest_exits: Default::default(),
            initial: activities[0].0.to_string(),
            activities: activities
                .into_iter()
                .map(|(name, activity)| (name.to_string(), activity))
                .collect(),
            transitions,
        }
    }

    fn around(nested: BehaviorGraphEnvelope) -> BehaviorActivityDescriptor {
        BehaviorActivityDescriptor {
            layers: BTreeMap::from([(
                "stages".to_string(),
                BehaviorLayerDescriptor::Graph(nested),
            )]),
            ..leaf()
        }
    }

    fn staggered(activity: BehaviorActivityDescriptor) -> BehaviorActivityDescriptor {
        BehaviorActivityDescriptor {
            staggered: true,
            ..activity
        }
    }

    /// The staggered activities reported, by path.
    fn stuck(envelope: BehaviorGraphEnvelope) -> Vec<String> {
        inspect(&BehaviorGraphDescriptor {
            envelope,
            ..graph()
        })
        .into_iter()
        .filter(|lint| lint.kind == BehaviorLintKind::StaggeredWithoutExit)
        .map(|lint| {
            assert_eq!(lint.activities.len(), 1, "one warning per activity");
            format!("{}.activities.{}", lint.envelope_path, lint.activities[0])
        })
        .collect()
    }

    const DOWN: &str = "components.behavior.activities.down";

    /// `idle` and `down`, a knockdown of two stages that trade places.
    fn knockdown(rows: &[(&str, &str)]) -> BehaviorGraphEnvelope {
        let stages = envelope(
            vec![("fall", leaf()), ("rise", leaf())],
            &[("fall", "rise"), ("rise", "fall"), ("*", "fall")],
        );
        envelope(
            vec![("idle", leaf()), ("down", staggered(around(stages)))],
            rows,
        )
    }

    #[test]
    fn a_staggered_activity_with_no_way_out_is_reported_once() {
        for (rows, reported) in [
            // Rows into it, and rows between its stages, lead nowhere else.
            (&[("idle", "down")][..], true),
            (&[("*", "down")], true),
            (&[("down", "idle")], false),
            (&[("*", "down"), ("*", "idle")], false),
        ] {
            let expected: &[&str] = if reported { &[DOWN] } else { &[] };
            assert_eq!(stuck(knockdown(rows)), expected, "{rows:?}");
        }
        // It may be the activity the graph starts in, with nothing beside it.
        assert_eq!(
            stuck(envelope(vec![("down", staggered(leaf()))], &[])),
            [DOWN]
        );
    }

    #[test]
    fn a_row_of_an_activity_around_a_staggered_one_is_a_way_out() {
        let nested = |outer: &[(&str, &str)], inner: &[(&str, &str)]| {
            let boss = envelope(vec![("fight", leaf()), ("down", staggered(leaf()))], inner);
            let engage = around(envelope(vec![("boss", around(boss))], &[]));
            stuck(envelope(vec![("idle", leaf()), ("engage", engage)], outer))
        };
        const NESTED: &str = "components.behavior.activities.engage.layers.stages.activities.boss.layers.stages.activities.down";
        for (outer, inner, reported) in [
            (&[("idle", "engage")][..], &[("fight", "down")][..], true),
            // A `"*"` row naming the activity around it is skipped inside it.
            (&[("*", "engage")], &[], true),
            (&[("engage", "idle")], &[], false),
            (&[("*", "idle")], &[], false),
            (&[], &[("down", "fight")], false),
            (&[], &[("*", "fight")], false),
        ] {
            let expected: &[&str] = if reported { &[NESTED] } else { &[] };
            assert_eq!(nested(outer, inner), expected, "{outer:?} {inner:?}");
        }
    }

    #[test]
    fn only_the_outermost_of_nested_staggered_activities_is_reported() {
        for (rows, inner, expected) in [
            (&[][..], &[][..], &[DOWN][..]),
            // Leaving the inner one still leaves the enemy staggered.
            (&[], &[("sit", "rise")], &[DOWN]),
            (&[("down", "idle")], &[], &[]),
        ] {
            let stages = envelope(vec![("rise", leaf()), ("sit", staggered(leaf()))], inner);
            assert_eq!(
                stuck(envelope(
                    vec![("idle", leaf()), ("down", staggered(around(stages)))],
                    rows
                )),
                expected,
                "{rows:?} {inner:?}"
            );
        }
    }
}
