//! `face set`, `face align` and `face copy`: a selected face's alignment,
//! its offsets, scales and rotation, and a Valve 220 face's axes, and for
//! `face copy` its texture name. Each changed face carries into every
//! linked copy ([`super::face_carry`]); a field whose value does not change
//! keeps its text, and so does a line whose every field keeps its value.
//! Every edit leaves the rotation in `[0, 360)`, as TrenchBroom's face
//! attributes update does.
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

use std::cell::Cell;

use super::faces::HeldFace;
use super::{Seams, Session, face_carry};
use crate::map::document::Face;
use crate::map::edit::uv::{self, Alignment};
use crate::map::output::Output;
use crate::map::query::diff::textures::TextureSizes;
use crate::map::verbs::args::Args;
use crate::map::verbs::{Refusal, usage};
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
/// count what changed for the report under `command`. A selected face the
/// edit leaves as read is noted.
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
/// included. Each edited face's rotation lands in `[0, 360)`
/// ([`uv::normalise_rotation`]).
fn realign_faces(
    session: &mut Session<'_>,
    faces: &[HeldFace],
    sizes: &TextureSizes,
    edit: impl Fn(&HeldFace, &Face) -> Result<Face, String>,
) -> Vec<HeldFace> {
    let unchanged = Cell::new(0usize);
    let landed = face_carry::apply(session, faces, sizes, |held, read| {
        let edited = normalised(edit(held, read)?);
        if edited.surface == read.surface && edited.source.text == read.source.text {
            unchanged.set(unchanged.get() + 1);
        }
        Ok(edited)
    });
    let unchanged = unchanged.get();
    if unchanged > 0 {
        let (count, verb) = if unchanged == 1 {
            ("1 selected face already holds".to_string(), "it is")
        } else {
            (
                format!("{unchanged} selected faces already hold"),
                "they are",
            )
        };
        session
            .notes
            .notes
            .push(format!("{count} that alignment; left as {verb}"));
    }
    landed
}

/// `face` with its rotation in `[0, 360)`, as TrenchBroom's face
/// attributes update leaves every face it edits, whatever field the edit
/// sets; a face whose alignment cannot be read is left as it is.
fn normalised(face: Face) -> Face {
    match Alignment::read(&face.surface) {
        Some(mut alignment) => {
            uv::normalise_rotation(&mut alignment);
            uv::realigned(&face, &alignment)
        }
        None => face,
    }
}
