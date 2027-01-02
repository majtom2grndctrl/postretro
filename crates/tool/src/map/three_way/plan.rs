//! What a merge makes of each object: whose it takes, and what neither side
//! can have without the other losing something.
//!
//! See: context/lib/build_pipeline.md §Merge

mod conflicts;
mod settle;

use std::collections::{BTreeSet, HashMap, HashSet};

use super::common::Decided;
use super::instance::{Instances, Library, Updated};
use super::keys;
use super::motion::{STILL, alike};
use super::replaced::{self, Replaced, Ties};
use super::subject::{Subjects, Who};
use crate::map::edit::facing::is_facing_key;
use crate::map::view::ObjectId;
use crate::map::view::containers::TB_NAME_KEY;

pub(super) use conflicts::Conflicts;
pub(crate) use conflicts::{Conflict, Fault};
pub(super) use settle::whole;

/// Of `theirs`, what the result takes over `ours`.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct Theirs {
    pub(super) keys: BTreeSet<String>,
    pub(super) body: bool,
    pub(super) home: bool,
    pub(super) link: bool,
    pub(super) motion: bool,
}

/// What the result makes of an object.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct Take {
    pub(super) present: bool,
    pub(super) theirs: Theirs,
}

/// What `who` did to an object of the base.
pub(super) fn changed(subjects: &Subjects<'_>, who: Who, subject: usize) -> bool {
    let held = &subjects.all[subject];
    match (held.base(), held.of(who)) {
        (None, None) => false,
        (Some(_), Some(_)) => {
            let keys = match (
                subjects.entity(None, subject),
                subjects.entity(Some(who), subject),
            ) {
                (Some(a), Some(b)) => !keys::differing(a, b).is_empty(),
                _ => false,
            };
            keys || subjects.body(None, subject) != subjects.body(Some(who), subject)
                || subjects.home(who, subject) != subjects.base_home(subject)
                || subjects.relinked(who, subject)
                || held.is_container()
                    && subjects
                        .motion(who, subject)
                        .is_some_and(|motion| !alike(&motion, &STILL))
        }
        _ => true,
    }
}

/// Whether what `who` changed of it hangs on where it stands. Another colour
/// of a lamp does not.
fn places(subjects: &Subjects<'_>, who: Who, subject: usize) -> bool {
    let [base, side] = [None, Some(who)].map(|of| subjects.entity(of, subject));
    let (Some(base), Some(side)) = (base, side) else {
        return true;
    };
    subjects.body(None, subject) != subjects.body(Some(who), subject)
        || subjects.home(who, subject) != subjects.base_home(subject)
        || subjects.relinked(who, subject)
        || subjects
            .motion(who, subject)
            .is_some_and(|by| !by.is_still())
        || keys::differing(base, side)
            .iter()
            .any(|key| key == "origin" || is_facing_key(key))
}

/// What the result makes of each object, before any conflict is settled.
pub(super) struct Plan {
    pub(super) takes: Vec<Take>,
    pub(super) conflicts: Conflicts,
    /// What both took out, and one alone may have moved.
    pub(super) maybe: Vec<Replaced>,
    /// What either side put in for a thing that both took out.
    pub(super) puts: BTreeSet<usize>,
    updated: Vec<Updated>,
    ties: Ties,
    /// Each instance whose body one side gives, with all it holds.
    units: Vec<Vec<usize>>,
    changed: [Vec<bool>; 2],
}

/// One thing three maps say of an object: whether the result takes `theirs`,
/// or `None` where the two sides changed it unlike.
fn three<T: PartialEq>(base: Option<T>, ours: T, theirs: T) -> Option<bool> {
    let held = base.as_ref();
    if ours == theirs || held == Some(&theirs) {
        Some(false)
    } else if held == Some(&ours) {
        Some(true)
    } else {
        None
    }
}

impl Plan {
    /// `others` is what the merges from the other common versions make of them.
    pub(super) fn of(subjects: &Subjects<'_>, library: &Library<'_>, others: &[Decided]) -> Self {
        let count = subjects.all.len();
        let changed = Who::BOTH.map(|who| {
            (0..count)
                .map(|subject| changed(subjects, who, subject))
                .collect::<Vec<bool>>()
        });
        let mut conflicts = Conflicts::new(count);
        let mut instances = Instances::of(subjects, library);
        let found = replaced::find(subjects, &instances, others, &mut conflicts);
        let mut plan = Self {
            takes: Vec::with_capacity(count),
            conflicts,
            maybe: found.maybe,
            puts: found.puts,
            updated: std::mem::take(&mut instances.updated),
            ties: found.ties,
            units: Vec::new(),
            changed,
        };
        for subject in 0..count {
            let take = plan.take(subjects, subject, &instances);
            plan.takes.push(take);
        }
        instances.settle(subjects, &mut plan.takes, &mut plan.conflicts);
        plan.units = instances.into_units();
        plan.join_unsure(subjects);
        plan
    }

