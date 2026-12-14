//! `retexture`: set the texture name on every selected face. Each face line
//! keeps every other byte, its alignment fields included, as TrenchBroom's
//! replace keeps them; in a linked instance the face carries into every
//! copy. The report counts the faces changed per old name, carried copies
//! included, so a selection that caught more than meant shows under
//! `--dry-run`.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use std::collections::BTreeMap;
use std::fmt::Write as _;

use super::exact_args::{texture_warning, unwritable_texture};
use super::face::FaceReport;
use super::face_carry;
use super::faces::{self, HeldFace};
use super::{Seams, Session, open, path_and_rest, refused};
use crate::map::output::Output;
use crate::map::query::diff::textures::TextureSizes;
use crate::map::verbs::args::Args;
use crate::map::verbs::json::{Fields, Json};
use crate::map::verbs::{Refusal, usage};

pub(super) fn retexture(args: &Args, seams: &Seams<'_>) -> Result<Output, Refusal> {
    let (path, mut terms) = path_and_rest(args, "retexture")?;
    // The texture name is the last word; a selection comes before it.
    let texture = match terms.pop() {
        Some(texture) if !terms.is_empty() => texture,
        _ => {
            return Err(usage(
                "retexture needs a selection and a texture name, the last word",
            ));
        }
    };
    let opening = open(&path)?;
    let sizes = TextureSizes::for_map(std::path::Path::new(&path));
    let mut session = Session::new(&opening, args);
    if let Some(reason) = unwritable_texture("retexture", &texture)? {
        session.problems.push(reason);
    } else if let Some(warning) = texture_warning(&sizes, &texture) {
        session.notes.warnings.push(warning);
    }

    let selected = match faces::select(&session, &terms, args.all) {
        Ok(selected) => selected,
        Err(refusal) => {
            session.problems.extend(selection_problems(refusal)?);
            return Err(refused(&opening.input, &session.problems));
        }
    };
    // A face already holding the exact name is left as it is.
    let (held, changing): (Vec<HeldFace>, Vec<HeldFace>) = selected
        .into_iter()
        .partition(|face| session.index.face_texture(face.face) == texture);
    // Inside a linked instance, the renamed face carries into every copy:
    // its name changes there too, and a copy that held another alignment
    // takes the carried face whole.
    let landed = face_carry::apply(&mut session, &changing, &sizes, |_, face| {
        let mut renamed = face.clone();
        renamed.set_texture(&texture);
        Ok(renamed)
    });
    let mut retextured = Retextured::new(&texture);
    for face in landed {
        retextured.count(session.index.face_texture(face.face).to_string());
    }
    if !held.is_empty() {
        session.notes.notes.push(format!(
            "{} already {} `{texture}`; left as {}",
            faces_text(held.len()),
            if held.len() == 1 { "holds" } else { "hold" },
            if held.len() == 1 { "it is" } else { "they are" },
        ));
    }
    session.face_report = Some(FaceReport::Retextured(retextured));
    session.finish(seams)
}

/// What a `retexture` run changed, or a `rename-texture` run in one map: its
/// new name, and the faces it gave that name, counted by the name each held
/// as read.
pub(super) struct Retextured {
    texture: String,
    /// Old name to faces, sorted by name.
    from: BTreeMap<String, usize>,
}

impl Retextured {
    pub(super) fn new(texture: &str) -> Self {
        Self {
            texture: texture.to_string(),
            from: BTreeMap::new(),
        }
    }

    pub(super) fn count(&mut self, old: String) {
        *self.from.entry(old).or_default() += 1;
    }

    pub(super) fn faces(&self) -> usize {
        self.from.values().sum()
    }

    pub(super) fn json(&self) -> Json {
        let from = self
            .from
            .iter()
            .map(|(texture, faces)| {
                Fields::new()
                    .with("texture", texture.as_str())
                    .with("faces", *faces)
                    .build()
            })
            .collect();
        Fields::new()
            .with("texture", self.texture.as_str())
            .with("faces", self.faces())
            .with("from", Json::Array(from))
            .build()
    }

    /// One line for the run, then one per old name, as `textures` prints
    /// its counts.
    pub(super) fn text(&self) -> String {
        let mut out = format!(
            "retextured {} to {}",
            faces_text(self.faces()),
            self.texture
        );
        if self.from.is_empty() {
            out.push('\n');
            return out;
        }
        out.push_str(":\n");
        out.push_str(&self.rows());
        out
    }

    /// One line per old name: its face count, then the name.
    pub(super) fn rows(&self) -> String {
        let mut out = String::new();
        for (texture, faces) in &self.from {
            let _ = writeln!(out, "{faces:>6}  {texture}");
        }
        out
    }
}

/// The problems a face selection's refusal names, to report with the
/// run's others: those it lists ([`listed_problems`]), or its one message.
/// `Err` gives back a refusal that names no problem, a bad argument, which
/// fails the run alone.
pub(super) fn selection_problems(refusal: Refusal) -> Result<Vec<String>, Refusal> {
    match listed_problems(&refusal).or_else(|| refusal.as_problem().map(|problem| vec![problem])) {
        Some(problems) => Ok(problems),
        None => Err(refusal),
    }
}

/// The problems `refusal` lists, one a line, when [`super::refused`] wrote
/// it; `None` for any other refusal.
pub(super) fn listed_problems(refusal: &Refusal) -> Option<Vec<String>> {
    let message = refusal.as_problem()?;
    let listed = message.strip_prefix("refused; nothing written")?;
    Some(
        listed
            .split("\n  ")
            .filter(|problem| !problem.is_empty())
            .map(str::to_string)
            .collect(),
    )
}

pub(super) fn faces_text(count: usize) -> String {
    if count == 1 {
        "1 face".to_string()
    } else {
        format!("{count} faces")
    }
}
