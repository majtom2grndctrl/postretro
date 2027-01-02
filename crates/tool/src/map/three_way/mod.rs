//! Merging three maps: what two sides each made of a base. It knows no file
//! and no git.
//!
//! See: context/lib/build_pipeline.md §Merge

mod after;
mod carry;
mod common;
mod contents;
mod copies;
mod instance;
mod keys;
mod locks;
mod motion;
mod moved;
mod pair;
mod piles;
mod plan;
mod reaches;
mod realize;
mod regrouped;
mod replaced;
mod report;
mod side;
mod strangers;
mod subject;
#[cfg(test)]
pub(crate) mod tests;
mod things;

pub(crate) use instance::Updated;
pub(crate) use locks::Locked;
pub(crate) use piles::Pile;
pub(crate) use plan::Conflict;
#[cfg(test)]
pub(crate) use plan::Fault;
pub(crate) use reaches::{Redirected, Ridden};
pub(crate) use replaced::Replaced;
pub(crate) use report::{Changes, Report, Stuck};
pub(crate) use subject::Who;

use after::After;
use carry::Carrier;
use common::Decided;
use contents::Contents;
use instance::Library;
use plan::Plan;
use realize::{Realized, Unwritable};
use report::Teller;
use subject::{Read, Side, Subjects};

use std::collections::HashSet;
use std::path::Path;

use crate::map::document::Document;
use crate::map::fgd::Definitions;
use crate::map::index::Index;
use crate::map::query::diff::textures::TextureSizes;
use crate::map::view::ObjectId;

/// The three maps, and what reading them takes beside.
pub(crate) struct Maps<'m> {
    /// `None` for a map both sides added.
    pub(crate) base: Option<&'m Document>,
    /// The other common versions, where the branches have several.
    pub(crate) others: &'m [Option<&'m Document>],
    pub(crate) ours: &'m Document,
    pub(crate) theirs: &'m Document,
    pub(crate) definitions: &'m Definitions,
    pub(crate) sizes: &'m TextureSizes,
    /// The folder those come from.
    pub(crate) textures: &'m Path,
    /// A prefab as it is saved, by its name.
    pub(crate) prefab: &'m dyn Fn(&str) -> Option<Document>,
}

/// What a merge came to.
pub(crate) enum Outcome {
    Merged(Box<Merged>),
    /// What stands in the way, and nothing is written.
    #[cfg_attr(not(test), expect(dead_code, reason = "the report says them"))]
    Conflicts(Vec<Conflict>, Report),
}

pub(crate) struct Merged {
    realized: Realized,
    /// What `prefer` settled.
    #[cfg_attr(not(test), expect(dead_code, reason = "the report says it"))]
    pub(crate) settled: Vec<Conflict>,
    /// What it changes in a region a side locked, which only `--force-lock`
    /// writes.
    pub(crate) locked: Vec<Locked>,
    #[cfg_attr(not(test), expect(dead_code, reason = "the report says them"))]
    pub(crate) warnings: Warnings,
    pub(crate) report: Report,
}

/// What a merge writes that its reader should look at.
#[derive(Debug, Default)]
pub(crate) struct Warnings {
    /// Instances both sides updated, each to another version.
    pub(crate) updated: Vec<Updated>,
    pub(crate) replaced: Vec<Replaced>,
    pub(crate) piles: Vec<Pile>,
    pub(crate) redirected: Vec<Redirected>,
    pub(crate) ridden: Vec<Ridden>,
}

impl Merged {
    pub(crate) fn document(&self) -> &Document {
        &self.realized.finished.doc
    }

    /// The object `subject` is in `index`, which reads [`Merged::document`].
    #[cfg(test)]
    pub(crate) fn object(&self, index: &Index<'_>, subject: usize) -> Option<ObjectId> {
        let node = self.realized.nodes[subject]?;
        let mut held = index.view.whole_objects();
        held.find(|&object| index.view.node_of(object) == Some(node))
    }

    pub(crate) fn text(&self) -> &str {
        &self.realized.finished.text
    }
}

