//! One thing replaced two ways. Most brush edits read as one brush gone and
//! others added, so two carves of one wall would otherwise both stand, each
//! filling the other's doorway.
//!
//! See: context/lib/build_pipeline.md §Merge

use std::collections::{BTreeMap, BTreeSet};

use super::common::Decided;
use super::instance::Instances;
use super::plan::{Conflict, Conflicts, Fault, Plan};
use super::strangers::is_in_instance;
use super::subject::{Subjects, Who};
use super::things::{Thing, group_bounds, meets, things};
use crate::map::prefab::InstanceName;
use crate::map::view::ObjectId;

/// What `by` took out, and may have put something in for.
#[derive(Debug, Clone)]
pub(crate) struct Replaced {
    pub(super) gone: usize,
    pub(crate) added: Vec<usize>,
    pub(crate) by: Who,
    /// Whether the result has it, as the other side does.
    pub(super) stays: bool,
}

/// Per side, each object tied to what the side took out and put in for it.
pub(super) struct Ties {
    of: [BTreeMap<usize, BTreeSet<usize>>; 2],
}

impl Ties {
    /// What goes with `subject` where one side is taken whole.
    pub(super) fn with(&self, subject: usize) -> impl Iterator<Item = usize> + '_ {
        let found = self.of.iter().filter_map(move |ties| ties.get(&subject));
        found.flatten().copied()
    }
}

/// Whether `thing` stands in for `gone`.
fn replaces(thing: &Thing<'_>, gone: &Thing<'_>) -> bool {
    thing.is_where(gone) || thing.has_size_of(gone)
}

pub(super) struct Found {
    pub(super) ties: Ties,
    pub(super) maybe: Vec<Replaced>,
    /// What either side put in for a thing that both took out.
    pub(super) puts: BTreeSet<usize>,
}

/// Find each object that both sides replaced, and not alike, and what one of
/// them alone may have moved. `others` is what the merges from the other common
/// versions make of them.
pub(super) fn find(
    subjects: &Subjects<'_>,
    instances: &Instances,
    others: &[Decided],
    conflicts: &mut Conflicts,
) -> Found {
    let all = &subjects.all;
    let is_loose = |at: usize| !instances.holds_part(at);
    let added = |who: Who| {
        things(subjects, Some(who), |at| {
            let held = &all[at];
            held.base().is_none() && held.of(who.other()).is_none() && is_loose(at)
        })
    };
    let adds = Who::BOTH.map(added);
    let ties = Ties {
        of: [
            ties(subjects, Who::Ours, &adds[0]),
            ties(subjects, Who::Theirs, &adds[1]),
        ],
    };
    let gone = things(subjects, None, |at| {
        is_loose(at) && Who::BOTH.into_iter().all(|who| all[at].of(who).is_none())
    });
    let alike = things(subjects, Some(Who::Ours), |at| {
        is_loose(at) && all[at].base().is_none() && all[at].of(Who::Theirs).is_some()
    });
    let settled = settled(&gone, &alike);
    let mut maybe = Vec::new();
    let mut puts = BTreeSet::new();
    for (gone, settled) in gone.iter().zip(settled) {
        // Another instance elsewhere is no crate that moved, whatever its
        // parts look like.
        let adds = [0, 1].map(|at| -> Vec<&Thing<'_>> {
            let was_part = is_part(subjects, None, gone.subject);
            let others = adds[at].iter().filter(|thing| {
                thing.is_where(gone)
                    || !was_part
                    || !is_part(subjects, Some(Who::BOTH[at]), thing.subject)
            });
            others.collect()
        });
        let tied = adds.each_ref().map(|adds| {
            let tie = |thing: &&&Thing<'_>| match settled {
                true => thing.is_where(gone),
                false => replaces(thing, gone),
            };
            adds.iter().filter(tie).collect::<Vec<_>>()
        });
        let of_kind = adds.each_ref().map(|adds| {
            let alike = |thing: &&&Thing<'_>| thing.is_kind_of(gone);
            adds.iter().filter(alike).collect::<Vec<_>>()
        });
        let adds: BTreeSet<usize> = tied
            .iter()
            .chain(&of_kind)
            .flatten()
            .flat_map(|thing| &thing.parts)
            .copied()
            .collect();
        // Against a later common version that lacks it, no side took it out.
        if !others.iter().all(|other| other.replaces(subjects, &adds)) {
            continue;
        }
        puts.extend(adds);
        let both = !settled && of_kind.iter().all(|found| !found.is_empty());
        if both || tied.iter().any(|found| !found.is_empty()) {
            conflicts.fault(gone.subject, Fault::Replaced);
            let kinds = if both { &of_kind[..] } else { &[] };
            for thing in tied.iter().chain(kinds).flatten() {
                for &part in &thing.parts {
                    conflicts.join(gone.subject, part);
                }
            }
            for &part in &gone.parts {
                conflicts.join(gone.subject, part);
            }
        } else if !settled {
            for (who, found) in Who::BOTH.into_iter().zip(&of_kind) {
                if !found.is_empty() {
                    maybe.push(Replaced {
                        gone: gone.subject,
                        added: found.iter().map(|thing| thing.subject).collect(),
                        by: who,
                        stays: false,
                    });
                }
            }
        }
    }
    add_groups(subjects, conflicts);
    Found { ties, maybe, puts }
}

