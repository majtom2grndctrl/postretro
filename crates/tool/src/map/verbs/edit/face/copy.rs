//! `face copy <map> <source> <selection> [--wrap projection|rotation]`:
//! give each selected face the source face's texture, as TrenchBroom
//! 2026.2's Alt-click writes it (Alt-Shift-click under `--wrap rotation`):
//! the source's name, offsets, scales and rotation, and on a Valve 220 face
//! its axes wrapped across the edge the two planes share, the offsets moved
//! so the texture runs on across that edge (`edit::uv::copied`).
//!
//! In linked groups it follows `SetBrushFaceAttributesTool.cpp`
//! `selectTargetFaceHandlesForLinkedGroups`: a selected face in another
//! instance of the source's link stands for its counterpart in the source's
//! own instance, which takes the copy and carries it out to every instance,
//! the selected face's included; one whose counterpart is the source face
//! is left alone.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use std::cell::Cell;
use std::collections::HashMap;

use glam::DVec3;

use super::super::exact_args::texture_warning;
use super::super::face_carry::BrushIndex;
use super::super::faces::{self, HeldFace};
use super::super::retexture::{faces_text, listed_problems, selection_problems};
use super::super::{Session, open, refused};
use super::report::{FaceReport, Realigned};
use super::{path_and_rest, realign_faces};
use crate::map::document::Face;
use crate::map::edit::transform::centres;
use crate::map::edit::uv::{self, WrapStyle};
use crate::map::output::Output;
use crate::map::query::diff::textures::TextureSizes;
use crate::map::verbs::args::Args;
use crate::map::verbs::edit::Seams;
use crate::map::verbs::refusal::{Refusal, usage};
use crate::map::view::ObjectId;

pub(super) fn copy(args: &Args, seams: &Seams<'_>) -> Result<Output, Refusal> {
    let (path, mut terms) = path_and_rest(args, "copy")?;
    let style = match args.value("--wrap") {
        None | Some("projection") => WrapStyle::Projection,
        Some("rotation") => WrapStyle::Rotation,
        Some(other) => {
            return Err(usage(format!(
                "face copy --wrap `{other}`: one of projection (the default), rotation"
            )));
        }
    };
    if terms.len() < 2 {
        return Err(usage(
            "face copy needs a source face, then a selection of the faces to copy onto",
        ));
    }
    let source_term = terms.remove(0);

    let opening = open(&path)?;
    let sizes = TextureSizes::for_map(std::path::Path::new(&path));
    let mut session = Session::new(&opening, args);
    let source = one_source(&mut session, &source_term)?;
    let selected = match faces::select(&session, &terms, args.all) {
        Ok(selected) => selected,
        Err(refusal) => {
            session.problems.extend(selection_problems(refusal)?);
            Vec::new()
        }
    };
    let Some(source) = source.filter(|_| session.problems.is_empty()) else {
        return Err(refused(&opening.input, &session.problems));
    };

    let source_read = face_read(&session, source);
    let texture = &source_read.surface.texture;
    if let Some(warning) = texture_warning(&sizes, texture) {
        session.notes.warnings.push(warning);
    }

    let targets = targets(&mut session, source, selected);
    let centres: HashMap<usize, DVec3> = targets
        .iter()
        .map(|&held| {
            let faces = brush_faces(&session, held);
            (held.face, centres(faces)[held.line])
        })
        .collect();
    let lookup = sizes.lookup(texture);
    let size = lookup.wrap();
    let wrapped = Cell::new(false);
    let landed = realign_faces(&mut session, &targets, &sizes, |held, read| {
        let copied = uv::copied(source_read, read, centres[&held.face], size, style)?;
        wrapped.set(wrapped.get() || copied.wrapped);
        Ok(copied.face)
    });
    // The copy wraps each target's offsets by the copied texture's size.
    if wrapped.get()
        && let Some(warning) = lookup.wrap_warning(texture)
    {
        session.notes.warn_once(warning);
    }
    let wrap = match style {
        WrapStyle::Projection => "projection",
        WrapStyle::Rotation => "rotation",
    };
    let named = session
        .index
        .descriptor(ObjectId::Face(source.face))
        .to_string();
    let report = Realigned::of(&session, &landed, "face copy").copied_from(named, wrap);
    session.face_report = Some(FaceReport::Realigned(report));
    session.finish(seams)
}

/// The face lines of `held`'s brush, as read.
fn brush_faces<'a>(session: &Session<'a>, held: HeldFace) -> &'a [Face] {
    let document = &session.opening.input.maps[0].document;
    let brush = session.index.view.brushes[held.brush].source.1;
    &document.entities[held.entity].brushes[brush].faces
}

/// `held`'s line as read.
fn face_read<'a>(session: &Session<'a>, held: HeldFace) -> &'a Face {
    &brush_faces(session, held)[held.line]
}

