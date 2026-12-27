//! `update-prefabs <prefab>|--all <path>…`: every instance of a prefab, in
//! every map the paths reach, brought to what the prefab holds now. A link
//! that cannot be is left whole and reported with the way out; the rest are
//! written. Each map is planned before any is written (`save::batch`).
//!
//! See: context/lib/build_pipeline.md §Checks and prefabs

mod attempt;
mod report;
mod told;
mod units;

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use super::super::chain::{How, read};
use super::super::many::Error;
use super::super::session::Notes;
use super::super::{Opening, Seams, open};
use super::taken;
use crate::map::edit::{Finished, proved};
use crate::map::editor;
use crate::map::fgd::did_you_mean;
use crate::map::index::Index;
use crate::map::index::descriptor::shell_word;
use crate::map::output::Output;
use crate::map::prefab::{
    Across, Here, InstanceName, Library, Source, State, prefab_of_file, refused,
};
use crate::map::save::Opened;
use crate::map::save::batch::Batch;
use crate::map::select::suggest::close_matches;
use crate::map::verbs::args::Args;
use crate::map::verbs::refusal::{Refusal, usage};
use crate::map::verbs::walk::maps_named;
use crate::map::view::ObjectId;
use attempt::{Did, Job, write};
use report::{Done, FileReport, Row, Run, maps};
use units::{Unit, units};

/// One map and what the run makes of it.
struct Planned {
    opened: Opened,
    first: Opening,
    /// The map as written; `None` where nothing in it is.
    last: Option<Opening>,
    units: Vec<Unit>,
    /// By unit; `None` for one no write was tried on.
    did: Vec<Option<Did>>,
    notes: Notes,
}

pub(in crate::map::verbs::edit) fn update_prefabs(
    args: &Args,
    seams: &Seams<'_>,
) -> Result<Output, Refusal> {
    let (prefab, paths) = asked(args)?;
    let how = How::of(args);
    let overwrite = args.switch("--overwrite");
    let mut run = Run {
        prefab: prefab.map(str::to_string),
        overwrite,
        dry_run: how.dry_run,
        json: how.json,
        files: Vec::new(),
        warnings: Vec::new(),
    };
    let mut planned = Vec::new();
    let mut names = BTreeSet::new();
    for map in maps_named(paths)? {
        let (opened, first) = match open(&map) {
            Ok(read) => read,
            Err(refusal) => {
                let error = Error::unopened(&map, &refusal.failure);
                return Ok(run.output(Some(&error), false));
            }
        };
        names.extend(Library::of_map(Path::new(&map)).names());
        planned.push(plan(opened, first, prefab, overwrite, args, &mut names));
    }
    if let Some(prefab) = prefab.filter(|&prefab| !names.contains(prefab)) {
        let close = close_matches(prefab, names.iter().map(String::as_str));
        let close = did_you_mean(&close).map(|close| format!("; {close}?"));
        let message = format!(
            "no prefab file and no instance is named `{prefab}` in {} read{}; nothing written",
            maps(planned.len()),
            close.unwrap_or_default()
        );
        return Ok(run.output(Some(&Error::refused(message, &[])), false));
    }

    let mut scripts = BTreeSet::new();
    let mut batch = Batch::new(seams.cache.clone());
    let mut problems: Vec<(String, String)> = Vec::new();
    let mut across = Across::new(paths);
    for planned in &planned {
        planned.join(&mut across);
    }
    for planned in planned {
        let name = planned.first.input.typed.clone();
        let mut report = planned.report(&run, &across);
        match planned.script_warnings() {
            // A script two maps read warns once.
            Ok(warnings) => report
                .warnings
                .extend(warnings.into_iter().filter(|w| scripts.insert(w.clone()))),
            Err(problem) => problems.push((name.clone(), problem)),
        }
        let finished = match planned.last.map(finished).transpose() {
            Ok(finished) => finished,
            Err(problem) => {
                problems.push((name.clone(), problem));
                None
            }
        };
        batch.add(name, planned.opened, document(planned.first), finished);
        report.changed = batch.files().last().is_some_and(|file| file.changes());
        run.files.push(report);
    }
    let unsaved = batch.check().into_iter();
    problems.extend(unsaved.map(|unsaved| (run.files[unsaved.file].name.clone(), unsaved.message)));
    if !problems.is_empty() {
        return Ok(run.output(Some(&every_map(&problems)), false));
    }
    if run.dry_run {
        return Ok(run.output(None, false));
    }
    let saved = match batch.save() {
        Ok(saved) => saved,
        Err(unsaved) => {
            let named = |at: usize| run.files[at].name.clone();
            let unsaved = unsaved.into_iter();
            let problems: Vec<_> = unsaved
                .map(|held| (named(held.file), held.message))
                .collect();
            return Ok(run.output(Some(&every_map(&problems)), false));
        }
    };
    for &at in &saved.written {
        run.files[at].written = true;
    }
    if !saved.written.is_empty()
        && let Some(notice) = editor::write_notice(seams.detector.detect())
    {
        run.warnings.push(notice);
    }
    let error = saved.failed.map(|failed| {
        let name = &run.files[failed.file].name;
        Error::partway(name, &failed, &run.written(), run.changed())
    });
    Ok(run.output(error.as_ref(), error.is_some()))
}

