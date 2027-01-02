//! What a merge tells of itself, for who ran it: each conflict with what
//! both sides did, what the result changes where nobody may look, and what
//! to look at. Changes read as `diff` prints them.
//!
//! See: context/lib/build_pipeline.md §Merge

use std::collections::{BTreeMap, BTreeSet};

use super::after::After;
use super::instance::Updated;
use super::locks::Locked;
use super::piles::Pile;
use super::plan::{Conflict, Fault, changed};
use super::reaches::{Redirected, Ridden};
use super::replaced::Replaced;
use super::subject::{Subjects, Who};
use super::{Maps, Warnings};
use crate::map::index::Index;
use crate::map::index::descriptor::shell_word;
use crate::map::query::diff::entries_json;
use crate::map::query::diff::pair::Pairs;
use crate::map::query::diff::report::{self, Entry, Report as Change, Sizes};
use crate::map::verbs::json::Json;
use crate::map::verbs::read::diff_text;
use crate::map::view::ObjectId;

/// Changes one side made of the base.
#[derive(Debug)]
pub(crate) struct Changes {
    pub(crate) text: String,
    pub(crate) json: Json,
    pub(crate) is_empty: bool,
}

impl Changes {
    pub(crate) fn between(old: &Index<'_>, new: &Index<'_>, entries: &[Entry]) -> Self {
        Self {
            text: diff_text(old, new, entries),
            json: entries_json(old, new, entries).build(),
            is_empty: entries.is_empty(),
        }
    }
}

/// A conflict: why, and what each side did.
#[derive(Debug)]
pub(crate) struct Stuck {
    pub(crate) why: Vec<String>,
    /// Of `ours` and of `theirs`.
    pub(crate) did: [Changes; 2],
}

#[derive(Debug)]
pub(crate) struct Report {
    pub(crate) conflicts: Vec<Stuck>,
    /// What `theirs` changed beside the conflicts and `ours` does not hold.
    pub(crate) lacking: Changes,
    /// What changes in a region a side locked.
    pub(crate) locked: Vec<String>,
    pub(crate) warnings: Vec<String>,
}

impl Who {
    pub(crate) fn word(self) -> &'static str {
        match self {
            Self::Ours => "ours",
            Self::Theirs => "theirs",
        }
    }
}

/// What one side changed of the base, each by the objects it is of.
struct Did<'s> {
    subjects: &'s Subjects<'s>,
    who: Who,
    entries: BTreeMap<usize, Entry>,
}

impl<'s> Did<'s> {
    fn of(subjects: &'s Subjects<'s>, who: Who, sizes: &Sizes<'_>) -> Self {
        let (base, side) = (subjects.base.index, subjects.side(who).file);
        let pairs = pairs((base, side), subjects, |at| {
            let held = &subjects.all[at];
            (held.base(), held.of(who))
        });
        let entries = report::diff(base, side, &pairs, sizes, false).into_iter();
        let entries = entries
            .filter(|entry| !matches!(entry.reports.as_slice(), [Change::Readdressed]))
            .filter_map(|entry| {
                let at = match (entry.old, entry.new) {
                    (Some(old), _) => subjects.subject_in(None, old),
                    (None, new) => subjects.subject_in(Some(who), new?),
                };
                Some((at?, entry))
            })
            .collect();
        Self {
            subjects,
            who,
            entries,
        }
    }

    fn changes(&self, pick: impl Fn(usize) -> bool) -> Changes {
        let entries = self.entries.iter().filter(|(at, _)| pick(**at));
        let mut entries: Vec<Entry> = entries.map(|(_, entry)| entry.clone()).collect();
        let (old, new) = (self.subjects.base.index, self.subjects.side(self.who).file);
        entries.sort_by_key(|entry| {
            let was = entry.old.map(|object| old.file_order(object));
            (
                was.is_none(),
                was,
                entry.new.map(|object| new.file_order(object)),
            )
        });
        Changes::between(old, new, &entries)
    }
}

/// The subjects as pairs of two maps, by what each is in them.
fn pairs(
    maps: (&Index<'_>, &Index<'_>),
    subjects: &Subjects<'_>,
    of: impl Fn(usize) -> (Option<ObjectId>, Option<ObjectId>),
) -> Pairs {
    let mut pairs = Pairs::none(maps.0, maps.1);
    for at in 0..subjects.all.len() {
        match of(at) {
            (Some(ObjectId::Entity(a)), Some(ObjectId::Entity(b))) => pairs.entities.join(a, b),
            (Some(ObjectId::Group(a)), Some(ObjectId::Group(b))) => pairs.groups.join(a, b),
            (Some(ObjectId::Layer(a)), Some(ObjectId::Layer(b))) => pairs.layers.join(a, b),
            (Some(ObjectId::Brush(a)), Some(ObjectId::Brush(b))) => pairs.brushes.join(a, b),
            _ => {}
        }
    }
    pairs
}

