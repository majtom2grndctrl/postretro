//! `face set`, `face align` and `face copy`: a selected face's alignment,
//! its offsets, scales and rotation, and a Valve 220 face's axes, and for
//! `face copy` its texture name. Each changed face carries into every
//! linked copy ([`super::face_carry`]); a field whose value does not change
//! keeps its text, and so does a line whose every field keeps its value.
//! An edit that sets the rotation puts it into `[0, 360)`, as TrenchBroom's
//! face attributes update does; any other edit leaves it as held, which
//! TrenchBroom reads and draws the same. `face align reset` is the
//! exception: it sets the rotation and writes the new-face rule's value
//! verbatim, as the verbs that make faces do.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

mod align;
#[cfg(test)]
mod align_tests;
mod copy;
#[cfg(test)]
mod copy_tests;
mod report;
mod set;
#[cfg(test)]
mod set_tests;

use std::cell::RefCell;

use super::faces::HeldFace;
use super::{Seams, Session, face_carry};
use crate::map::document::Face;
use crate::map::output::Output;
use crate::map::query::diff::textures::TextureSizes;
use crate::map::verbs::args::Args;
use crate::map::verbs::refusal::{Refusal, usage};
pub(super) use report::FaceReport;
use report::Realigned;

/// `face`'s commands, the word after it.
pub(in crate::map::verbs) const COMMANDS: &[&str] = &["set", "align", "copy"];

pub(super) fn face(args: &Args, seams: &Seams<'_>) -> Result<Output, Refusal> {
    let command = args.positionals.first().map(String::as_str);
    if command != Some("copy") && args.value("--wrap").is_some() {
        return Err(usage("--wrap applies only to face copy"));
    }
    match command {
        Some("set") => set::set(args, seams),
        Some("align") => align::align(args, seams),
        Some("copy") => copy::copy(args, seams),
        Some(other) => Err(usage(format!(
            "face: unknown command `{other}`; one of {}",
            COMMANDS.join(", ")
        ))),
        None => Err(usage(format!(
            "face needs a command: {}",
            COMMANDS.join(", ")
        ))),
    }
}

/// `face <command> <map> <word>…`: the map path and the words after it.
fn path_and_rest(args: &Args, command: &str) -> Result<(String, Vec<String>), Refusal> {
    let mut positionals = args.positionals.iter().skip(1);
    let path = positionals
        .next()
        .ok_or_else(|| usage(format!("face {command} needs a map")))?
        .clone();
    Ok((path, positionals.cloned().collect()))
}

/// Apply `edit` to each of `faces` and carry it into linked copies, then
/// count what changed for the report under `command`. [`realign_faces`]
/// notes a selected face the edit leaves as read.
fn realign(
    session: &mut Session<'_>,
    faces: &[HeldFace],
    sizes: &TextureSizes,
    command: &str,
    edit: impl Fn(&HeldFace, &Face) -> Result<Face, String>,
) {
    let landed = realign_faces(session, faces, sizes, edit);
    let report = Realigned::of(session, &landed, command);
    session.face_report = Some(FaceReport::Realigned(report));
}

/// [`realign`] without the report: the faces the run changed, linked copies
/// included. A selected face the edit leaves as read is noted here, and
/// whether its linked copies changed: a copy that differed from it takes it
/// carried.
fn realign_faces(
    session: &mut Session<'_>,
    faces: &[HeldFace],
    sizes: &TextureSizes,
    edit: impl Fn(&HeldFace, &Face) -> Result<Face, String>,
) -> Vec<HeldFace> {
    let unchanged = RefCell::new(Vec::new());
    let landed = face_carry::apply(session, faces, sizes, |held, read| {
        let edited = edit(held, read)?;
        if edited.surface == read.surface && edited.source.text == read.source.text {
            unchanged.borrow_mut().push(*held);
        }
        Ok(edited)
    });
    let unchanged = unchanged.into_inner();
    if !unchanged.is_empty() {
        let mut brushes = face_carry::BrushIndex::default();
        let synced = unchanged
            .iter()
            .filter(|&&held| copies_landed(session, held, &landed, &mut brushes))
            .count();
        let mut note = if unchanged.len() == 1 {
            "1 selected face already holds that alignment; left as it is".to_string()
        } else {
            format!(
                "{} selected faces already hold that alignment; left as they are",
                unchanged.len()
            )
        };
        if synced == unchanged.len() {
            let whose = if synced == 1 { "its" } else { "their" };
            note.push_str(&format!("; {whose} linked copies were synced"));
        } else if synced > 0 {
            note.push_str(&format!("; the linked copies of {synced} were synced"));
        }
        session.notes.notes.push(note);
    }
    landed
}

/// Whether the run changed a linked copy of `held`, among `landed`.
fn copies_landed(
    session: &Session<'_>,
    held: HeldFace,
    landed: &[HeldFace],
    brushes: &mut face_carry::BrushIndex,
) -> bool {
    let Some(place) = session.links.place(held.entity) else {
        return false;
    };
    let document = &session.opening.input.maps[0].document;
    let brush = session.index.view.brushes[held.brush].source.1;
    let Ok(copies) = session
        .links
        .face_counterparts(document, place, brush, held.line)
    else {
        return false;
    };
    copies.iter().any(|copy| {
        let face = brushes.held_face(&session.index, copy).face;
        landed.iter().any(|held| held.face == face)
    })
}
