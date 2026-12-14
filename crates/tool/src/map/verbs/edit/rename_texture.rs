//! `rename-texture <old> <new> <path>…`: the one edit over many maps. Every
//! face named `<old>`, case aside as TrenchBroom and the compiler read
//! names, takes `<new>` as typed, in every map the paths reach. Only the
//! name changes; each face line keeps its other bytes. A face in a linked
//! instance renames in place, in every instance, with no proof: nothing is
//! carried. Every map is planned first, a refusal in any writes nothing
//! anywhere, then each map saves on its own (`save::batch`).
//!
//! See: context/lib/build_pipeline.md §Edit verbs

mod report;

use std::collections::{BTreeSet, HashSet};
use std::fs;
use std::path::Path;

use super::exact_args::{texture_warning, unwritable_texture};
use super::faces::HeldFace;
use super::retexture::{Retextured, faces_text};
use super::{Opening, Seams, Session, open};
use crate::map::edit::Finished;
use crate::map::editor;
use crate::map::fgd::did_you_mean;
use crate::map::lost_write::Loss;
use crate::map::output::{Failure, Output};
use crate::map::query::diff::textures::{TextureSizes, textures_folder};
use crate::map::save::batch::Batch;
use crate::map::select::suggest::close_matches;
use crate::map::verbs::args::Args;
use crate::map::verbs::walk::maps_under;
use crate::map::verbs::{Refusal, usage};
use crate::map::view::ObjectId;

use report::{FileReport, Outcome, Run};

pub(super) fn rename_texture(args: &Args, seams: &Seams<'_>) -> Result<Output, Refusal> {
    let [old, new, paths @ ..] = args.positionals.as_slice() else {
        return Err(missing());
    };
    if paths.is_empty() {
        return Err(missing());
    }
    if old == new {
        return Err(usage(format!(
            "rename-texture: the old and new names are both `{old}`; a new name that differs \
             only in case renames"
        )));
    }
    if args.value("--resolve").is_some() {
        return Err(usage(
            "rename-texture takes no --resolve: it edits many maps and a note lives in one; \
             resolve the note with an edit on its map",
        ));
    }
    if let Some(reason) = unwritable_texture(new) {
        return Err(Refusal::failure(
            None,
            Failure::Refused(format!("{reason}; nothing written")),
        ));
    }
    let maps = maps_named(paths)?;
    if maps.is_empty() {
        return Err(Refusal::failure(
            None,
            Failure::Refused(format!(
                "no .map file under {}; nothing written",
                paths.join(", ")
            )),
        ));
    }

    let old_key = old.to_lowercase();
    let mut batch = Batch::new(seams.cache.clone());
    let mut files = Vec::with_capacity(maps.len());
    let mut held_names = BTreeSet::new();
    for map in maps {
        let opening = match open(&map) {
            Ok(opening) => opening,
            Err(refusal) => return Ok(stopped(refusal, &batch, args.json)),
        };
        let (mut report, finished) = plan(&opening, &old_key, new, args, &mut held_names);
        let Opening { opened, input, .. } = opening;
        let read = input
            .maps
            .into_iter()
            .next()
            .expect("an opening holds its map")
            .document;
        batch.add(map, opened, read, finished);
        let added = batch.files().last().expect("the map just added");
        report.warnings = added.loss.as_ref().map(Loss::messages).unwrap_or_default();
        files.push(report);
    }

    let mut run = Run {
        old: old.clone(),
        new: new.clone(),
        dry_run: args.switch("--dry-run"),
        json: args.json,
        files,
        warnings: Vec::new(),
    };
    if run.files.iter().all(|file| file.matched() == 0) {
        let close = close_matches(&old_key, held_names.iter().map(String::as_str));
        return Ok(run.output(&Outcome::Unmatched(did_you_mean(&close))));
    }

    let mut problems: Vec<(usize, String)> = run
        .files
        .iter()
        .enumerate()
        .flat_map(|(at, file)| {
            file.problems
                .iter()
                .map(move |problem| (at, problem.clone()))
        })
        .collect();
    if !problems.is_empty() {
        // Under --dry-run nothing would be written, so no save test applies.
        if !run.dry_run {
            let unsaved = batch.check();
            problems.extend(
                unsaved
                    .into_iter()
                    .map(|unsaved| (unsaved.file, unsaved.message)),
            );
            problems.sort_by_key(|(at, _)| *at);
        }
        return Ok(run.output(&Outcome::Refused(problems)));
    }
    // Attached only once the run goes on: a refused run writes no name.
    let unfound = unfound_once_per_root(&run, &batch);
    if run.dry_run {
        run.warn(unfound);
        return Ok(run.output(&Outcome::Done));
    }
    let saved = match batch.save() {
        Ok(saved) => saved,
        Err(unsaved) => {
            let problems = unsaved
                .into_iter()
                .map(|unsaved| (unsaved.file, unsaved.message))
                .collect();
            return Ok(run.output(&Outcome::Refused(problems)));
        }
    };
    run.warn(unfound);
    for &at in &saved.written {
        run.files[at].written = true;
    }
    if !saved.written.is_empty()
        && let Some(notice) = editor::write_notice(seams.detector.detect())
    {
        run.warnings.push(notice);
    }
    Ok(run.output(&match saved.failed {
        Some(failed) => Outcome::Failed(failed),
        None => Outcome::Done,
    }))
}

