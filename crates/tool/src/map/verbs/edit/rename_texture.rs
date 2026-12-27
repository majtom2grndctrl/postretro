//! `rename-texture <old> <new> <path>…`: the one edit over many maps. Every
//! face named `<old>`, case aside as TrenchBroom and the compiler read
//! names, takes `<new>` as typed, in every map the paths reach. Only the
//! name changes; each face line keeps its other bytes. A face in a linked
//! instance renames in place, in every instance, with no proof: nothing is
//! carried. A prefab's instances take the version their contents or their
//! prefab have then in their names (`in_step`). Every map is planned first, a
//! refusal in any writes nothing anywhere, then each map saves on its own,
//! prefab files before the rest (`save::batch`).
//!
//! See: context/lib/build_pipeline.md §Edit verbs, §Checks and prefabs

mod in_step;
mod report;

use std::collections::{BTreeSet, HashSet};
use std::path::Path;

use super::exact_args::{texture_warning, unwritable_texture};
use super::faces::HeldFace;
use super::retexture::{Retextured, faces_text};
use super::{Opening, Seams, Session, open};
use crate::map::edit::Finished;
use crate::map::editor;
use crate::map::fgd::did_you_mean;
use crate::map::lost_write::Loss;
use crate::map::output::Output;
use crate::map::query::diff::textures::{TextureSizes, textures_folder};
use crate::map::save::batch::Batch;
use crate::map::select::suggest::close_matches;
use crate::map::verbs::args::Args;
use crate::map::verbs::refusal::{Refusal, usage};
use crate::map::verbs::walk::maps_named;
use crate::map::view::ObjectId;

use in_step::InStep;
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
    unwritable_texture("rename-texture", new)?;
    let maps = maps_named(paths)?;
    let old_key = old.to_lowercase();
    let mut batch = Batch::new(seams.cache.clone());
    let mut run = Run {
        old: old.clone(),
        new: new.clone(),
        dry_run: args.switch("--dry-run"),
        json: args.json,
        files: Vec::with_capacity(maps.len()),
        warnings: Vec::new(),
    };
    let mut held_names = BTreeSet::new();
    let mut in_step = InStep::new(old, new, &maps);
    for (at, map) in maps.into_iter().enumerate() {
        let (opened, opening) = match open(&map) {
            Ok(read) => read,
            // Opening reads the map and the project above it; the maps
            // read before it keep their lost-write warnings.
            Err(refusal) => return Ok(run.output(&Outcome::Unopened(map, refusal.failure))),
        };
        let keep = |session: &mut Session<'_>| in_step.keep(at, session);
        let (mut report, finished) = plan(&opening, &old_key, new, args, &mut held_names, keep);
        let read = opening
            .input
            .maps
            .into_iter()
            .next()
            .expect("an opening holds its map")
            .document;
        batch.add(map, opened, read, finished);
        let added = batch.files().last().expect("the map just added");
        report.warnings = added.loss.as_ref().map(Loss::messages).unwrap_or_default();
        run.files.push(report);
    }

    if run
        .files
        .iter()
        .all(|file| file.matched() == 0 && !file.changes())
    {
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
    problems.extend(in_step.problems(args));
    problems.sort_by_key(|(at, _)| *at);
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
        run.warnings.extend(in_step.warning());
        return Ok(run.output(&Outcome::Done));
    }
    in_step.put_prefabs_first(&mut batch);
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
    run.warnings.extend(in_step.warning());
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

/// Rename every face of one map named `old` (lowercased) to `new`, testing
/// each changed face's brush against the locks. Collects the lowercased
/// names the map holds, for close matches when no map holds `old`. The
/// finished transaction is `None` when nothing changes or the map refuses.
/// `keep` then keeps the map's prefab instances in step, and gives how many
/// took another name.
fn plan(
    opening: &Opening,
    old: &str,
    new: &str,
    args: &Args,
    held_names: &mut BTreeSet<String>,
    keep: impl FnOnce(&mut Session<'_>) -> usize,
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
    let in_step = keep(&mut session);
    let Session {
        run,
        mut notes,
        mut problems,
        ..
    } = session;
    let finished = if renamed.faces() + in_step == 0 || !problems.is_empty() {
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
    if in_step > 0 {
        notes.notes.push(match in_step {
            1 => "the name of 1 prefab instance takes a new version, to stay in step with the \
                  rename"
                .to_string(),
            count => format!(
                "the names of {count} prefab instances take new versions, to stay in step with \
                 the rename"
            ),
        });
    }
    let report = FileReport {
        name: opening.input.typed.clone(),
        renamed,
        held,
        in_step,
        notes: notes.notes,
        warnings: Vec::new(),
        problems,
        written: false,
    };
    (report, finished)
}

/// A `<new>` TrenchBroom does not find warns once per textures folder, not
/// once per map: under the first map the run renames in that reads that
/// folder, by the map's position. Maps that share a content root share the
/// folder, so a run over one mod's `maps/` warns once.
fn unfound_once_per_root(run: &Run, batch: &Batch) -> Vec<(usize, String)> {
    let mut folders = HashSet::new();
    let mut warnings = Vec::new();
    for (at, (report, file)) in run.files.iter().zip(batch.files()).enumerate() {
        if !file.changes() || report.renamed.faces() == 0 {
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