/// Names the objects of a merge, and says what each finding means.
pub(super) struct Teller<'t> {
    subjects: &'t Subjects<'t>,
    maps: &'t Maps<'t>,
    did: [Did<'t>; 2],
    /// What `ours` and `theirs` hold unlike.
    unlike: BTreeSet<usize>,
}

impl<'t> Teller<'t> {
    pub(super) fn of(subjects: &'t Subjects<'t>, maps: &'t Maps<'t>) -> Self {
        let sizes = Sizes {
            old: maps.sizes,
            new: maps.sizes,
        };
        let did = Who::BOTH.map(|who| Did::of(subjects, who, &sizes));
        let [ours, theirs] = Who::BOTH.map(|who| subjects.side(who).file);
        let pairs = pairs((ours, theirs), subjects, |at| {
            let held = &subjects.all[at];
            (held.of(Who::Ours), held.of(Who::Theirs))
        });
        let unlike = report::diff(ours, theirs, &pairs, &sizes, false).into_iter();
        let unlike = unlike
            .filter(|entry| !matches!(entry.reports.as_slice(), [Change::Readdressed]))
            .filter_map(|entry| match (entry.old, entry.new) {
                (Some(old), _) => subjects.subject_in(Some(Who::Ours), old),
                (None, new) => subjects.subject_in(Some(Who::Theirs), new?),
            })
            .collect();
        Self {
            subjects,
            maps,
            did,
            unlike,
        }
    }

    pub(super) fn conflicts(&self, conflicts: &[Conflict]) -> Report {
        let each: Vec<BTreeSet<usize>> = conflicts
            .iter()
            .map(|conflict| self.concerned(conflict))
            .collect();
        let held: BTreeSet<usize> = each.iter().flatten().copied().collect();
        let told = conflicts.iter().zip(&each).map(|(conflict, held)| {
            let mut why: Vec<String> = Vec::new();
            for (subject, fault) in &conflict.faults {
                // Where nothing says what it became, nor is it told gone.
                if let Fault::Gone(who) = fault
                    && conflict.faults.contains(&(*subject, Fault::Mixed(*who)))
                {
                    continue;
                }
                let line = self.fault(*subject, fault);
                if !why.contains(&line) {
                    why.push(line);
                }
            }
            Stuck {
                why,
                did: self
                    .did
                    .each_ref()
                    .map(|did| did.changes(|at| held.contains(&at))),
            }
        });
        let conflicts = told.collect();
        let lacking = self.did[1].changes(|at| !held.contains(&at) && self.unlike.contains(&at));
        Report {
            conflicts,
            lacking,
            locked: Vec::new(),
            warnings: Vec::new(),
        }
    }

    /// What a conflict is about. A move of something whole reads as changes of
    /// what it holds.
    fn concerned(&self, conflict: &Conflict) -> BTreeSet<usize> {
        let mut held: BTreeSet<usize> = conflict.subjects.iter().copied().collect();
        let faults = conflict.faults.iter();
        let doubted = faults.filter(|(_, fault)| matches!(fault, Fault::Unsure(_)));
        let moved = conflict.subjects.iter().filter(|&&at| {
            let motions = Who::BOTH.map(|who| self.subjects.motion(who, at));
            let is_group = matches!(self.subjects.all[at].any(), ObjectId::Group(_));
            is_group && motions.iter().flatten().any(|motion| !motion.is_still())
        });
        let moved: BTreeSet<usize> = doubted.map(|&(at, _)| at).chain(moved.copied()).collect();
        for container in moved {
            for who in Who::BOTH {
                held.extend(self.subjects.all_in(who, container));
            }
            let all = 0..self.subjects.all.len();
            held.extend(all.filter(|&at| self.subjects.was_in(at, container)));
        }
        held
    }