/// What the result has that may be a thing taken out, moved.
pub(super) fn told(subjects: &Subjects<'_>, plan: &Plan, settled: &[Conflict]) -> Vec<Replaced> {
    let maybe = plan.maybe.iter().cloned().filter_map(|mut held| {
        held.added.retain(|&at| plan.takes[at].present);
        (!held.added.is_empty()).then_some(held)
    });
    maybe.chain(beside(subjects, plan, settled)).collect()
}

/// What a settled conflict leaves as the side preferred has it, where the
/// other took it out and added, where the result has it too, what may be it.
fn beside(subjects: &Subjects<'_>, plan: &Plan, settled: &[Conflict]) -> Vec<Replaced> {
    let all = &subjects.all;
    let taken: BTreeSet<usize> = settled
        .iter()
        .flat_map(|held| held.subjects.clone())
        .collect();
    let mut found = Vec::new();
    for who in Who::BOTH {
        let faults = settled.iter().flat_map(|held| &held.faults);
        let gone = faults.filter(|(_, fault)| *fault == Fault::Gone(who));
        let gone: BTreeSet<usize> = gone.map(|&(at, _)| at).collect();
        let gone = things(subjects, None, |at| {
            gone.contains(&at) && plan.takes[at].present
        });
        if gone.is_empty() {
            continue;
        }
        let added = things(subjects, Some(who), |at| {
            all[at].base().is_none()
                && all[at].of(who.other()).is_none()
                && plan.takes[at].present
                && !taken.contains(&at)
        });
        for gone in gone {
            let alike = added.iter().filter(|thing| thing.is_kind_of(&gone));
            let added: Vec<usize> = alike.map(|thing| thing.subject).collect();
            if !added.is_empty() {
                found.push(Replaced {
                    gone: gone.subject,
                    added,
                    by: who,
                    stays: true,
                });
            }
        }
    }
    found
}

/// Whether an instance holds `subject` in `who`'s map, or in the base.
fn is_part(subjects: &Subjects<'_>, who: Option<Who>, subject: usize) -> bool {
    let held = &subjects.all[subject];
    let object = who.map_or(held.base(), |who| held.of(who));
    object.is_some_and(|object| is_in_instance(&subjects.read(who).index.view, object))
}

/// Which of `gone` both sides put back alike: each of `alike` settles one,
/// what it stands on before what it only resembles.
fn settled(gone: &[Thing<'_>], alike: &[Thing<'_>]) -> Vec<bool> {
    let mut settled = vec![false; gone.len()];
    let mut used = vec![false; alike.len()];
    let steps: [fn(&Thing<'_>, &Thing<'_>) -> bool; 3] = [
        |thing, gone| thing.is_where(gone),
        |thing, gone| thing.has_size_of(gone),
        |thing, gone| thing.is_kind_of(gone),
    ];
    for (step, is) in steps.iter().enumerate() {
        for (at, thing) in alike.iter().enumerate() {
            if used[at] {
                continue;
            }
            for (gone, settled) in gone.iter().zip(&mut settled) {
                if (step == 0 || !*settled) && is(thing, gone) {
                    *settled = true;
                    used[at] = true;
                    // One brush may fill what several left.
                    if step > 0 {
                        break;
                    }
                }
            }
        }
    }
    settled
}