/// The prefab named, `None` for all, and the paths.
fn asked(args: &Args) -> Result<(Option<&str>, &[String]), Refusal> {
    if args.value("--resolve").is_some() {
        return Err(usage(
            "update-prefabs takes no --resolve: it edits many maps and a note lives in one; \
             resolve the note with an edit on its map",
        ));
    }
    let words = args.positionals.as_slice();
    let needs = "update-prefabs needs a prefab's name, or --all, and one or more maps or \
                 directories";
    if args.all {
        return match words {
            [] => Err(usage(needs)),
            paths => Ok((None, paths)),
        };
    }
    match words {
        [first, ..] if first.contains(['/', '\\']) || first.ends_with(".map") => {
            Err(usage(format!("{needs}; `{first}` is a path")))
        }
        [prefab, paths @ ..] if !paths.is_empty() => Ok((Some(prefab), paths)),
        _ => Err(usage(needs)),
    }
}

/// Whether the first of `words`, as a shell takes them, is a map's file.
fn names_a_map(words: &str) -> bool {
    let first = match words.strip_prefix('\'') {
        Some(quoted) => quoted.split('\'').next(),
        None => words.split([' ', '`']).next(),
    };
    first.is_some_and(|word| word.ends_with(".map"))
}

/// `reason` as a run over many maps gives it: an edit of one map leaves the map
/// out of the commands it names.
fn in_map(reason: &str, file: &str) -> String {
    let map = shell_word(file);
    let verbs = ["`unlink ", "`set ", "`unset "].into_iter();
    verbs.fold(reason.to_string(), |reason, verb| {
        let mut parts = reason.split(verb);
        let mut named = parts.next().unwrap_or_default().to_string();
        for part in parts {
            named.push_str(verb);
            if !names_a_map(part) {
                named.push_str(&map);
                named.push(' ');
            }
            named.push_str(part);
        }
        named
    })
}

fn every_map(problems: &[(String, String)]) -> Error {
    let problems = problems.iter();
    let problems: Vec<(&str, &str)> = problems
        .map(|(name, problem)| (name.as_str(), problem.as_str()))
        .collect();
    Error::every_map(&problems)
}

fn finished(last: Opening) -> Result<Finished, String> {
    let doc = document(last);
    let text = proved(&doc)?;
    Ok(Finished { doc, text })
}

fn document(opening: Opening) -> crate::map::document::Document {
    let mut maps = opening.input.maps.into_iter();
    maps.next().expect("an opening holds its map").document
}