fn missing() -> Refusal {
    usage("rename-texture needs an old name, a new name, and one or more maps or directories")
}

/// Every map the paths reach, in the order typed, each directory walked as
/// the read verbs walk one. A map reached twice, through a folder and a
/// link to it, or two folders, is listed once, under the first path that
/// reached it.
fn maps_named(paths: &[String]) -> Result<Vec<String>, Refusal> {
    let mut seen = HashSet::new();
    let mut maps = Vec::new();
    for typed in paths {
        let path = Path::new(typed);
        let reached = if path.is_dir() {
            // The walk's message names the folder.
            maps_under(path).map_err(|message| Refusal::failure(None, Failure::Input(message)))?
        } else {
            vec![path.to_path_buf()]
        };
        for map in reached {
            // A path that does not resolve is kept: opening it says why.
            let real = fs::canonicalize(&map).unwrap_or_else(|_| map.clone());
            if seen.insert(real) {
                maps.push(map.display().to_string());
            }
        }
    }
    Ok(maps)
}

/// Rename every face of one map named `old` (lowercased) to `new`, testing
/// each changed face's brush against the locks. Collects the lowercased
/// names the map holds, for close matches when no map holds `old`. The
/// finished transaction is `None` when nothing changes or the map refuses.
fn plan(
    opening: &Opening,
    old: &str,
    new: &str,
    args: &Args,
    held_names: &mut BTreeSet<String>,
) -> (FileReport, Option<Finished>) {
    let mut session = Session::new(opening, args);
    let mut renamed = Retextured::new(new);
    let mut held = 0;
    for face in 0..session.index.view.faces.len() {
        let texture = session.index.face_texture(face);
        let name = texture.to_lowercase();
        if name != old {
            held_names.insert(name);
            continue;
        }
        if texture == new {
            held += 1;
            continue;
        }
        let face = HeldFace::at(&session.index, face);
        session.lock(ObjectId::Brush(face.brush));
        match session.run.retexture_face(face.node, face.line, new) {
            Ok(was) => renamed.count(was),
            Err(reason) => {
                let problem = format!("{}: {reason}", session.describe(ObjectId::Face(face.face)));
                session.problems.push(problem);
            }
        }
    }
    let Session {
        run,
        mut notes,
        mut problems,
        ..
    } = session;
    let finished = if renamed.faces() == 0 || !problems.is_empty() {
        None
    } else {
        run.finish().map_err(|message| problems.push(message)).ok()
    };
    if held > 0 {
        notes.notes.push(format!(
            "{} already {} `{new}`; left as {}",
            faces_text(held),
            if held == 1 { "holds" } else { "hold" },
            if held == 1 { "it is" } else { "they are" },
        ));
    }
    let report = FileReport {
        name: opening.input.typed.clone(),
        renamed,
        held,
        notes: notes.notes,
        warnings: Vec::new(),
        problems,
        written: false,
    };
    (report, finished)
}

/// A `<new>` TrenchBroom does not find warns once per textures folder, not
/// once per map: under the first map the run changes that reads that
/// folder, by the map's position. Maps that share a content root share the
/// folder, so a run over one mod's `maps/` warns once.
fn unfound_once_per_root(run: &Run, batch: &Batch) -> Vec<(usize, String)> {
    let mut folders = HashSet::new();
    let mut warnings = Vec::new();
    for (at, (report, file)) in run.files.iter().zip(batch.files()).enumerate() {
        if !file.changes() {
            continue;
        }
        let folder = textures_folder(Path::new(&report.name));
        if !folders.insert(folder.clone()) {
            continue;
        }
        if let Some(warning) = texture_warning(&TextureSizes::in_folder(&folder), &run.new) {
            warnings.push((at, warning));
        }
    }
    warnings
}

/// A map that could not be opened stops the run before any write. The
/// lost-write warnings of the maps read before it still print.
fn stopped(refusal: Refusal, batch: &Batch, json: bool) -> Output {
    let mut output = refusal.output(json);
    let lost: String = batch
        .files()
        .iter()
        .filter_map(|file| file.loss.as_ref().map(|loss| loss.warning(&file.name)))
        .collect();
    output.stderr.insert_str(0, &lost);
    output
}
