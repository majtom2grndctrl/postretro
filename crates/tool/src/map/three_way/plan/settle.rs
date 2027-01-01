//! Conflicts grown to all that hangs on them, and settled by one side.
//!
//! See: context/lib/build_pipeline.md §Merge

use std::collections::{BTreeMap, BTreeSet};

use super::{Fault, Plan, Take, Theirs};
use crate::map::three_way::keys;
use crate::map::three_way::subject::{Subjects, Who};
use crate::map::view::ObjectId;

impl Plan {
    /// Settle each conflict by taking `who`'s side of it, until nothing it
    /// leaves hangs on what it took out. With no side to take, the plan stays
    /// as it is, but for the conflicts that leaves.
    pub(in crate::map::three_way) fn settle(
        &mut self,
        subjects: &Subjects<'_>,
        prefer: Option<Who>,
    ) {
        loop {
            let _ = self.join_nested(subjects);
            self.join_ties(subjects);
            self.join_units();
            if let Some(who) = prefer {
                for conflict in self.conflicts.all() {
                    for subject in conflict.subjects {
                        self.takes[subject] = whole(subjects, who, subject);
                    }
                }
            }
            // What was taken may hold what is left in a new ring.
            if !(self.join_homes(subjects) | self.join_nested(subjects)) {
                return;
            }
        }
    }

    /// Join what a side put in for an object in a conflict, which its other
    /// version would share a place with. What a side added whole goes or stays
    /// whole.
    fn join_ties(&mut self, subjects: &Subjects<'_>) {
        let mut queue: Vec<usize> = self
            .conflicts
            .all()
            .into_iter()
            .flat_map(|conflict| conflict.subjects)
            .collect();
        while let Some(subject) = queue.pop() {
            let added = added_with(subjects, subject);
            for tied in self.ties.with(subject).chain(added) {
                if self.conflicts.join(subject, tied) {
                    queue.push(tied);
                }
            }
        }
    }

    /// Groups that one side put into each other one way and the other side
    /// the other way round would hold each other. Whether anything was joined.
    fn join_nested(&mut self, subjects: &Subjects<'_>) -> bool {
        let mut joined = false;
        let count = subjects.all.len();
        // Which walk first came by: one that meets itself went round.
        let mut walked = vec![usize::MAX; count];
        for first in 0..count {
            let mut at = Some(first);
            while let Some(here) = at.filter(|&at| walked[at] == usize::MAX) {
                walked[here] = first;
                at = self.home(subjects, here);
            }
            let Some(start) = at.filter(|&at| walked[at] == first) else {
                continue;
            };
            let mut here = start;
            loop {
                joined |= self.conflicts.fault(here, Fault::Nested);
                joined |= self.conflicts.join(start, here);
                here = self.home(subjects, here).expect("it goes round");
                if here == start {
                    break;
                }
            }
        }
        joined
    }

    /// An instance comes whole from one side: its name with what it holds.
    fn join_units(&mut self) {
        let held = self.conflicts.all().into_iter();
        let held: BTreeSet<usize> = held.flat_map(|conflict| conflict.subjects).collect();
        for unit in &self.units {
            if unit.iter().any(|at| held.contains(at)) {
                for &at in unit {
                    self.conflicts.join(unit[0], at);
                }
            }
        }
    }

    /// Join each object to what would hold it and is gone, and each container
    /// in a conflict over whether it is there to all that went with it.
    /// Whether anything was joined.
    fn join_homes(&mut self, subjects: &Subjects<'_>) -> bool {
        let mut joined = false;
        for subject in 0..subjects.all.len() {
            if !self.takes[subject].present {
                continue;
            }
            let Some(home) = self.home(subjects, subject) else {
                continue;
            };
            if !self.takes[home].present {
                let keeps = subjects.all[home].of(Who::Ours).is_some();
                let gone = if keeps { Who::Theirs } else { Who::Ours };
                let new = self.conflicts.fault(home, Fault::Gone(gone));
                joined |= self.conflicts.join(home, subject) | new;
            }
        }
        for conflict in self.conflicts.all() {
            for &(container, ref fault) in &conflict.faults {
                let Fault::Gone(gone) = *fault else {
                    continue;
                };
                if !subjects.all[container].is_container() {
                    continue;
                }
                let there = gone.other();
                for subject in 0..subjects.all.len() {
                    // What it held and the other side kept went elsewhere
                    // there, as an ungroup leaves it.
                    let went = subjects.all[subject].of(gone).is_none()
                        || subjects.home(gone, subject) != subjects.home(there, subject);
                    if subjects.all[subject].of(there).is_some()
                        && went
                        && subjects.is_in(there, subject, container)
                    {
                        joined |= self.conflicts.join(container, subject);
                    }
                }
            }
        }
        joined | self.join_emptied(subjects) | self.join_left(subjects)
    }