    pub(super) fn changed(&self, who: Who, subject: usize) -> bool {
        self.changed[match who {
            Who::Ours => 0,
            Who::Theirs => 1,
        }][subject]
    }

    fn take(&mut self, subjects: &Subjects<'_>, subject: usize, instances: &Instances) -> Take {
        let held = subjects.all[subject];
        let is_part = instances.holds_part(subject);
        let (ours, theirs) = (held.of(Who::Ours), held.of(Who::Theirs));
        let based = held.base().is_some();
        if (ours.is_none() || theirs.is_none()) && held.any() != ObjectId::Worldspawn {
            let there = if ours.is_some() {
                Who::Ours
            } else {
                Who::Theirs
            };
            if !is_part
                && based
                && (ours.is_some() || theirs.is_some())
                && self.changed(there, subject)
            {
                self.conflicts.fault(subject, Fault::Gone(there.other()));
            }
            return Take {
                present: !based && (ours.is_some() || theirs.is_some()),
                theirs: Theirs::default(),
            };
        }
        let mut take = Take {
            present: true,
            theirs: Theirs::default(),
        };
        let mut apart = Vec::new();
        if let (Some(ours), Some(theirs)) = (
            subjects.entity(Some(Who::Ours), subject),
            subjects.entity(Some(Who::Theirs), subject),
        ) {
            let merged = keys::merged(subjects.entity(None, subject), ours, theirs);
            take.theirs.keys = merged.theirs;
            apart.extend(merged.apart.into_iter().map(Fault::Key));
        }
        let mut choose = |fault: Fault, found: Option<bool>| match found {
            Some(theirs) => theirs,
            None => {
                apart.push(fault);
                false
            }
        };
        let [ours, theirs] = Who::BOTH.map(Some);
        take.theirs.body = choose(
            Fault::Body,
            three(
                based.then(|| subjects.body(None, subject)),
                subjects.body(ours, subject),
                subjects.body(theirs, subject),
            ),
        );
        take.theirs.home = choose(
            Fault::Home,
            three(
                based.then(|| subjects.base_home(subject)),
                subjects.home(Who::Ours, subject),
                subjects.home(Who::Theirs, subject),
            ),
        );
        if matches!(held.any(), ObjectId::Group(_)) && based {
            let [ours, theirs] = Who::BOTH.map(|who| {
                let moved = subjects.relinked(who, subject);
                moved.then(|| subjects.link(Some(who), subject))
            });
            take.theirs.link = choose(Fault::Link, three(Some(None), ours, theirs));
        } else if matches!(held.any(), ObjectId::Group(_)) && subjects.linked_apart(subject) {
            choose(Fault::Link, None);
        }
        if held.is_container() && based {
            let [ours, theirs] = Who::BOTH
                .map(|who| subjects.motion(who, subject))
                .map(|motion| motion.unwrap_or(STILL));
            let still = Who::BOTH.map(|who| {
                let motion = match who {
                    Who::Ours => &ours,
                    Who::Theirs => &theirs,
                };
                alike(motion, &STILL)
            });
            let found = match still {
                _ if alike(&ours, &theirs) => Some(false),
                [true, _] => Some(true),
                [_, true] => Some(false),
                _ => None,
            };
            take.theirs.motion = choose(Fault::Moved, found);
        }
        let of_body = |fault: &Fault| instances.settles(subject, fault);
        for fault in apart.into_iter().filter(|fault| !of_body(fault)) {
            self.conflicts.fault(subject, fault);
        }
        take
    }

    /// Conflicts over a container of which nothing says what became of it on
    /// one side, where the other changed it or something in it.
    fn join_unsure(&mut self, subjects: &Subjects<'_>) {
        for who in Who::BOTH {
            let framed = subjects.side(who).framed;
            let unsure = framed.unsure.iter().map(|&object| {
                let list = vec![subjects.based(object)];
                (list, Fault::Unsure(who), true)
            });
            let mixed = framed.mixed.iter().map(|copies| {
                let base = copies.base.iter().map(|&at| (None, at));
                let side = copies.side.iter().map(|&at| (Some(who), at));
                let all = base.chain(side);
                let all = all.filter_map(|(of, at)| subjects.subject_in(of, ObjectId::Group(at)));
                (all.collect(), Fault::Mixed(who), false)
            });
            let others = framed.others.iter().map(|&entity| {
                let list = vec![subjects.based(ObjectId::Entity(entity))];
                (list, Fault::Elsewhere(who), false)
            });
            let doubts: Vec<(Vec<usize>, Fault, bool)> =
                unsure.chain(mixed).chain(others).collect();
            for (containers, fault, is_place) in doubts {
                let mut touched = self.changed_in(subjects, who.other(), &containers);
                if is_place {
                    let alone = self.alone_in(subjects, who, containers[0]);
                    let is_told = |at: usize| {
                        let class = subjects.entity(None, at).map(|entity| entity.classname());
                        at == containers[0] || class.is_some_and(|class| alone.contains(class))
                    };
                    touched.retain(|&at| places(subjects, who.other(), at) || !is_told(at));
                }
                if touched.is_empty() {
                    continue;
                }
                let own = self.changed_in(subjects, who, &containers);
                let first = containers[0];
                for &container in &containers {
                    self.conflicts.fault(container, fault.clone());
                    self.conflicts.join(first, container);
                }
                for at in touched.into_iter().chain(own) {
                    self.conflicts.join(first, at);
                }
            }
        }
    }