    pub(super) fn merged(
        &self,
        settled: &[Conflict],
        after: &After<'_, '_>,
        locked: &[Locked],
        warnings: &Warnings,
    ) -> Report {
        let mut report = self.conflicts(settled);
        report.locked = locked.iter().map(|held| self.locked(after, held)).collect();
        if !locked.is_empty() {
            // A refusal over a lock writes nothing that was settled either.
            report.lacking = self.did[1].changes(|at| self.unlike.contains(&at));
        }
        report.warnings = [
            warnings
                .updated
                .iter()
                .map(|held| self.updated(after, held))
                .collect(),
            warnings
                .replaced
                .iter()
                .map(|held| self.replaced(after, held))
                .collect(),
            warnings
                .piles
                .iter()
                .map(|pile| self.pile(after, pile))
                .collect(),
            warnings
                .redirected
                .iter()
                .map(|held| self.redirected(after, held))
                .collect(),
            warnings
                .ridden
                .iter()
                .map(|held| self.ridden(after, held))
                .collect::<Vec<String>>(),
        ]
        .concat();
        report
    }

    /// The object as the first map that holds it names it.
    fn name(&self, subject: usize) -> String {
        let held = &self.subjects.all[subject];
        let base = held.base().map(|object| (self.subjects.base.index, object));
        let side = |who: Who| Some((self.subjects.side(who).file, held.of(who)?));
        let found = base
            .or_else(|| side(Who::Ours))
            .or_else(|| side(Who::Theirs));
        let (index, object) = found.expect("a map holds it");
        shell_word(index.descriptor(object)).into_owned()
    }

    /// The object as the result names it, else as [`Teller::name`] does.
    fn now(&self, after: &After<'_, '_>, subject: usize) -> String {
        match after.object(subject) {
            Some(object) => shell_word(after.index.descriptor(object)).into_owned(),
            None => self.name(subject),
        }
    }

    fn list(&self, after: &After<'_, '_>, subjects: &[usize]) -> String {
        let names = subjects.iter().map(|&subject| self.now(after, subject));
        let names: Vec<String> = names.collect();
        match names.split_last() {
            Some((last, [])) => last.clone(),
            Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
            None => "nothing".to_string(),
        }
    }

    fn fault(&self, subject: usize, fault: &Fault) -> String {
        let name = self.name(subject);
        let other = |who: &Who| who.other().word();
        let what = match fault {
            Fault::Key(key) => {
                let value = |who: Who| {
                    let held = self.subjects.in_file(who, subject);
                    match held.and_then(|entity| entity.property(key)) {
                        Some(value) => format!("`{value}`"),
                        None => "nothing".to_string(),
                    }
                };
                let (ours, theirs) = (value(Who::Ours), value(Who::Theirs));
                format!("both changed `{key}`: ours has {ours}, theirs {theirs}")
            }
            Fault::Body => "both changed its shape or textures".to_string(),
            Fault::Home => "each put it in another group, layer or brush entity".to_string(),
            Fault::Link => "each put it on another link".to_string(),
            Fault::Moved => "each moved it elsewhere".to_string(),
            Fault::Gone(who) => {
                // A brush that was pushed reads as another.
                let (gone, held) = match self.subjects.all[subject].is_container() {
                    true => ("removed it", "it or something in it"),
                    false => ("removed or reshaped it", "it"),
                };
                format!("{} {gone}, and {} changed {held}", who.word(), other(who))
            }
            Fault::Elsewhere(who) => format!(
                "{} moved it to another group, or took it out and has one like it there, and {} changed it",
                who.word(),
                other(who),
            ),
            Fault::Unsure(who) => format!(
                "{} moved it, or what it holds, and nothing says which, and {} changed something in it",
                who.word(),
                other(who),
            ),
            Fault::Mixed(who) => {
                let group = match self.subjects.all[subject].any() {
                    ObjectId::Group(_) => self.subjects.link(None, subject),
                    _ => None,
                };
                let copies = group.is_some_and(|link| self.subjects.is_shared(link));
                format!(
                    "nothing says which {} it became in {}, and {} changed one of them",
                    if copies {
                        "copy of its link"
                    } else {
                        "group of its name"
                    },
                    who.word(),
                    other(who),
                )
            }
            Fault::Nested => {
                "one side put it in the other group, and the other side that in it".to_string()
            }
            Fault::Copies => match self.subjects.link_name(subject) {
                Some(link) => format!("the copies of `link:{link}` would no longer match"),
                None => "the copies of its link would no longer match".to_string(),
            },
            Fault::Replaced => {
                "both took it out, and what was put in for it is not the same".to_string()
            }
            Fault::AddedTwice => "both added one of this name here, and not alike".to_string(),
            Fault::Edited { missing } if missing.is_empty() => {
                "it no longer holds what its name says, and both changed it".to_string()
            }
            Fault::Edited { missing } => {
                let folder = &self.maps.textures;
                let files: Vec<String> = missing
                    .iter()
                    .map(|texture| format!("{}", folder.join(format!("{texture}.png")).display()))
                    .collect();
                format!(
                    "it reads as edited by hand, and both changed it; that may be no edit, as {} \
                     is missing. Put the file back, and merge again",
                    files.join(", "),
                )
            }
            Fault::Value(who, value) => format!(
                "{} gave `{value}` a value, and the version that {} has holds nothing to take it",
                who.word(),
                other(who),
            ),
            Fault::Undone => {
                "the two branches have several versions in common, and what each side \
                              changed differs from one to another; one side may have put back \
                              what they had merged"
                    .to_string()
            }
            Fault::Emptied => "both took brushes out of it, and none is left".to_string(),
            Fault::Unwritable(reason) => reason.clone(),
        };
        format!("{name}: {what}")
    }