/// Write what can be written of the instances of `prefab`, or of all, in the
/// map `first`. Every prefab an instance names joins `names`.
fn plan(
    opened: Opened,
    first: Opening,
    prefab: Option<&str>,
    overwrite: bool,
    args: &Args,
    names: &mut BTreeSet<String>,
) -> Planned {
    let read = read(&first);
    let file = Path::new(&first.input.typed);
    for group in &read.index.view.groups {
        names.extend(InstanceName::read(&group.name).map(|name| name.prefab));
    }
    let mut units = units(&first, &read);
    units.retain(|unit| prefab.is_none_or(|prefab| unit.link.prefab == prefab));

    let library = Library::of_map(file);
    let in_prefab = prefab_of_file(file).is_some();
    let mut sources: BTreeMap<&str, Source> = BTreeMap::new();
    for unit in units.iter().filter(|unit| unit.link.present.is_ok()) {
        let name = unit.link.prefab.as_str();
        if !in_prefab && !sources.contains_key(name) {
            let map = first.document();
            let source = Source::read(&library, name, map, file, &first.definitions);
            sources.extend(source.ok().map(|source| (name, source)));
        }
    }
    let jobs = units.iter().enumerate().filter_map(|(at, unit)| {
        let job = Job {
            unit,
            act: unit.act(overwrite)?,
            source: sources.get(unit.link.prefab.as_str())?,
        };
        unit.apart.is_none().then_some((at, job))
    });
    let (at, jobs): (Vec<usize>, Vec<Job<'_>>) = jobs.unzip();
    let written = write(&first, &jobs, args);
    let mut did: Vec<Option<Did>> = units.iter().map(|_| None).collect();
    let mut wrote = false;
    for (at, done) in at.into_iter().zip(written.did) {
        wrote |= matches!(done, Did::Renamed | Did::Rebuilt(_));
        did[at] = Some(done);
    }
    drop(read);
    Planned {
        last: written.last.filter(|_| wrote),
        opened,
        units,
        did,
        notes: written.notes,
        first,
    }
}

impl Planned {
    /// Tell `across` of the instances of the map, as read.
    fn join(&self, across: &mut Across) {
        let file = self.first.input.typed.as_str();
        if prefab_of_file(Path::new(file)).is_some() {
            return;
        }
        let here = Here {
            index: &Index::build(self.first.document()),
            file,
            library: &Library::of_map(Path::new(file)),
            definitions: &self.first.definitions,
        };
        for unit in &self.units {
            across.add(&unit.link, &here);
        }
    }

    /// Every instance the run looked at. Its commands run on the map as the
    /// run leaves it: the one read, under `--dry-run`.
    fn report(&self, run: &Run, across: &Across) -> FileReport {
        let last = self.last.as_ref().filter(|_| !run.dry_run);
        let index = Index::build(last.unwrap_or(&self.first).document());
        let was = Index::build(self.first.document());
        let file = self.first.input.typed.as_str();
        let library = Library::of_map(Path::new(file));
        let in_prefab = prefab_of_file(Path::new(file)).map(|_| refused(&index, file));
        let here = Here {
            index: &index,
            file,
            library: &library,
            definitions: &self.first.definitions,
        };
        let units = self.units.iter().zip(&self.did);
        let instances = units.map(|(unit, did)| {
            let copies = unit.nodes.iter().zip(&unit.link.copies);
            let copies = copies.map(|(&node, copy)| match index.view.object_at(node) {
                Some(object) => index.descriptor(object).to_string(),
                None => was.descriptor(ObjectId::Group(copy.group)).to_string(),
            });
            let mut row = Row {
                copies: copies.collect(),
                prefab: unit.link.prefab.clone(),
                state: unit.link.state.name(),
                done: Done::Left,
                reasons: Vec::new(),
                notes: Vec::new(),
            };
            match did {
                Some(Did::Nothing) => row.done = Done::Nothing,
                Some(Did::Renamed) => row.done = Done::Renamed,
                Some(Did::Gone) => row.done = Done::Gone,
                Some(Did::Rebuilt(told)) => {
                    row.done = Done::Rebuilt;
                    row.notes = told.notes(&index, file);
                }
                Some(Did::Left(reasons)) => {
                    let reasons = reasons.iter();
                    row.reasons = reasons.map(|reason| in_map(reason, file)).collect();
                }
                None => row.reasons = unit.left(&here, across, in_prefab.as_deref()),
            }
            row
        });
        FileReport {
            name: file.to_string(),
            instances: instances.collect(),
            notes: self.notes.notes.clone(),
            warnings: self.notes.warnings.clone(),
            changed: false,
            written: false,
        }
    }

    fn script_warnings(&self) -> Result<Vec<String>, String> {
        let told = self.did.iter().flatten().filter_map(|did| match did {
            Did::Rebuilt(told) => Some(&told.names),
            _ => None,
        });
        let taken: BTreeSet<_> = told.flatten().cloned().collect();
        let index = Index::build(self.first.document());
        let file = Path::new(&self.first.input.typed);
        taken::told(&index, file, &taken)
    }
}

impl Unit {
    /// Why no write was tried on the unit. `here` is the map as reported.
    fn left(
        &self,
        here: &Here<'_>,
        across: &Across,
        in_prefab: Option<&[crate::map::prefab::Refused]>,
    ) -> Vec<String> {
        let mut link = self.link.clone();
        for (copy, &node) in link.copies.iter_mut().zip(&self.nodes) {
            if let Some(ObjectId::Group(group)) = here.index.view.object_at(node) {
                copy.group = group;
            }
        }
        if let Some(refused) = in_prefab {
            let own = |copy: &crate::map::prefab::Copy| ObjectId::Group(copy.group);
            let of = link.copies.iter().map(own);
            let of: Vec<ObjectId> = of.collect();
            let held = refused.iter();
            let held = held.filter(|held| held.objects.iter().any(|object| of.contains(object)));
            return held.map(|held| held.message.clone()).collect();
        }
        // What parts the rooms comes first: nothing else is written before it.
        // An outdated link then wants no more than the run that left it.
        let apart = self.apart.iter().map(|reason| in_map(reason, here.file));
        let says = match (&self.apart, link.state) {
            (Some(_), State::Outdated) => None,
            _ => link.says(here, Some(across)),
        };
        apart.chain(says).collect()
    }
}