    /// A group that one side added around things whose conflicts left none of
    /// them in it goes with them.
    fn join_left(&mut self, subjects: &Subjects<'_>) -> bool {
        let mut held: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        let mut keeps: BTreeSet<usize> = BTreeSet::new();
        for (subject, at) in subjects.all.iter().enumerate() {
            for who in Who::BOTH {
                let home = subjects.home(who, subject).filter(|&home| {
                    let group = &subjects.all[home];
                    matches!(group.any(), ObjectId::Group(_))
                        && group.base().is_none()
                        && group.of(who.other()).is_none()
                        && self.takes[home].present
                });
                if let Some(home) = home.filter(|_| at.of(who).is_some()) {
                    held.entry(home).or_default().push(subject);
                }
            }
            if self.takes[subject].present {
                keeps.extend(self.home(subjects, subject));
            }
        }
        let mut joined = false;
        for (group, went) in held {
            if !keeps.contains(&group) {
                for subject in went {
                    joined |= self.conflicts.join(group, subject);
                }
            }
        }
        joined
    }

    /// A brush entity that loses its last brush to both sides would read as
    /// another kind of thing.
    fn join_emptied(&mut self, subjects: &Subjects<'_>) -> bool {
        let mut held: BTreeMap<usize, usize> = BTreeMap::new();
        let mut took: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for (subject, held_subject) in subjects.all.iter().enumerate() {
            if !matches!(held_subject.any(), ObjectId::Brush(_)) {
                continue;
            }
            if self.takes[subject].present {
                if let Some(home) = self.home(subjects, subject) {
                    *held.entry(home).or_default() += 1;
                }
            } else if let Some(home) = subjects.base_home(subject) {
                took.entry(home).or_default().push(subject);
            }
        }
        let mut joined = false;
        for (home, brushes) in took {
            let is_entity = matches!(subjects.all[home].any(), ObjectId::Entity(_));
            // One side alone that empties it makes it what it makes it.
            let emptied = |who: Who| {
                let gone = |&brush: &usize| subjects.all[brush].of(who).is_none();
                brushes.iter().all(gone)
            };
            if !is_entity
                || !self.takes[home].present
                || held.contains_key(&home)
                || Who::BOTH.into_iter().any(emptied)
            {
                continue;
            }
            joined |= self.conflicts.fault(home, Fault::Emptied);
            for brush in brushes {
                joined |= self.conflicts.join(home, brush);
            }
        }
        joined
    }
}

/// The outermost container that one side added around `subject`, with all it
/// holds.
fn added_with(subjects: &Subjects<'_>, subject: usize) -> Vec<usize> {
    let added = |who: Who, at: usize| {
        let held = &subjects.all[at];
        held.base().is_none() && held.of(who).is_some() && held.of(who.other()).is_none()
    };
    let Some(who) = Who::BOTH.into_iter().find(|&who| added(who, subject)) else {
        return Vec::new();
    };
    let mut outer = subject;
    while let Some(home) = subjects.home(who, outer).filter(|&home| added(who, home)) {
        outer = home;
    }
    let layer = matches!(subjects.all[outer].any(), ObjectId::Layer(_));
    if outer == subject || layer {
        return Vec::new();
    }
    let mut found = subjects.all_in(who, outer);
    found.push(outer);
    found
}

/// `subject` as `who` has it.
pub(in crate::map::three_way) fn whole(subjects: &Subjects<'_>, who: Who, subject: usize) -> Take {
    let held = &subjects.all[subject];
    let theirs = match who {
        Who::Ours => Theirs::default(),
        Who::Theirs => Theirs {
            keys: match (
                subjects.entity(Some(Who::Ours), subject),
                subjects.entity(Some(Who::Theirs), subject),
            ) {
                (Some(a), Some(b)) => keys::differing(a, b),
                _ => BTreeSet::new(),
            },
            body: true,
            home: true,
            link: true,
            motion: true,
        },
    };
    Take {
        present: held.of(who).is_some(),
        theirs,
    }
}