/// Merge `maps`, each conflict settled by taking `prefer`'s side of it.
/// `words` tell the ids this merge mints from another's. `Err` is a fault of
/// the merge itself.
pub(crate) fn merge(maps: &Maps<'_>, prefer: Option<Who>, words: &str) -> Result<Outcome, String> {
    let files = [maps.ours, maps.theirs].map(Index::build);
    let carrier = Carrier {
        definitions: maps.definitions,
        sizes: maps.sizes,
    };
    let library = Library::of(maps);
    let others: Vec<Decided> = maps
        .others
        .iter()
        .map(|&base| {
            over(base, &files, &carrier, |subjects| {
                Decided::of(subjects, &library)
            })
        })
        .collect();
    over(maps.base, &files, &carrier, |subjects| {
        let mut plan = Plan::of(subjects, &library, &others);
        plan.join_others(subjects, &others);
        settled(maps, subjects, plan, prefer, words)
    })
}

/// What `judge` makes of the two sides as changes of `base`.
fn over<T>(
    base: Option<&Document>,
    files: &[Index<'_>; 2],
    carrier: &Carrier<'_>,
    judge: impl FnOnce(&Subjects<'_>) -> T,
) -> T {
    let is_known = base.is_some();
    let empty = Document::empty();
    let base = Index::build(base.unwrap_or(&empty));
    let held = Contents::of(&base);
    let frame =
        |at: usize, new: &HashSet<ObjectId>| side::frame(&base, &files[at], &held, carrier, new);
    let mut framed = [0, 1].map(|at| frame(at, &HashSet::new()));
    for at in [0, 1] {
        let read = |at: usize| (&files[at], &framed[at]);
        let new = strangers::added_by_both(&base, read(at), read(1 - at));
        if !new.is_empty() {
            framed[at] = frame(at, &new);
        }
    }
    side::write_alike(&base, &mut framed, files, carrier);
    let indexes = [&framed[0], &framed[1]].map(|framed| Index::build(&framed.document));
    let contents = [&indexes[0], &indexes[1]].map(Contents::of);
    let sides = [0, 1].map(|at| Side {
        file: &files[at],
        read: Read {
            index: &indexes[at],
            held: &contents[at],
        },
        framed: &framed[at],
    });
    let base = Read {
        index: &base,
        held: &held,
    };
    judge(&Subjects::of(base, sides, is_known))
}

/// The map `plan` leads to, once each conflict is settled.
fn settled(
    maps: &Maps<'_>,
    subjects: &Subjects<'_>,
    mut plan: Plan,
    prefer: Option<Who>,
    words: &str,
) -> Result<Outcome, String> {
    let library = Library::of(maps);
    let carrier = Carrier {
        definitions: maps.definitions,
        sizes: maps.sizes,
    };
    loop {
        plan.settle(subjects, prefer);
        let conflicts = plan.conflicts.all();
        if prefer.is_none() && !conflicts.is_empty() {
            let report = Teller::of(subjects, maps).conflicts(&conflicts);
            return Ok(Outcome::Conflicts(conflicts, report));
        }
        match realize::realize(subjects, &plan, &carrier, words)? {
            Ok(realized) => {
                let index = Index::build(&realized.finished.doc);
                let after = After::of(subjects, &index, &realized.nodes, &plan);
                let unlike = copies::unlike(&after, &plan, &library);
                if plan.join_copies(subjects, &unlike) {
                    continue;
                }
                let locked = locks::find(&after);
                let redirected = reaches::references(&after, maps.definitions);
                let warnings = Warnings {
                    updated: plan.updated(),
                    replaced: replaced::told(subjects, &plan, &conflicts),
                    piles: piles::find(&after),
                    ridden: reaches::rides(&after, &redirected),
                    redirected,
                };
                let teller = Teller::of(subjects, maps);
                let report = teller.merged(&conflicts, &after, &locked, &warnings);
                return Ok(Outcome::Merged(Box::new(Merged {
                    realized,
                    settled: conflicts,
                    locked,
                    warnings,
                    report,
                })));
            }
            Err(unwritable) => {
                let mut new = false;
                let mut reasons = Vec::new();
                for Unwritable { subject, reason } in unwritable {
                    new |= plan.join_unwritable(subjects, subject, &reason);
                    reasons.push(reason);
                }
                if !new {
                    return Err(reasons.join("; "));
                }
            }
        }
    }
}
