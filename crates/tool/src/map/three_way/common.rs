//! Branches with several common versions. Against one of them alone, a side
//! that put something back reads as one that never touched it, so what a
//! merge makes of each object must come out alike against them all.
//!
//! See: context/lib/build_pipeline.md §Merge

use std::collections::{BTreeSet, HashMap, HashSet};

use super::instance::Library;
use super::motion::{STILL, alike};
use super::plan::{Fault, Plan, Take};
use super::subject::{Subjects, Who};
use crate::map::view::ObjectId;

/// What a merge from one common version makes of each object that a side
/// holds.
pub(super) struct Decided {
    /// The one object it is on both sides, and what becomes of it.
    of: HashMap<(Who, ObjectId), (Option<ObjectId>, Take)>,
    conflicts: Vec<Vec<(Who, ObjectId, Option<Fault>)>>,
    /// What either side put in for a thing that both took out.
    puts: HashSet<(Who, ObjectId)>,
}

impl Decided {
    pub(super) fn of(subjects: &Subjects<'_>, library: &Library<'_>) -> Self {
        let mut plan = Plan::of(subjects, library, &[]);
        plan.settle(subjects, None);
        let conflicts = plan.conflicts.all().into_iter().map(|conflict| {
            let sides = |subject: usize, fault: Option<Fault>| {
                let held = subjects.all[subject];
                Who::BOTH
                    .into_iter()
                    .filter_map(move |who| Some((who, held.of(who)?, fault.clone())))
            };
            let faults = conflict.faults.iter();
            let faults = faults.flat_map(|(subject, fault)| sides(*subject, Some(fault.clone())));
            let rest = conflict.subjects.iter();
            faults
                .chain(rest.flat_map(|&subject| sides(subject, None)))
                .collect()
        });
        let conflicts = conflicts.collect();
        Self {
            of: decided(subjects, &plan),
            conflicts,
            puts: held(subjects, &plan.puts).collect(),
        }
    }

    /// Whether one of `adds` is something a side put in for what both took out
    /// of this common version too.
    pub(super) fn replaces(&self, subjects: &Subjects<'_>, adds: &BTreeSet<usize>) -> bool {
        held(subjects, adds).any(|object| self.puts.contains(&object))
    }
}

/// Each of `of`, by what it is on each side.
fn held<'s>(
    subjects: &'s Subjects<'_>,
    of: &'s BTreeSet<usize>,
) -> impl Iterator<Item = (Who, ObjectId)> + 's {
    of.iter().flat_map(move |&subject| {
        let held = subjects.all[subject];
        let sides = Who::BOTH.into_iter();
        sides.filter_map(move |who| Some((who, held.of(who)?)))
    })
}

fn decided(
    subjects: &Subjects<'_>,
    plan: &Plan,
) -> HashMap<(Who, ObjectId), (Option<ObjectId>, Take)> {
    let mut found = HashMap::new();
    for (subject, held) in subjects.all.iter().enumerate() {
        let take = told_apart(subjects, subject, &plan.takes[subject]);
        for who in Who::BOTH {
            if let Some(object) = held.of(who) {
                found.insert((who, object), (held.of(who.other()), take.clone()));
            }
        }
    }
    found
}

/// `take`, less what it takes from `theirs` that `ours` holds alike.
fn told_apart(subjects: &Subjects<'_>, subject: usize, take: &Take) -> Take {
    let [ours, theirs] = Who::BOTH;
    let held = subjects.all[subject];
    if held.of(ours).is_none() || held.of(theirs).is_none() {
        return take.clone();
    }
    let of = |who: Who| {
        (
            subjects.body(Some(who), subject),
            subjects.home(who, subject),
            subjects.link(Some(who), subject),
        )
    };
    let (ours_held, theirs_held) = (of(ours), of(theirs));
    let motion = |who: Who| subjects.motion(who, subject).unwrap_or(STILL);
    let mut take = take.clone();
    take.theirs.body &= ours_held.0 != theirs_held.0;
    take.theirs.home &= ours_held.1 != theirs_held.1;
    take.theirs.link &= ours_held.2 != theirs_held.2;
    take.theirs.motion &= !alike(&motion(ours), &motion(theirs));
    take
}

impl Plan {
    /// Conflicts over each object that the merge from another common version
    /// makes something else of, and over each that version conflicts on.
    pub(super) fn join_others(&mut self, subjects: &Subjects<'_>, others: &[Decided]) {
        let here = decided(subjects, self);
        for other in others {
            for (subject, held) in subjects.all.iter().enumerate() {
                for who in Who::BOTH {
                    let Some(object) = held.of(who) else {
                        continue;
                    };
                    let (mine, its) = (&here[&(who, object)], &other.of[&(who, object)]);
                    if mine == its {
                        continue;
                    }
                    self.conflicts.fault(subject, Fault::Undone);
                    let partner = its
                        .0
                        .and_then(|it| subjects.subject_in(Some(who.other()), it));
                    if let Some(partner) = partner {
                        self.conflicts.join(subject, partner);
                    }
                }
            }
            for conflict in &other.conflicts {
                let mut first = None;
                for (who, object, fault) in conflict {
                    let Some(subject) = subjects.subject_in(Some(*who), *object) else {
                        continue;
                    };
                    if let Some(fault) = fault {
                        self.conflicts.fault(subject, fault.clone());
                    }
                    self.conflicts.join(*first.get_or_insert(subject), subject);
                }
            }
        }
    }
}