/// The one face `term` selects. Any other count joins the run's problems,
/// naming it, and gives `None`; so does a selection refusal that lists its
/// own problems, such as a `region:` term, as it lists them. A word the
/// grammar cannot read fails the run at once, exit status 2.
fn one_source(session: &mut Session<'_>, term: &str) -> Result<Option<HeldFace>, Refusal> {
    let named = crate::map::index::descriptor::shell_word(term);
    let problems = match faces::select(session, &[term.to_string()], true) {
        Ok(faces) if faces.len() == 1 => return Ok(Some(faces[0])),
        Ok(faces) => vec![format!(
            "the source {named} selects {}; face copy copies from one face, such as \
             <brush>:+z",
            faces_text(faces.len())
        )],
        Err(refusal) => match (listed_problems(&refusal), refusal.as_problem()) {
            (Some(listed), _) => listed,
            (None, Some(problem)) => vec![format!(
                "the source {named} selects 0 faces; face copy copies from one face: {problem}"
            )],
            (None, None) => return Err(refusal),
        },
    };
    session.problems.extend(problems);
    Ok(None)
}

/// The faces the copy writes, in file order: `selected` without the
/// source face, which keeps its line, and with each face in another
/// instance of the source's link taken to its counterpart in the source's
/// own instance, as TrenchBroom's `selectTargetFaceHandleForLinkedGroups`
/// does; that face's edit then carries back out to it. A face whose
/// counterpart is the source face is left alone and noted. TrenchBroom
/// finds the counterpart by the closest normal under the instances'
/// `_tb_transformation`s; this takes the link proof's face correspondence,
/// the same face wherever those transformations hold.
fn targets(session: &mut Session<'_>, source: HeldFace, selected: Vec<HeldFace>) -> Vec<HeldFace> {
    let opening = session.opening;
    let document = &opening.input.maps[0].document;
    let home = session.links.place(source.entity);
    let mut brushes = BrushIndex::default();
    let mut out: Vec<HeldFace> = Vec::new();
    let mut alone: Vec<HeldFace> = Vec::new();
    for held in selected {
        if held == source {
            continue;
        }
        let place = session.links.place(held.entity);
        let target = match (home, place) {
            (Some(home), Some(place))
                if place.link == home.link && place.instance != home.instance =>
            {
                let brush = session.index.view.brushes[held.brush].source.1;
                match session
                    .links
                    .face_counterparts(document, place, brush, held.line)
                {
                    Ok(copies) => {
                        let ours = copies
                            .iter()
                            .find(|copy| copy.copy.instance == home.instance)
                            .expect("a proved link pairs every instance");
                        brushes.held_face(&session.index, ours)
                    }
                    // The run refuses on the link when its own instance
                    // takes the copy; say so once here.
                    Err(reason) => {
                        if !session.problems.contains(&reason) {
                            session.problems.push(reason);
                        }
                        continue;
                    }
                }
            }
            _ => held,
        };
        if target == source {
            alone.push(held);
        } else if !out.contains(&target) {
            out.push(target);
        }
    }
    for held in alone {
        let note = format!(
            "{} is the source face's own copy in another linked instance; left as it is, as \
             TrenchBroom leaves it",
            session.describe(ObjectId::Face(held.face))
        );
        session.notes.notes.push(note);
    }
    out.sort_by_key(|held| held.face);
    note_linked_repeats(session, &out, &mut brushes);
    out
}

/// Note each target that is a linked copy of an earlier one, in another
/// instance of a link the source is not in: the copy lands once, on the
/// first in file order, and carries out to the others, as every face edit
/// in several instances of one link does, so that face takes the first's
/// copy carried, not a copy of its own across its own edges from the
/// source.
fn note_linked_repeats(session: &mut Session<'_>, targets: &[HeldFace], brushes: &mut BrushIndex) {
    let document = &session.opening.input.maps[0].document;
    let mut first_of: HashMap<usize, HeldFace> = HashMap::new();
    let mut notes = Vec::new();
    for &held in targets {
        if let Some(first) = first_of.get(&held.face) {
            notes.push(format!(
                "{} is the linked copy of {}, an earlier target in another instance; it takes \
                 that face's copy carried into its instance, not its own copy from the source",
                session.describe(ObjectId::Face(held.face)),
                session.describe(ObjectId::Face(first.face)),
            ));
            continue;
        }
        let Some(place) = session.links.place(held.entity) else {
            continue;
        };
        let brush = session.index.view.brushes[held.brush].source.1;
        // A link that does not prove copies refuses the run in the carry.
        let Ok(copies) = session
            .links
            .face_counterparts(document, place, brush, held.line)
        else {
            continue;
        };
        for copy in copies {
            let face = brushes.held_face(&session.index, &copy).face;
            first_of.entry(face).or_insert(held);
        }
    }
    session.notes.notes.extend(notes);
}