    fn locked(&self, after: &After<'_, '_>, locked: &Locked) -> String {
        let hits: Vec<String> = locked.hits.iter().map(ToString::to_string).collect();
        let name = self.now(after, locked.subject);
        let hits = hits.join(", ");
        match locked.by {
            Some(who) => format!(
                "{name}: {} changed it, and {} locked the space it is in, {hits}",
                who.other().word(),
                who.word(),
            ),
            None => format!("{name}: the merge carries it into {hits}"),
        }
    }

    fn updated(&self, after: &After<'_, '_>, updated: &Updated) -> String {
        format!(
            "{}: each side updated it to another version, and it has the one of {}; run \
             update-prefabs {} on the merged map",
            self.now(after, updated.group),
            updated.body.word(),
            shell_word(&updated.prefab),
        )
    }

    fn replaced(&self, after: &After<'_, '_>, replaced: &Replaced) -> String {
        let by = replaced.by.word();
        let removed = match replaced.stays {
            true => format!("it stays, and {by}, which removed it,"),
            false => format!("both sides removed it, and {by} alone"),
        };
        format!(
            "{}: {removed} added {}; where that is it, moved, look whether it should stay",
            self.now(after, replaced.gone),
            self.list(after, &replaced.added),
        )
    }

    fn pile(&self, after: &After<'_, '_>, pile: &Pile) -> String {
        let from = |subject: usize| {
            let by: Vec<&str> = Who::BOTH
                .into_iter()
                .filter(|&who| {
                    let held = &self.subjects.all[subject];
                    let adds = held.base().is_none() && held.of(who).is_some();
                    let around = self.subjects.around(who, subject);
                    adds || changed(self.subjects, who, subject) || !around.is_still()
                })
                .map(Who::word)
                .collect();
            let name = self.now(after, subject);
            match by.as_slice() {
                [] => name,
                by => format!("{name} (changed by {})", by.join(" and ")),
            }
        };
        format!(
            "{} and {} now stand in one place, and did on neither side",
            from(pile.0),
            from(pile.1),
        )
    }

    fn redirected(&self, after: &After<'_, '_>, held: &Redirected) -> String {
        let now = match held.as_close.as_slice() {
            [] => format!("reaches {}", self.list(after, &held.now)),
            several => format!(
                "finds {} equally close, {}, and reaches none of them",
                several.len(),
                self.list(after, several)
            ),
        };
        format!(
            "{}: {}={} now {now}; in {} it reached {}",
            self.now(after, held.from),
            held.key,
            shell_word(&held.token),
            held.own.word(),
            self.list(after, &held.was),
        )
    }

    fn ridden(&self, after: &After<'_, '_>, held: &Ridden) -> String {
        let mover = |mover: Option<usize>| mover.as_slice().to_vec();
        let (now, was) = (mover(held.now), mover(held.was));
        let light = self.now(after, held.light);
        let own = held.own.word();
        match (now.is_empty(), was.is_empty()) {
            (false, true) => format!(
                "{light}: now rides {}; in {own} it rode nothing",
                self.list(after, &now),
            ),
            (true, _) => format!(
                "{light}: now rides nothing; in {own} it rode {}",
                self.list(after, &was),
            ),
            (false, false) => format!(
                "{light}: now rides {}; in {own} it rode {}",
                self.list(after, &now),
                self.list(after, &was),
            ),
        }
    }
}