/// What `who` took out of the base or reshaped, with what it put there. What
/// then has no match goes with the nearest that may be it, moved, so that a
/// row spaced anew goes or stays whole.
fn ties(
    subjects: &Subjects<'_>,
    who: Who,
    added: &[Thing<'_>],
) -> BTreeMap<usize, BTreeSet<usize>> {
    let all = &subjects.all;
    let took = things(subjects, None, |at| all[at].of(who).is_none());
    let reshaped = things(subjects, Some(who), |at| {
        matches!(all[at].any(), ObjectId::Brush(_))
            && all[at].base().is_some()
            && subjects.body(None, at) != subjects.body(Some(who), at)
    });
    let mut ties: BTreeMap<usize, BTreeSet<usize>> = BTreeMap::new();
    let mut tie = |gone: &Thing<'_>, thing: &Thing<'_>| {
        let parts: Vec<usize> = gone.parts.iter().chain(&thing.parts).copied().collect();
        for &part in &parts {
            ties.entry(part).or_default().extend(&parts);
        }
    };
    let mut is_tied = vec![false; took.len()];
    let mut loose = Vec::new();
    for (at, thing) in added.iter().chain(&reshaped).enumerate() {
        let mut stands = false;
        for (gone, is_tied) in took.iter().zip(&mut is_tied) {
            if thing.is_where(gone) {
                tie(gone, thing);
                *is_tied = true;
                stands = true;
            }
        }
        if !stands && at < added.len() {
            loose.push(thing);
        }
    }
    let mut pairs = Vec::new();
    for (at, gone) in took.iter().enumerate().filter(|(at, _)| !is_tied[*at]) {
        let like = loose.iter().enumerate();
        let like = like.filter(|(_, thing)| thing.is_as(gone));
        pairs.extend(like.map(|(with, thing)| (thing.apart(gone), at, with)));
    }
    pairs.sort_by(|a, b| a.0.total_cmp(&b.0).then((a.1, a.2).cmp(&(b.1, b.2))));
    let mut is_used = vec![false; loose.len()];
    for (_, gone, thing) in pairs {
        if !is_tied[gone] && !is_used[thing] {
            (is_tied[gone], is_used[thing]) = (true, true);
            tie(&took[gone], loose[thing]);
        }
    }
    ties
}

/// A group of one name, or an instance of one prefab, that each side adds in
/// one place, and not alike.
fn add_groups(subjects: &Subjects<'_>, conflicts: &mut Conflicts) {
    // By the prefab, where the name is that of an instance.
    type Named = (Option<String>, String);
    let added = |who: Who| {
        let mut named: BTreeMap<Named, Vec<usize>> = BTreeMap::new();
        for (at, held) in subjects.all.iter().enumerate() {
            let Some(ObjectId::Group(group)) = held.of(who) else {
                continue;
            };
            if held.base().is_none() && held.of(who.other()).is_none() {
                let name = &subjects.read(Some(who)).index.view.groups[group].name;
                let name = match InstanceName::read(name) {
                    Some(instance) => (Some(instance.prefab), String::new()),
                    None => (None, name.clone()),
                };
                named.entry(name).or_default().push(at);
            }
        }
        named
    };
    let [ours, theirs] = Who::BOTH.map(added);
    for (name, ours) in ours {
        for &a in &ours {
            for &b in theirs.get(&name).into_iter().flatten() {
                let bounds = [(Who::Ours, a), (Who::Theirs, b)]
                    .map(|(who, at)| group_bounds(subjects, who, at));
                let [Some(x), Some(y)] = &bounds else {
                    continue;
                };
                if meets(x, y) {
                    conflicts.fault(a, Fault::AddedTwice);
                    conflicts.fault(b, Fault::AddedTwice);
                    conflicts.join(a, b);
                    for (who, group) in [(Who::Ours, a), (Who::Theirs, b)] {
                        for at in subjects.all_in(who, group) {
                            conflicts.join(group, at);
                        }
                    }
                }
            }
        }
    }
}
