//! What a face verb's report counts: `retexture`'s faces by old name, or
//! `face set`'s and `face align`'s faces by the alignment fields each took.
//! Carried copies in linked instances count as faces changed.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use std::collections::BTreeMap;
use std::fmt::Write as _;

use super::super::Session;
use super::super::faces::HeldFace;
use super::super::retexture::{Retextured, faces_text};
use crate::map::document::Face;
use crate::map::edit::uv::Alignment;
use crate::map::verbs::json::{Fields, Json};

/// One face verb's counts, for the run's report.
pub(in crate::map::verbs::edit) enum FaceReport {
    Retextured(Retextured),
    Realigned(Realigned),
}

impl FaceReport {
    /// The `--json` key the counts print under.
    pub(in crate::map::verbs::edit) fn key(&self) -> &'static str {
        match self {
            Self::Retextured(_) => "retextured",
            Self::Realigned(_) => "realigned",
        }
    }

    pub(in crate::map::verbs::edit) fn json(&self) -> Json {
        match self {
            Self::Retextured(retextured) => retextured.json(),
            Self::Realigned(realigned) => realigned.json(),
        }
    }

    pub(in crate::map::verbs::edit) fn text(&self) -> String {
        match self {
            Self::Retextured(retextured) => retextured.text(),
            Self::Realigned(realigned) => realigned.text(),
        }
    }
}

/// The alignment fields a face line holds, as the report names them.
const FIELDS: [&str; 4] = ["axes", "offset", "rotation", "scale"];

/// What a `face set` or `face align` run changed: the faces, and how many
/// took each alignment field.
pub(in crate::map::verbs::edit) struct Realigned {
    /// `face set`, or `face align` and its mode.
    command: String,
    faces: usize,
    /// Field name to faces whose value of it changed, in [`FIELDS`] order.
    fields: BTreeMap<&'static str, usize>,
}

impl Realigned {
    /// The fields each of `landed`, the faces the run changed, holds now
    /// against the map as read.
    pub(super) fn of(session: &Session<'_>, landed: &[HeldFace], command: &str) -> Self {
        let read = &session.opening.input.maps[0].document;
        let mut fields = BTreeMap::new();
        for held in landed {
            let before = &read.entities[held.entity]
                .brushes
                .iter()
                .find(|brush| brush.id == held.node)
                .expect("a selected face's brush is in the map as read")
                .faces[held.line];
            let after = session
                .run
                .doc
                .brush_position(held.node)
                .map(|(entity, brush)| &session.run.doc.entities[entity].brushes[brush])
                .and_then(|brush| brush.faces.get(held.line));
            if let Some(after) = after {
                for field in changed_fields(before, after) {
                    *fields.entry(field).or_default() += 1;
                }
            }
        }
        Self {
            command: command.to_string(),
            faces: landed.len(),
            fields,
        }
    }

    fn json(&self) -> Json {
        let fields = self
            .fields
            .iter()
            .map(|(field, faces)| {
                Fields::new()
                    .with("field", *field)
                    .with("faces", *faces)
                    .build()
            })
            .collect();
        Fields::new()
            .with("command", self.command.as_str())
            .with("faces", self.faces)
            .with("fields", Json::Array(fields))
            .build()
    }

    /// One line for the run, then one per field: its face count, then its
    /// name, as `retexture` prints its counts.
    fn text(&self) -> String {
        let mut out = format!("realigned {} ({})", faces_text(self.faces), self.command);
        if self.fields.is_empty() {
            out.push('\n');
            return out;
        }
        out.push_str(":\n");
        for (field, faces) in &self.fields {
            let _ = writeln!(out, "{faces:>6}  {field}");
        }
        out
    }
}

/// The alignment fields whose value differs between two lines of one face,
/// compared as TrenchBroom holds them. A line whose alignment cannot be
/// read counts every field.
fn changed_fields(before: &Face, after: &Face) -> Vec<&'static str> {
    let (Some(old), Some(new)) = (
        Alignment::read(&before.surface),
        Alignment::read(&after.surface),
    ) else {
        return FIELDS.to_vec();
    };
    let (old_attributes, new_attributes) = (old.attributes, new.attributes);
    let changes = [
        old.axes != new.axes,
        old_attributes.offset != new_attributes.offset,
        old_attributes.rotation != new_attributes.rotation,
        old_attributes.scale != new_attributes.scale,
    ];
    FIELDS
        .into_iter()
        .zip(changes)
        .filter_map(|(field, changed)| changed.then_some(field))
        .collect()
}