    /// The classes `container` holds one entity of, in the base and as `who`
    /// has it. Nothing but where they stand tells two apart.
    fn alone_in<'i>(
        &self,
        subjects: &Subjects<'i>,
        who: Who,
        container: usize,
    ) -> HashSet<&'i str> {
        let mut count: HashMap<&str, [usize; 2]> = HashMap::new();
        for at in 0..subjects.all.len() {
            let is_in = [
                subjects.was_in(at, container),
                subjects.is_in(who, at, container),
            ];
            for (file, of) in [None, Some(who)].into_iter().enumerate() {
                if let Some(entity) = subjects.entity(of, at).filter(|_| is_in[file]) {
                    count.entry(entity.classname()).or_default()[file] += 1;
                }
            }
        }
        count.retain(|_, held| *held == [1, 1]);
        count.into_keys().collect()
    }

    /// A conflict over what cannot be written where the result has it, with
    /// each container around it that either side moved: with one side's
    /// motions alone it stands as that side wrote it. Whether any is new.
    pub(super) fn join_unwritable(
        &mut self,
        subjects: &Subjects<'_>,
        subject: usize,
        reason: &str,
    ) -> bool {
        let fault = Fault::Unwritable(reason.to_string());
        let mut new = self.conflicts.fault(subject, fault);
        let around = |home: &usize| self.home(subjects, *home);
        let around: Vec<usize> = std::iter::successors(around(&subject), around).collect();
        for container in around {
            let motions = Who::BOTH.map(|who| subjects.motion(who, container));
            if motions.iter().flatten().any(|motion| !motion.is_still()) {
                new |= self.conflicts.join(subject, container);
            }
        }
        new
    }

    /// The instances both sides updated, each with the side whose version the
    /// result has.
    pub(super) fn updated(&self) -> Vec<Updated> {
        let updated = self.updated.iter().cloned().map(|mut held| {
            if self.takes[held.group].theirs.keys.contains(TB_NAME_KEY) {
                held.body = Who::Theirs;
            }
            held
        });
        let is_there = |held: &Updated| self.takes[held.group].present;
        updated.filter(is_there).collect()
    }

    /// Conflicts over the copies of each link in `unlike`, with what either
    /// side changed in them. Whether any is new.
    pub(super) fn join_copies(&mut self, subjects: &Subjects<'_>, unlike: &[Vec<usize>]) -> bool {
        let mut new = false;
        for copies in unlike {
            for &copy in copies {
                new |= self.conflicts.fault(copy, Fault::Copies);
            }
            let changed = Who::BOTH.map(|who| self.changed_of(subjects, who, copies));
            for &at in copies.iter().chain(changed.iter().flatten()) {
                self.conflicts.join(copies[0], at);
            }
        }
        new
    }

    /// What `who` changed of `containers` and of all in them.
    pub(super) fn changed_in(
        &self,
        subjects: &Subjects<'_>,
        who: Who,
        containers: &[usize],
    ) -> Vec<usize> {
        let held = |at: usize| {
            containers.iter().any(|&container| {
                at == container
                    || subjects.is_in(who, at, container)
                    || subjects.was_in(at, container)
            })
        };
        (0..subjects.all.len())
            .filter(|&at| self.changed(who, at) && held(at))
            .collect()
    }

    /// What `who` changed of `containers`, and of all in them on any side or
    /// in the result.
    pub(super) fn changed_of(
        &self,
        subjects: &Subjects<'_>,
        who: Who,
        containers: &[usize],
    ) -> Vec<usize> {
        let mut found = self.changed_in(subjects, who, containers);
        let comes_in = |&at: &usize| {
            self.changed(who, at)
                && self.takes[at].present
                && std::iter::successors(self.home(subjects, at), |&home| self.home(subjects, home))
                    .any(|home| containers.contains(&home))
        };
        found.extend((0..subjects.all.len()).filter(comes_in));
        found
    }

    /// The object that holds `subject` in the result.
    pub(super) fn home(&self, subjects: &Subjects<'_>, subject: usize) -> Option<usize> {
        let ours = subjects.all[subject].of(Who::Ours).is_some();
        let theirs = self.takes[subject].theirs.home || !ours;
        let who = if theirs { Who::Theirs } else { Who::Ours };
        subjects.home(who, subject)
    }

    /// The side on whose link the result has a group.
    pub(super) fn linked_as(&self, subjects: &Subjects<'_>, subject: usize) -> Who {
        let ours = subjects.all[subject].of(Who::Ours).is_some();
        match self.takes[subject].theirs.link || !ours {
            true => Who::Theirs,
            false => Who::Ours,
        }
    }
}
