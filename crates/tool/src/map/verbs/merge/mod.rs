//! `merge`: join two versions of a map by what they hold, over the merge git
//! stopped in the map's repository, or over three files.
//!
//! See: context/lib/build_pipeline.md §Merge

mod said;
#[cfg(test)]
mod tests;
mod versions;
mod write;

use said::{Conflicted, Written};
use versions::{Read, Versions};
use write::Target;

use super::args::Args;
use super::edit::Seams;
use super::refusal::{Refusal, usage};
use crate::map::document::Document;
use crate::map::edit::report;
use crate::map::fgd::Definitions;
use crate::map::index::Index;
use crate::map::output::{Failure, Output};
use crate::map::prefab::Library;
use crate::map::query::diff;
use crate::map::query::diff::report::{Entry, Sizes};
use crate::map::query::diff::textures::{TextureSizes, textures_folder};
use crate::map::three_way::{self, Maps, Outcome, Report, Who};
use crate::project::Project;

pub(super) const SWITCHES: &[&str] = &["--force-lock"];
pub(super) const VALUED: &[&str] = &["--prefer", "-o"];

pub(super) fn merge(args: &Args, seams: &Seams<'_>) -> Result<Output, Refusal> {
    let prefer = match args.value("--prefer") {
        None => None,
        Some(side) => {
            let side = Who::BOTH.into_iter().find(|who| who.word() == side);
            Some(side.ok_or_else(|| usage("merge: --prefer takes ours or theirs"))?)
        }
    };
    let (target, versions) = match (args.positionals.as_slice(), args.value("-o")) {
        ([base, ours, theirs], Some(out)) => {
            (Target::of(out)?, Versions::of_files([base, ours, theirs])?)
        }
        // Opened before git is asked, as the versions are.
        ([map], None) => (Target::of(map)?, Versions::of_stop(map)?),
        (files, out) => {
            return Err(usage(format!(
                "merge takes a map git stopped over, or three files and where to write: merge \
                 <base> <ours> <theirs> -o <out>{}",
                if files.len() == 3 && out.is_none() {
                    "; -o is missing"
                } else {
                    ""
                },
            )));
        }
    };
    let read = versions.read(&target.name)?;
    let run = Run {
        args,
        seams,
        target: &target,
        versions: &versions,
        read: &read,
    };
    run.merged(prefer)
}

/// One merge, its maps read.
struct Run<'r> {
    args: &'r Args,
    seams: &'r Seams<'r>,
    target: &'r Target,
    versions: &'r Versions,
    read: &'r Read,
}

/// What the merge writes, and how it differs from `ours`.
struct Joined<'r> {
    document: &'r Document,
    entries: Vec<Entry>,
    /// What to say of it, where the sides were merged object by object.
    report: Option<&'r Report>,
}

impl Run<'_> {
    fn merged(&self, prefer: Option<Who>) -> Result<Output, Refusal> {
        let Read {
            bases,
            ours,
            theirs,
        } = self.read;
        let map = self.target.path();
        let sizes = TextureSizes::for_map(map);
        let sizes = Sizes {
            old: &sizes,
            new: &sizes,
        };
        let index = Index::build(ours);
        // Git's own rule where one side alone changed: the other as it
        // stands, its ids included.
        let as_it_stands = match bases.as_slice() {
            _ if ours.print() == theirs.print() => Some(ours),
            [Some(base)] if base.print() == ours.print() => Some(theirs),
            [Some(base)] if base.print() == theirs.print() => Some(ours),
            _ => None,
        };
        if let Some(document) = as_it_stands {
            return self.write(
                &index,
                &Joined {
                    document,
                    entries: diff::diff(&index, &Index::build(document), &sizes),
                    report: None,
                },
            );
        }
        let project = Project::above(map).map_err(|message| self.refused(message))?;
        let library = Library::of_map(map);
        let others: Vec<Option<&Document>> = bases[1..].iter().map(Option::as_ref).collect();
        let maps = Maps {
            base: bases[0].as_ref(),
            others: &others,
            ours,
            theirs,
            definitions: &Definitions::of(project.as_ref()),
            sizes: sizes.old,
            textures: &textures_folder(map),
            prefab: &|name| library.read(name, ours.newline).ok(),
        };
        let words = format!("merge {}", theirs.print());
        let outcome = three_way::merge(&maps, prefer, &words).map_err(|message| {
            self.refused(format!(
                "{message}; nothing written. This is a fault in merge"
            ))
        })?;
        let merged = match outcome {
            Outcome::Merged(merged) => merged,
            Outcome::Conflicts(_, report) => return Ok(self.conflicted(&report, prefer)),
        };
        if !merged.locked.is_empty() && !self.args.switch("--force-lock") {
            return Ok(self.conflicted(&merged.report, prefer));
        }
        let document = merged.document();
        self.write(
            &index,
            &Joined {
                document,
                entries: report::entries(&index, &Index::build(document), &sizes),
                report: Some(&merged.report),
            },
        )
    }

    fn refused(&self, message: String) -> Refusal {
        Refusal::failure(Some(self.target.name.clone()), Failure::Refused(message))
    }

    fn conflicted(&self, report: &Report, prefer: Option<Who>) -> Output {
        let conflicted = Conflicted {
            file: &self.target.name,
            versions: self.versions,
            report,
            prefer,
            lost: &self.target.lost(self.seams, self.read),
        };
        conflicted.output(self.args.json)
    }

    fn write(&self, ours: &Index<'_>, result: &Joined<'_>) -> Result<Output, Refusal> {
        let lost = self.target.lost(self.seams, self.read);
        let wrote = self
            .target
            .write(self.seams, result.document, self.read)
            .map_err(|message| self.refused(message))?;
        let written = Written {
            file: &self.target.name,
            versions: self.versions,
            ours,
            result: &Index::build(result.document),
            entries: &result.entries,
            report: result.report,
            since: self.versions.since_stop(self.target.path(), self.read),
            lost: &lost,
            wrote: &wrote,
        };
        Ok(written.output(self.args.json))
    }
}
